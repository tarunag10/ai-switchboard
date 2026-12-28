use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Local, Utc};
use uuid::Uuid;

use crate::activity_facts::ActivityFacts;
use crate::analytics;
use crate::bearer::{BearerToken, BEARER_TOKEN_TTL};
pub(crate) use crate::claude_sessions::tail_lines;
use crate::claude_sessions::{
    build_claude_code_project, claude_projects_dir, decode_project_folder_name,
    extract_cwd_from_session_file, list_session_jsonl_files, ClaudeProjectScan,
};
use crate::client_adapters::{
    detect_clients, ensure_rtk_integrations, is_rtk_disabled, rtk_integration_status,
};
use crate::models::{
    ActivityEvent, BackendRuntimeStatus, BootstrapProgress, ClaudeAccountProfile,
    ClaudeCodeProject, ClientStatus, CodexAccountProfile, CodexRateLimitSnapshot,
    DailySavingsPoint, DashboardState, HeadroomLearnPrereqStatus, HourlySavingsPoint,
    LaunchAgentRuntimeStatus, LaunchExperience, RtkCommandFamilyStats, RtkRuntimeStatus,
    RuntimeStatus, RuntimeUpgradeFailure, RuntimeUpgradeProgress, SavingsAttributionConfidence,
    SavingsAttributionCounter, SavingsAttributionEvent, SavingsAttributionScope,
    SavingsAttributionSource, SwitchboardMode, TransformationFeedEvent, UpgradeFailurePhase,
    UsageEvent,
};
use crate::pricing;
use crate::runtime_boot_validation::boot_validation_message;
pub use crate::runtime_boot_validation::BootValidationOutcome;
pub(crate) use crate::runtime_boot_validation::{log_mtime_advanced, newest_proxy_log_mtime};
use crate::runtime_probe::{intercept_port_accepts_connection, proxy_port_accepts_connection};
use crate::startup_error::classify_startup_error;
use crate::storage::{app_data_dir, config_file, ensure_data_dirs};
use crate::tool_manager::{
    BootstrapStepUpdate, ManagedRuntime, RtkGainSummary, RuntimeMaintenanceKind, ToolManager,
};

mod bootstrap;
mod headroom_learn_runtime;
mod launch_profile;
mod repo_memory_mcp;
mod runtime_lifecycle;
mod runtime_maintenance;
mod savings;
use headroom_learn_runtime::HeadroomLearnRuntimeState;
use launch_profile::{
    persist_last_known_good_plan, persist_launch_profile, LastKnownGoodPlan, LaunchProfile,
};
use repo_memory_mcp::{
    repo_memory_mcp_service_healthy, repo_memory_mcp_supervision_status, RepoMemoryMcpSessionState,
};
use runtime_maintenance::{
    emit_runtime_upgrade_progress, PostSpawnSnapshot, RuntimeMaintenancePlan,
};
pub use savings::ContentClassCompressionStats;
use savings::{
    aggregate_savings_attribution_counters, aggregate_weekly_totals, build_addon_attribution_event,
    build_agent_memory_attribution_event, build_insights,
    build_repo_intelligence_attribution_event, fetch_headroom_dashboard_stats,
    fetch_headroom_savings_history, local_day_key, maybe_append_measured_headroom_attribution,
    merge_daily_savings, merge_hourly_savings, most_recent_monday, savings_history_cutoff_date,
    HeadroomDashboardStats, HeadroomSavingsHistoryResponse, SavingsTotalsSnapshot, SavingsTracker,
};
#[cfg(test)]
use savings::{
    lifetime_token_milestones_crossed, lifetime_usd_milestones_crossed, local_hour_key,
    parse_headroom_stats_from_json, parse_headroom_stats_history_from_json, DailySavingsBucket,
    HeadroomSavingsHistoryPoint, PersistedSavingsState, SavingsObservation,
};

/// After this many consecutive failed auto-attempts at the same app version,
/// we stop auto-retrying and surface a persistent banner with a Retry button.
pub const MAX_UPGRADE_AUTO_RETRIES: u32 = 2;

