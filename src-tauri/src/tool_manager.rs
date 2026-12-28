use std::fs::OpenOptions;
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use parking_lot::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Utc};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tar::Archive;

use crate::backend_port::{self, AllForeign, SelectedFallback};
use crate::headroom_learn::{
    claude_project_memory_file, read_headroom_learn_metadata_from_path, HeadroomLearnMetadata,
    HeadroomLearnProjectSummary,
};
use crate::models::{ManagedTool, RepoMemoryMcpServiceStatus, ToolStatus};
use crate::process_runner::{
    build_command, exit_status_signal, run_command, run_command_streaming,
    run_command_with_timeout, CommandFailure,
};
pub(crate) use crate::runtime_distribution::{
    available_disk_bytes, bootstrap_requirements_lock, download_to_path,
    download_to_path_with_progress, headroom_wheel_artifact, pip_line_to_progress,
    python_distribution_artifact, requirements_lock_sha, rtk_distribution_artifact,
    HeadroomRelease, InPlaceUpgradeContext, PipOutputCapture, RuntimeMaintenanceKind,
    UpgradeOutcome, HEADROOM_PINNED_VERSION, RTK_VERSION,
};
#[cfg(test)]
use crate::runtime_distribution::{
    bootstrap_requirements_lock_for_target, sha256_bytes, verify_sha256_file,
};

/// Pinned headroom-ai version. Upgrade logic is disabled; this exact version
/// will be installed if the currently-installed version differs.
///
/// 0.20.x–0.24.x upstream shipped a maturin/Rust-native wheel that was both
/// per-Python-version and per-platform (e.g. `cp312-cp312-macosx_11_0_arm64`,
/// upstream #355). Starting with 0.25.0 the native module is built against the
/// CPython stable ABI (abi3, upstream #516), so a single `cp310-abi3` wheel per
/// platform now covers every CPython >= 3.10 — the pin below
/// (`cp310-abi3-macosx_11_0_arm64`) installs cleanly on our bundled cp312 and
/// stays valid if `PYTHON_STANDALONE_RELEASE` later moves to 3.13+. Only the
/// per-platform axis still matters: if Linux is ever added to the release matrix
/// (release-macos.yml builds macOS arm64 only today), re-pick the matching
/// `*-manylinux_*` abi3 wheel from
/// https://pypi.org/pypi/headroom-ai/<version>/json and add a per-platform
/// wheel-picker (mirroring `python_distribution_artifact`).
const HEADROOM_SMOKE_TEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Upper bound on the one-time `learn --verbosity` baseline seed run before
/// proxy start. Typical runs are a few seconds (a ~100MB transcript project
/// seeds in ~3s); the cap only trips on pathological corpora, after which the
/// proxy starts anyway and seeding retries next launch.
const HEADROOM_BASELINE_SEED_TIMEOUT: Duration = Duration::from_secs(30);
/// Index of pre-built wheels for sdist-only PyPI packages (e.g. hnswlib).
/// GitHub's expanded_assets endpoint serves HTML anchors pip can consume via --find-links.
const VENDOR_WHEELS_INDEX_URL: &str =
    "https://github.com/gglucass/headroom-desktop/releases/expanded_assets/vendor-wheels-v1";
// headroom binds on the backend port chosen at spawn time (default 6768);
// the intercept layer on 6767 forwards to it. The backend port is dynamic
// because something else on the machine (e.g. rapportd) can claim 6768 at
// login — see `backend_port` for the selection logic.
fn headroom_proxy_port() -> String {
    backend_port::get().to_string()
}
const HEADROOM_PROXY_URL: &str = "http://127.0.0.1:6767";
const MCP_METHOD_CLAUDE_CLI: &str = "claude_cli";
const MCP_METHOD_FALLBACK_JSON: &str = "fallback_json";
const MCP_METHOD_DIRECT_CLAUDE_JSON: &str = "direct_claude_json";

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum McpInstallMethod {
    ClaudeCli,
    FallbackJson,
    DirectClaudeJson,
}

impl McpInstallMethod {
    fn as_str(self) -> &'static str {
        match self {
            McpInstallMethod::ClaudeCli => MCP_METHOD_CLAUDE_CLI,
            McpInstallMethod::FallbackJson => MCP_METHOD_FALLBACK_JSON,
            McpInstallMethod::DirectClaudeJson => MCP_METHOD_DIRECT_CLAUDE_JSON,
        }
    }
}
const HEADROOM_STARTUP_POLL_MS: u64 = 250;
const HEADROOM_STARTUP_TIMEOUT_MS: u64 = 300_000;