/// Current Terms-of-Service version the user must have accepted to use the app.
/// BUMP THIS whenever the bundled AI Switchboard Terms of Use change: a release
/// shipping a higher value forces every user to re-accept on first launch,
/// because their locally-stored `accepted_terms_version` will be lower.
pub const REQUIRED_TERMS_VERSION: u32 = 2;

/// Deprecated dashboard field retained for older frontends; Terms are bundled in-app.
pub const TERMS_URL: &str = "";

/// Absolute maximum time we'll wait for the new proxy to come up during
/// boot validation, regardless of observed activity. Bounded so an
/// indefinitely-hung process is still detected eventually. Adaptive stall
/// detection (below) normally fires long before this.
pub const RUNTIME_UPGRADE_BOOT_MAX_SECS: u64 = 600;

/// Once this much wall-time has elapsed without /livez success, start
/// checking the proxy log's mtime (and the HF cache size) for progress.
/// Before this, we stay quiet — most fast boots finish well under this
/// threshold.
pub const RUNTIME_UPGRADE_STALL_GRACE_SECS: u64 = 60;

/// If neither the proxy log nor the HF cache has grown in this long
/// (AND we're past the grace period), the proxy is considered stalled
/// and we roll back. Bumped from 45s → 90s after a real first-run upgrade
/// failed: the python process printed its banner, then went silent for
/// ~50s while loading multi-GB ONNX models from the freshly-downloaded
/// HF cache. The log was idle but the proxy was making progress.
pub const RUNTIME_UPGRADE_STALL_SILENCE_SECS: u64 = 90;

#[derive(Debug, Default, Clone)]
pub struct PendingMilestones {
    pub token: Vec<u64>,
}

#[derive(Debug, Default, Clone)]
pub struct ActivityObservation {
    #[allow(dead_code)] // read by tests; production callers discard observations
    pub fresh: Vec<ActivityEvent>,
}