/// Full-file SHA-256 values of historical headroom-requirements.lock shipments
/// whose pinned versions are byte-for-byte identical to the current lock.
/// Receipts holding one of these shas are treated as up-to-date; the receipt is
/// silently migrated to the comment-insensitive sha on next launch so the
/// entry can be dropped the next time the lock file actually changes.
///
/// When modifying the lock, re-evaluate: compare the stripped (comments and
/// blank lines removed) form of each legacy lock against the stripped current
/// lock. Drop any entry that no longer matches — those users need a real
/// reinstall.
const LEGACY_REQUIREMENTS_LOCK_SHAS: &[&str] = &[
    // The 0.25.0 and 0.26.0 bundles shared one lock byte-for-byte (identical
    // requires_dist). 0.27.0 actually moves pins (tree-sitter-language-pack
    // 1.8.1 -> 0.13.0 plus the spreadsheet extra: et-xmlfile/openpyxl/xlrd), so
    // the stripped lock sha changes. The 0.25.0/0.26.0 cohort's lock receipt is
    // now genuinely stale and SHOULD trigger a reinstall — do not whitelist the
    // old sha here. The list stays empty until a future no-op cosmetic lock edit
    // (comments/blank lines only, no pin moves) needs to be treated as
    // up-to-date.
];

pub const CAVEMAN_LEVEL_SCOPED: &str = "scoped";
pub const CAVEMAN_LEVEL_AGGRESSIVE: &str = "aggressive";
pub const CAVEMAN_LEVEL_COMPACT_CHINESE: &str = "compact_chinese";
const REPO_MEMORY_DISPLAY_VERSION: &str = "1";
const REPO_MEMORY_MCP_NAME: &str = "repo-memory";
const REPO_MEMORY_MCP_SMOKE_TEST_TIMEOUT: Duration = Duration::from_secs(10);

mod caveman;
pub(crate) mod compression_profiles;
mod headroom_receipt;
mod headroom_runtime;
mod leanctx;
mod markitdown;
mod ponytail;
mod proxy_runtime;
mod repo_memory;
mod rtk;

#[cfg(test)]
use headroom_receipt::parse_major_minor_patch;
use headroom_receipt::{receipt_requires_atomic_rebuild, ATOMIC_REBUILD_FLOOR_VERSION};
pub use leanctx::LeanctxSidecarStatus;
pub(crate) use markitdown::MarkitdownInstallationSnapshot;
#[allow(unused_imports)]
pub use proxy_runtime::running_proxy_argv;
pub use proxy_runtime::running_proxy_matches_expected_args;
use proxy_runtime::{
    apply_savings_mode_env, diagnose_proxy_port, extract_required_pydantic_core_version,
    format_all_foreign_bail, headroom_entrypoint_startup_args, headroom_python_startup_args,
    is_local_proxy_reachable, parse_pid_from_lsof_detail, reclaim_orphan_proxy,
    repair_console_script_interpreter, sanitize_log_variant, PortState,
};
#[cfg(test)]
use proxy_runtime::{
    format_already_running_bail, probe_backend_readyz_ok, proxy_argv_contains_expected_flags_for,
    redact_sensitive, wait_for_port_free,
};
pub(crate) use proxy_runtime::{newest_proxy_log_path, tail_log_file};
use repo_memory::{
    claude_code_has_headroom_mcp_server, claude_code_has_mcp_server, resolve_command_path,
    script_path as repo_memory_script_path, write_headroom_to_claude_json,
    write_mcp_server_to_claude_json,
};
pub use rtk::RtkGainSummary;
pub(crate) use rtk::RtkInstallationSnapshot;
#[cfg(test)]
pub(crate) use rtk::{
    aggregate_rtk_command_families, command_family, read_rtk_command_families_from_db,
    RtkHistoryRow,
};

#[derive(Debug, Clone)]
pub struct BootstrapStepUpdate {
    pub step: &'static str,
    pub message: String,
    pub eta_seconds: u64,
    pub percent: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedRuntime {
    pub root_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub bin_dir: PathBuf,
    pub python_dir: PathBuf,
    pub venv_dir: PathBuf,
    pub tools_dir: PathBuf,
    pub downloads_dir: PathBuf,
}

impl ManagedRuntime {
    pub fn bootstrap_root(base_dir: &Path) -> Self {
        let root_dir = base_dir.join("headroom");
        let runtime_dir = root_dir.join("runtime");
        let bin_dir = root_dir.join("bin");
        let python_dir = runtime_dir.join("python");
        let venv_dir = runtime_dir.join("venv");
        let tools_dir = root_dir.join("tools");
        let downloads_dir = root_dir.join("downloads");

        Self {
            root_dir,
            runtime_dir,
            bin_dir,
            python_dir,
            venv_dir,
            tools_dir,
            downloads_dir,
        }
    }