/// One-shot probe of the new proxy. Hits `/livez` on the backend port
/// directly first (bypasses the intercept layer on 6767). Falls back to
/// `/health` for older headroom-ai versions that don't expose `/livez`, then
/// through the intercept layer on 6767 as a last resort — which also succeeds
/// if the proxy is alive but too CPU-saturated to answer a direct probe
/// quickly, since the intercept has its own retry + longer timeout path.
pub struct AppState {
    pub tool_manager: ToolManager,
    /// Local exact response cache. This is separate from Headroom compression
    /// and remains disabled until the user explicitly opts in.
    pub semantic_cache: std::sync::Arc<crate::semantic_cache::SemanticCacheService>,
    /// Per-app-session token for optional local proxy authentication.
    pub proxy_session_auth: std::sync::Arc<crate::proxy_session_auth::ProxySessionAuth>,
    /// Native-issued, short-lived model-routing completion capabilities. The
    /// map is process-local and consumed before persistence to make retries
    /// and forged completion decisions fail closed.
    pub(crate) model_routing_completion_handles:
        Mutex<BTreeMap<String, crate::optimization::model_routing::PendingModelRoutingCompletion>>,
    /// Short-lived, one-shot export capabilities created only after a native
    /// completion persisted successfully. Raw run-ID export remains a manual
    /// diagnostic path.
    pub(crate) completed_model_routing_runs:
        Mutex<BTreeMap<String, crate::optimization::model_routing::CompletedModelRoutingRun>>,
    /// Dedicated content-free analytics snapshots. This never aliases the
    /// savings ledger, so clearing analytics cannot remove attribution evidence.
    analytics_dir: PathBuf,
    pub recent_usage: Mutex<Vec<UsageEvent>>,
    /// Monotonic local evidence revision for polling Token X-Ray updates.
    /// It contains no request content and advances only after a durable
    /// attribution write succeeds.
    token_xray_revision: AtomicU64,
    token_xray_update_coalescer: Mutex<crate::token_xray::TokenXrayUpdateCoalescer>,
    pub headroom_process: Mutex<Option<Child>>,
    /// App-owned, read-only Repo Memory MCP child. This is deliberately
    /// separate from the descriptor consumed by external agents: it gives the
    /// desktop app a concrete lifecycle to supervise without widening the
    /// descriptor's permissions or taking ownership of an agent's process.
    repo_memory_mcp_process: Mutex<Option<Child>>,
    lifecycle_lock: Mutex<()>,
    /// Held for the full duration of a runtime upgrade. A second call to
    /// `run_upgrade_with_ui` tries `try_lock` and bails if already held.
    upgrade_lock: Mutex<()>,
    pub runtime_paused: Mutex<bool>,
    /// True when the watchdog auto-paused the runtime after giving up on
    /// restarting a wedged/unreachable proxy — as opposed to a deliberate
    /// user pause (`runtime_paused` with this false). Drives the self-heal
    /// auto-resume loop (only auto-paused runtimes are retried) and the
    /// "stopped unexpectedly" banner. Cleared by any successful resume and by
    /// an explicit user pause.
    pub runtime_auto_paused: AtomicBool,
    pub runtime_starting: Mutex<bool>,
    /// True while an atomic runtime upgrade is running (install + boot validation).
    /// Gates the watchdog from auto-pausing during the ~minutes-long upgrade.
    pub runtime_upgrade_in_progress: Mutex<bool>,
    pub runtime_upgrade_progress: Mutex<RuntimeUpgradeProgress>,
    pub last_startup_error: Mutex<Option<String>>,
    pub bootstrap_progress: Mutex<BootstrapProgress>,
    pub(crate) headroom_learn_state: Mutex<HeadroomLearnRuntimeState>,
    /// Last Claude AI OAuth bearer token seen passing through the proxy intercept.
    /// Only populated when the user runs Claude Code authenticated via Claude AI (not API key).
    /// Wrapped in Arc so the proxy_intercept task can share it without going through AppState.
    pub claude_bearer_token: Arc<Mutex<Option<BearerToken>>>,
    /// Latest Codex (OpenAI) rate-limit snapshot captured by the proxy intercept
    /// from `x-codex-*` response headers. Wrapped in Arc so the proxy_intercept
    /// task can update it without going through AppState; read by
    /// `pricing::fetch_codex_usage` to drive the Codex usage gauge.
    pub codex_rate_limits: Arc<Mutex<Option<CodexRateLimitSnapshot>>>,
    /// OpenAI/ChatGPT plan decoded from the latest Codex OAuth bearer JWT seen by
    /// the proxy intercept (`proxy_intercept::decode_codex_plan_tier`). Read by
    /// `pricing::fetch_codex_usage` to pick the recommended upgrade tier.
    pub codex_plan_tier: Arc<Mutex<Option<crate::models::CodexPlanTier>>>,
    /// When true, the Rust intercept on :6767 forwards traffic directly to
    /// api.anthropic.com instead of the Python proxy on :6768. Flipped on by
    /// `enforce_pricing_gate` once a Pro/Max user crosses the disable threshold
    /// without a Headroom subscription, so existing CC sessions stay alive
    /// while optimization is genuinely off.
    pub proxy_bypass: Arc<AtomicBool>,
    /// Codex-only parallel to `proxy_bypass`: when true, the intercept forwards
    /// OpenAI-path (Codex) traffic directly to api.openai.com while leaving the
    /// Python proxy up for Claude. Flipped by `apply_codex_pricing_gate_status`
    /// once a free user crosses the weekly Codex disable threshold, so Codex
    /// gating never pauses Claude optimization for mixed users.
    pub codex_bypass: Arc<AtomicBool>,
    /// Sender used by the Rust intercept to notify the identity worker when it
    /// captures a fresh OAuth bearer. Stored so repair/startup paths can respawn
    /// the 6767 intercept if the thread exits while the app process remains up.
    fresh_bearer_tx: Mutex<Option<crate::proxy_intercept::FreshBearerNotifier>>,
    /// Debounce streak for `codex_bypass`, mirroring `pricing_gate_violation_streak`.
    codex_gate_violation_streak: Arc<AtomicU32>,
    /// Number of consecutive `apply_pricing_gate_status` calls that reported
    /// `optimization_allowed=false` while bypass was off. Acts as a debounce:
    /// the ungated→gated transition only fires once this hits
    /// `PRICING_GATE_DEBOUNCE_POLLS`. Reset to 0 on any ungated poll. Prevents
    /// a single bad pricing read (network blip, brief utilization spike) from
    /// flipping the gate off and back on within minutes.
    pricing_gate_violation_streak: Arc<AtomicU32>,
    launch_profile: Mutex<LaunchProfile>,
    launch_profile_path: std::path::PathBuf,
    last_known_good_plan: Mutex<Option<LastKnownGoodPlan>>,
    last_known_good_plan_path: std::path::PathBuf,
    repo_memory_mcp_state: Mutex<RepoMemoryMcpSessionState>,
    repo_memory_mcp_state_path: std::path::PathBuf,
    savings_tracker: Mutex<SavingsTracker>,
    activity_facts: Mutex<ActivityFacts>,
    cached_clients: Mutex<Option<(Vec<ClientStatus>, Instant)>>,
    cached_headroom_stats: Mutex<Option<(Option<HeadroomDashboardStats>, Instant)>>,
    /// `(history, fetched_at, fresh)` — `fresh` is false when `history` is a
    /// retained last-good value served because the latest fetch failed (proxy
    /// paused/unreachable), so it re-probes on the short miss TTL.
    cached_headroom_history: Mutex<Option<(Option<HeadroomSavingsHistoryResponse>, Instant, bool)>>,
    cached_rtk_gain_summary: Mutex<Option<(Option<RtkGainSummary>, Instant)>>,
    cached_rtk_today_stats: Mutex<Option<(Option<crate::models::RtkTodayStats>, Instant)>>,
    cached_rtk_daily_stats: Mutex<Option<(Option<Vec<crate::models::RtkDailyStats>>, Instant)>>,
    cached_rtk_command_families: Mutex<Option<(Vec<RtkCommandFamilyStats>, Instant)>>,
    cached_claude_profile: Mutex<Option<(Option<String>, ClaudeAccountProfile, Instant)>>,
    /// TTL-cached Codex identity profile, the Codex analog of
    /// `cached_claude_profile`. Built by `pricing::detect_codex_profile` from
    /// `~/.codex/auth.json` + the live `codex_plan_tier` slot; no network fetch,
    /// so the cache is a plain value + timestamp.
    cached_codex_profile: Mutex<Option<(Option<CodexAccountProfile>, Instant)>>,
    /// When the current run of transient profile-fetch failures began. Set the
    /// first time we suppress a transient error (and serve the last good
    /// profile), cleared on the next successful fetch. Once the run exceeds
    /// `STALE_PROFILE_ESCALATE_AFTER` we stop suppressing and surface the
    /// banner — the token-rotation gap has lasted long enough to be real.
    stale_profile_since: Mutex<Option<Instant>>,
    /// Last `IdentityFingerprint` we successfully posted to
    /// `desktop/grace/start`. Used by the bearer-triggered identity-pusher
    /// worker to skip redundant posts when the same Claude account/plan is
    /// already on file with headroom-web.
    last_pushed_identity_fingerprint: Mutex<Option<crate::pricing::IdentityFingerprint>>,
    /// When we most recently completed a fresh OAuth profile fetch that
    /// returned a *complete* identity (UUID + email + non-Unknown plan
    /// tier). The identity-pusher worker uses this to throttle further
    /// `/api/oauth/profile` calls to ~once per 24 h once we already know
    /// who the user is. `Instant`, so it resets on app restart — first
    /// post-restart bearer always triggers a fresh fetch.
    last_complete_identity_fetch_at: Mutex<Option<Instant>>,
    /// Cached stdout of `headroom memory export`. Shared by every OptimizePanel
    /// that mounts at once — without it, N panels = N Python cold-starts.
    cached_memory_export: Mutex<Option<(String, Instant)>>,
    /// Cached result of `list_claude_code_projects`. Scanning the projects dir,
    /// reading session files, and computing per-project learn metadata is the
    /// main cost of opening the Optimize tab. TTL is short enough that
    /// just-finished learn runs appear promptly once their explicit
    /// invalidation fires.
    cached_claude_code_projects: Mutex<Option<(Vec<ClaudeCodeProject>, Instant)>>,
    /// Cached `detect_headroom_learn_prereq_status`. The Claude CLI location
    /// can't change without explicit user action during a session, and the
    /// fallback shell probe can take up to 2s, so we keep this sticky and
    /// expose an invalidator for the user's "Re-check" button.
    cached_headroom_learn_prereq: Mutex<Option<HeadroomLearnPrereqStatus>>,
    /// Cached `runtime_status()` output. The tray-icon updater, proxy
    /// watchdog, and frontend pollers all ask for runtime status on tight
    /// intervals; each uncached call hits `is_headroom_proxy_reachable`
    /// (blocking HTTP) plus a handful of file stats. A short TTL dedupes
    /// the work across all those callers without any visible lag.
    cached_runtime_status: Mutex<Option<(RuntimeStatus, Instant)>>,
    /// Set once we've kicked off (or skipped) the one-shot Kompress model
    /// prefetch for this app launch, so `maybe_prefetch_kompress` never fires
    /// the ~260MB download more than once per process.
    kompress_prefetch_attempted: AtomicBool,
    /// Latched true the first time native savings history loads this process.
    /// Drives the Home chart's startup loading state so the sparse tracker-only
    /// layer is never shown before the full history merges in.
    savings_history_loaded: AtomicBool,
}