    pub fn ensure_layout(&self) -> Result<()> {
        std::fs::create_dir_all(&self.root_dir)
            .with_context(|| format!("creating {}", self.root_dir.display()))?;
        std::fs::create_dir_all(&self.runtime_dir)
            .with_context(|| format!("creating {}", self.runtime_dir.display()))?;
        std::fs::create_dir_all(&self.bin_dir)
            .with_context(|| format!("creating {}", self.bin_dir.display()))?;
        std::fs::create_dir_all(&self.tools_dir)
            .with_context(|| format!("creating {}", self.tools_dir.display()))?;
        std::fs::create_dir_all(&self.downloads_dir)
            .with_context(|| format!("creating {}", self.downloads_dir.display()))?;
        Ok(())
    }

    pub fn standalone_python(&self) -> PathBuf {
        self.python_dir.join("bin").join("python3")
    }

    pub fn managed_python(&self) -> PathBuf {
        self.venv_dir.join("bin").join("python3")
    }

    pub fn managed_pip(&self) -> PathBuf {
        self.venv_dir.join("bin").join("pip")
    }

    pub fn ready_flag(&self) -> PathBuf {
        self.venv_dir.join("READY")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root_dir.join("logs")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedToolManifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub runtime: String,
    pub source_url: String,
    pub version: String,
    pub checksum: Option<String>,
    pub required: bool,
}

#[derive(Debug, Clone)]
pub struct ToolManager {
    runtime: ManagedRuntime,
    manifests: Vec<ManagedToolManifest>,
    log_marker_cache: Arc<Mutex<Option<ToolLogMarkerCache>>>,
    leanctx_process: Arc<Mutex<Option<Child>>>,
}

#[derive(Debug, Clone)]
struct ToolLogMarkerCache {
    tool_id: String,
    path: PathBuf,
    modified: std::time::SystemTime,
    result: Option<bool>,
}

/// Result of a best-effort kompress model prefetch.
pub enum KompressPrefetchOutcome {
    /// Model successfully downloaded and cached.
    Downloaded,
    /// Subprocess exited non-zero. `cause` is a coarse category plus the last
    /// meaningful line of `kompress-prefetch.log`, suitable for Sentry.
    Failed { cause: String },
}

/// Build a short, Sentry-friendly cause from the tail of the prefetch log.
/// The leading `[category]` keeps related failures grouped; the trailing line
/// carries the specific error for triage.
fn summarize_kompress_prefetch_failure(log_path: &Path) -> String {
    let contents = std::fs::read_to_string(log_path).unwrap_or_default();
    let lines: Vec<&str> = contents.lines().collect();
    let start = lines.len().saturating_sub(40);
    let tail = lines[start..].join("\n");

    let category = classify_kompress_prefetch_failure(&tail);
    let detail: String = tail
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .next_back()
        .unwrap_or("(no output in kompress-prefetch.log)")
        .chars()
        .take(200)
        .collect();

    format!("[{category}] {detail}")
}

/// Bucket a prefetch-log tail into a coarse, stable failure category.
fn classify_kompress_prefetch_failure(tail: &str) -> &'static str {
    let t = tail.to_lowercase();
    if t.is_empty() {
        "no output"
    } else if t.contains("sigabrt") || t.contains("aborted") {
        "native abort"
    } else if t.contains("no space left") || t.contains("disk full") || t.contains("errno 28") {
        "disk full"
    } else if t.contains("connection")
        || t.contains("timed out")
        || t.contains("timeout")
        || t.contains("name resolution")
        || t.contains("failed to resolve")
        || t.contains("max retries exceeded")
        || t.contains("ssl")
        || t.contains("httperror")
    {
        "network"
    } else if t.contains("permission denied") {
        "permission denied"
    } else {
        "other"
    }
}

mod impl_bootstrap;
mod impl_core;
mod impl_inplace;
mod impl_mcp;
mod impl_recovery;
mod impl_upgrade;

impl ToolManager {}

fn headroom_propagated_proxy_log_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let path = PathBuf::from(home)
        .join(".headroom")
        .join("logs")
        .join("proxy.log");
    if path.exists() {
        Some(path)
    } else {
        None
    }
}