mod app_state_cache;
mod app_state_core;
mod app_state_pricing;
mod app_state_runtime;
mod app_state_savings;
mod app_state_upgrade;

/// Number of consecutive gated pricing polls required before flipping
/// `proxy_bypass` on. With the React UI's 60s focused / 600s blurred poll
/// cadence, 2 polls = 1–10 minutes minimum before a gated state takes effect.
/// Tuned to ride out single-poll spikes (Anthropic returning a stale or
/// momentary high utilization, transient network failures clearing auth
/// state) without delaying real threshold crossings meaningfully.
const PRICING_GATE_DEBOUNCE_POLLS: u32 = 2;

pub(crate) fn current_platform() -> &'static str {
    std::env::consts::OS
}

pub(crate) fn current_platform_support_tier() -> &'static str {
    match current_platform() {
        "linux" => "experimental",
        _ => "stable",
    }
}

pub(crate) fn headroom_learn_platform_message() -> Option<String> {
    match current_platform() {
        "linux" => Some(
            "Headroom Learn is disabled on Linux preview builds. Core proxy routing works, but Learn and secure API key storage are not production-ready yet."
                .into(),
        ),
        _ => None,
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        let mut process = self.headroom_process.lock();
        if let Some(mut child) = process.take() {
            let pid = child.id() as i32;
            let _ = std::process::Command::new("/bin/kill")
                .arg("-TERM")
                .arg(format!("-{pid}"))
                .status();
            let _ = child.wait();
        }
    }
}