/// Recursively collect every `.so` / `.dylib` under `dir`. Used by
/// `ad_hoc_sign_venv_natives` to enumerate the native extensions pip
/// dropped into the venv. Symlinks are followed via `read_dir`'s default
/// behavior on macOS, but `file_type` is checked so we don't recurse into
/// non-directories. Errors propagate so the caller can log + skip.
fn collect_native_extensions(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("read_dir {}", dir.display()))? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            collect_native_extensions(&path, out)?;
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if ext == "so" || ext == "dylib" {
                out.push(path);
            }
        }
    }
    Ok(())
}

/// Hash a requirements lock file ignoring comments and blank lines, so that
/// header/comment churn does not force a full `pip install` on upgrade.
fn run_python_command(python: &Path, args: &[&str], cwd: &Path) -> Result<()> {
    run_command(python, args, cwd)
}

/// Path to the output-shaper savings ledger. Mirrors headroom's
/// `workspace_dir()` default of `~/.headroom` (neither the proxy nor the
/// seeding run sets `HEADROOM_WORKSPACE_DIR`, so both resolve here).
fn output_savings_ledger_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join(".headroom")
            .join("output_savings.json"),
    )
}

/// True once the verbosity baseline has been seeded (non-empty sample count).
/// The persisted baseline does not carry a `total_samples` field — that is a
/// computed property of the in-memory model. On disk the total observation
/// count lives in `baseline.glob.n` (the global accumulator), so that is what
/// we gate on. The proxy reports the savings estimate as unavailable until a
/// baseline with observations exists.
fn verbosity_baseline_present() -> bool {
    let Some(path) = output_savings_ledger_path() else {
        return false;
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|json| {
            json.get("baseline")
                .and_then(|b| b.get("glob"))
                .and_then(|g| g.get("n"))
                .and_then(|n| n.as_u64())
        })
        .is_some_and(|n| n > 0)
}

/// Real project root (the transcript `cwd`) of the Claude Code project with the
/// most transcript bytes under `~/.claude/projects`. Reading `cwd` from a
/// transcript avoids lossily decoding the mangled `~/.claude/projects` dir name
/// — it is exactly the path headroom's plugin resolves to, so `--project <cwd>`
/// matches. Returns `None` when no non-empty transcript exists.
fn busiest_claude_project_cwd() -> Option<String> {
    let home = std::env::var_os("HOME")?;
    let projects_dir = PathBuf::from(home).join(".claude").join("projects");

    let mut best: Option<(u64, PathBuf)> = None;
    for entry in std::fs::read_dir(&projects_dir).ok()?.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let mut bytes = 0u64;
        if let Ok(files) = std::fs::read_dir(&dir) {
            for f in files.flatten() {
                let p = f.path();
                if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    if let Ok(meta) = f.metadata() {
                        bytes += meta.len();
                    }
                }
            }
        }
        if bytes > 0 && best.as_ref().is_none_or(|(b, _)| bytes > *b) {
            best = Some((bytes, dir));
        }
    }

    project_cwd_from_transcript_dir(&best?.1)
}

/// Pull the `cwd` field from the first transcript line that has one. Reads at
/// most a few lines so a multi-hundred-MB transcript dir stays cheap.
fn project_cwd_from_transcript_dir(dir: &Path) -> Option<String> {
    use std::io::{BufRead, BufReader};
    for f in std::fs::read_dir(dir).ok()?.flatten() {
        let p = f.path();
        if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let Ok(file) = std::fs::File::open(&p) else {
            continue;
        };
        for line in BufReader::new(file).lines().take(50).map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                if let Some(cwd) = v.get("cwd").and_then(|c| c.as_str()) {
                    if !cwd.is_empty() {
                        return Some(cwd.to_string());
                    }
                }
            }
        }
    }
    None
}

/// Runs a pip install invocation with retries on transient failures.
///
/// pip's own `--retries` flag only covers connection establishment, not
/// mid-stream read timeouts, so a single TCP stall during a wheel download
/// can fail the whole bootstrap (see Sentry bootstrap_failed reports). We
/// retry the full invocation; pip's cachecontrol layer persists partial
/// responses so retries resume cheaply instead of redownloading from zero.
fn run_pip_install_with_retries(python: &Path, args: &[&str], cwd: &Path) -> Result<()> {
    run_pip_install_with_retries_streaming(python, args, cwd, |_| {})
}