fn user_home_dir() -> PathBuf {
    dirs::home_dir()
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(target_os = "linux")]
fn launch_agent_runtime_status() -> LaunchAgentRuntimeStatus {
    // On Linux the login item is an XDG autostart desktop entry written by
    // tauri-plugin-autostart (app name pinned to `ai-switchboard` in lib.rs).
    const APP_ID: &str = "ai-switchboard";
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home_dir().join(".config"));
    let autostart_dir = config_home.join("autostart");
    let managed_path = autostart_dir.join(format!("{APP_ID}.desktop"));
    let installed = managed_path.exists();
    let (loaded, load_detail) = if installed {
        (
            Some(true),
            Some(format!(
                "XDG autostart entry present at {} (starts the app with --autostart at login).",
                managed_path.display()
            )),
        )
    } else {
        (
            Some(false),
            Some(format!(
                "No XDG autostart entry at {}.",
                managed_path.display()
            )),
        )
    };
    LaunchAgentRuntimeStatus {
        installed,
        path: Some(managed_path.display().to_string()),
        label: APP_ID.to_string(),
        loaded,
        load_detail,
        legacy_installed: false,
        legacy_path: None,
        legacy_label: "Headroom".to_string(),
        legacy_loaded: None,
        legacy_load_detail: Some(
            "Legacy launchd plists are macOS-only and do not apply on Linux.".to_string(),
        ),
    }
}

#[cfg(not(target_os = "linux"))]
fn launch_agent_runtime_status() -> LaunchAgentRuntimeStatus {
    const APP_BUNDLE_ID: &str = "com.tarunagarwal.mac-ai-switchboard";
    const LEGACY_LABEL: &str = "Headroom";
    let launch_agents_dir = user_home_dir().join("Library").join("LaunchAgents");
    let managed_path = launch_agents_dir.join(format!("{APP_BUNDLE_ID}.plist"));
    let legacy_path = launch_agents_dir.join("Headroom.plist");
    let (loaded, load_detail) = launch_agent_loaded_status(APP_BUNDLE_ID);
    let (legacy_loaded, legacy_load_detail) = launch_agent_loaded_status(LEGACY_LABEL);
    LaunchAgentRuntimeStatus {
        installed: managed_path.exists(),
        path: Some(managed_path.display().to_string()),
        label: APP_BUNDLE_ID.to_string(),
        loaded,
        load_detail,
        legacy_installed: legacy_path.exists(),
        legacy_path: Some(legacy_path.display().to_string()),
        legacy_label: LEGACY_LABEL.to_string(),
        legacy_loaded,
        legacy_load_detail,
    }
}

#[cfg(not(target_os = "linux"))]
fn launch_agent_loaded_status(label: &str) -> (Option<bool>, Option<String>) {
    #[cfg(target_os = "macos")]
    {
        let uid = unsafe { libc::getuid() };
        let target = format!("gui/{uid}/{label}");
        match Command::new("launchctl").args(["print", &target]).output() {
            Ok(output) if output.status.success() => (
                Some(true),
                Some(format!("launchctl reports {target} is loaded.")),
            ),
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let stdout = String::from_utf8_lossy(&output.stdout);
                let combined = format!("{stderr}{stdout}").to_lowercase();
                if combined.contains("could not find service")
                    || combined.contains("service is not loaded")
                    || combined.contains("no such process")
                    || output.status.code() == Some(113)
                {
                    (
                        Some(false),
                        Some(format!("launchctl does not report {target} as loaded.")),
                    )
                } else {
                    (
                        None,
                        Some(format!(
                            "launchctl could not determine {target} load state."
                        )),
                    )
                }
            }
            Err(err) => (
                None,
                Some(format!("launchctl load-state check failed: {err}")),
            ),
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = label;
        (
            None,
            Some("LaunchAgent load-state checks are only available on macOS.".to_string()),
        )
    }
}

fn backend_runtime_status() -> BackendRuntimeStatus {
    let port = crate::backend_port::get();
    BackendRuntimeStatus {
        reachable: proxy_port_accepts_connection(),
        bind_address: format!("127.0.0.1:{port}"),
        port,
        default_port: crate::backend_port::DEFAULT_BACKEND_PORT,
        fallback_range_start: crate::backend_port::FALLBACK_RANGE_START,
        fallback_range_end: crate::backend_port::FALLBACK_RANGE_END,
    }
}

pub(crate) fn headroom_proxy_reachable() -> bool {
    is_headroom_proxy_reachable()
}

fn is_headroom_proxy_reachable() -> bool {
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(1500))
        .build()
    {
        Ok(client) => client,
        Err(_) => return false,
    };

    ["127.0.0.1", "localhost"].iter().any(|host| {
        client
            .get(format!("http://{host}:6767/readyz"))
            .send()
            .map(|response| response.status().is_success())
            .unwrap_or(false)
    })
}

fn kill_processes_by_command_pattern(pattern: &str) -> Result<()> {
    #[cfg(unix)]
    {
        let status = Command::new("pkill")
            .args(["-f", pattern])
            .status()
            .with_context(|| format!("running pkill for pattern '{pattern}'"))?;

        if status.success() || status.code() == Some(1) {
            return Ok(());
        }

        return Err(anyhow!(
            "pkill exited with status {:?} for pattern '{}'",
            status.code(),
            pattern
        ));
    }

    #[cfg(not(unix))]
    {
        let _ = pattern;
        Ok(())
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