/// Translate a pip stdout/stderr line into a progress update, or None for
/// noise. Counter-based monotonic advance inside `[base_percent, max_percent-1]`:
/// we don't know the final dep count up-front, so each interesting line nudges
/// the bar forward and it saturates just below the parent step's ceiling.
// Compact representation of a pip-install failure for log/Sentry. The full
// CommandFailure Display dumps program + args + stdout + stderr, which the
// 400-char Sentry cap eats before any stderr lines appear. Pip's actual
// reason lives on stderr, so prefer the tail of stderr (or stdout if stderr
// is empty) plus exit code.
fn compact_pip_failure(err: &anyhow::Error) -> String {
    const TAIL_BUDGET: usize = 300;
    let Some(failure) = err.chain().find_map(|c| c.downcast_ref::<CommandFailure>()) else {
        return err.to_string();
    };
    let source = if !failure.stderr.trim().is_empty() {
        failure.stderr.as_str()
    } else {
        failure.stdout.as_str()
    };
    let trimmed = source.trim_end();
    let tail = if trimmed.len() > TAIL_BUDGET {
        let start = trimmed.len() - TAIL_BUDGET;
        let aligned = trimmed[start..]
            .find('\n')
            .map(|i| start + i + 1)
            .unwrap_or(start);
        &trimmed[aligned..]
    } else {
        trimmed
    };
    let exit = failure
        .exit_code
        .map(|c| c.to_string())
        .unwrap_or_else(|| "signal".into());
    format!("exit={exit}; stderr tail: {tail}")
}

/// Streaming variant of `run_pip_install_with_retries`. Each line emitted by
/// pip on stdout/stderr is piped through `on_line` as it arrives, so callers
/// can translate noteworthy pip events ("Collecting X", "Downloading Y",
/// "Installing collected packages", "Successfully installed") into
/// user-facing progress updates instead of staring at a static message for
/// the 60–90 seconds a large pip install takes.
fn run_pip_install_with_retries_streaming<F>(
    python: &Path,
    args: &[&str],
    cwd: &Path,
    mut on_line: F,
) -> Result<()>
where
    F: FnMut(&str),
{
    const MAX_ATTEMPTS: u32 = 3;
    const BACKOFFS_SECS: &[u64] = &[2, 5];
    let mut last_err: Option<anyhow::Error> = None;
    for attempt in 1..=MAX_ATTEMPTS {
        match run_command_streaming(python, args, cwd, &mut on_line) {
            Ok(()) => return Ok(()),
            Err(err) => {
                if attempt < MAX_ATTEMPTS {
                    log::info!(
                        "pip install attempt {}/{} failed (will retry): {}",
                        attempt,
                        MAX_ATTEMPTS,
                        err
                    );
                } else {
                    log::warn!(
                        "pip install attempt {}/{} failed (final): {}",
                        attempt,
                        MAX_ATTEMPTS,
                        compact_pip_failure(&err)
                    );
                }
                last_err = Some(err);
                if attempt < MAX_ATTEMPTS {
                    let idx = (attempt as usize - 1).min(BACKOFFS_SECS.len() - 1);
                    std::thread::sleep(std::time::Duration::from_secs(BACKOFFS_SECS[idx]));
                }
            }
        }
    }
    Err(last_err.expect("at least one attempt was made"))
}

/// Returns true when an `anyhow::Error` from a `headroom <subcommand>` shell-out
/// looks like the venv is missing pinned dependencies — i.e. Python died with
/// `ModuleNotFoundError` or `ImportError` before the CLI could run. This is the
/// recovery signal for a partial install that left the receipt's
/// `requirementsLockSha256` stamped but the venv contents incomplete.
fn looks_like_corrupt_venv_error(err: &anyhow::Error) -> bool {
    let Some(failure) = err.downcast_ref::<CommandFailure>() else {
        return false;
    };
    let stderr = failure.stderr.as_str();
    stderr.contains("ModuleNotFoundError") || stderr.contains("ImportError")
}

/// Structured error emitted when the headroom proxy subprocess fails to open
/// its port. Capture sites downcast to pull the log tail into Sentry `extra`
/// fields, which are not subject to the 8KB message cap.
#[derive(Debug)]
pub struct HeadroomStartupFailure {
    pub program: String,
    pub args: Vec<String>,
    pub log_path: String,
    pub log_tail: String,
    pub reason: String,
}

impl std::fmt::Display for HeadroomStartupFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {} {} (log: {}){}",
            self.program,
            self.args.join(" "),
            self.reason,
            self.log_path,
            if self.log_tail.is_empty() {
                String::new()
            } else {
                format!("\n--- log tail ---\n{}\n--- end log ---", self.log_tail)
            }
        )
    }
}

impl std::error::Error for HeadroomStartupFailure {}

#[cfg(test)]
#[path = "tool_manager_tests.rs"]
mod tests;
