use super::{
    app_quit_requested_properties, classify_upgrade_error, is_disk_full_signal,
    is_endpoint_protection_signal, is_port_conflict_failure, QuitSource,
};
use crate::activity_commands::{
    count_memories_created_today, fetch_transformations_feed_from,
    parse_request_count_from_stats_body, parse_request_counts_by_agent,
};
use crate::app_services_commands::{
    reject_contact_request_in_local_only, validate_contact_request_url,
};
// Local-only contact guard certification signal:
// reject_contact_request_in_local_only()? returns
// "Support/contact requests are disabled in local-only mode."
use crate::app_update_commands::{
    app_update_notification_body, beta_channel_enabled_from, build_release_updater_config,
    install_pending_update, is_prerelease_version, noop_app_update_progress_emitter,
    parse_updater_endpoint_list, resolve_release_updater_config, select_updater_endpoints,
    store_checked_update, AppUpdateProgress, AppUpdateProgressEmitter, AvailableAppUpdate,
    InstallPendingUpdateFuture, InstallableAppUpdate,
};
use crate::dashboard_commands::{lifetime_token_milestone_kind, zero_spend_affected_days};
use crate::learning_commands::{
    aggregate_live_learnings, check_headroom_learn_prereqs, delete_applied_pattern,
    empty_live_learnings_for_projects, extract_llm_failure_warnings, parse_live_learnings,
    pattern_matches_project, read_applied_patterns_for_project, LearnAgent,
};
use crate::models::{
    DailySavingsPoint, HeadroomLearnPrereqStatus, ManagedRollbackExecutionStatus,
    RepoFileIndexEntry, RepoIndexMetadata, RepoIntelligenceSummary,
};
use crate::repo_intelligence;
use crate::runtime_commands::watchdog_should_be_up;
use crate::runtime_diagnostics::{
    auto_resume_backoff, build_watchdog_give_up_report, classify_bootstrap_failure,
    cpu_rate_indicates_burn, is_network_download_signal, readyz_failed_checks_csv,
    readyz_failure_has_core_unhealthy, readyz_failure_is_upstream_only, BootstrapFailureKind,
};
use crate::state::AppState;
use crate::tray_runtime::{debounced_tray_runtime_visual, TrayRuntimeVisual};
use crate::tray_window::{
    compute_tray_window_position, physical_rect_from_rect, MonitorBounds, PhysicalRect,
};
use chrono::{TimeZone, Utc};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

struct LocalOnlyEnvGuard {
    prev_local: Option<std::ffi::OsString>,
    prev_remote: Option<std::ffi::OsString>,
}

impl LocalOnlyEnvGuard {
    fn enabled() -> Self {
        let prev_local = std::env::var_os("HEADROOM_LOCAL_ONLY");
        let prev_remote = std::env::var_os("HEADROOM_REMOTE_SERVICES");
        std::env::set_var("HEADROOM_LOCAL_ONLY", "1");
        std::env::remove_var("HEADROOM_REMOTE_SERVICES");
        Self {
            prev_local,
            prev_remote,
        }
    }
}

impl Drop for LocalOnlyEnvGuard {
    fn drop(&mut self) {
        match self.prev_local.take() {
            Some(value) => std::env::set_var("HEADROOM_LOCAL_ONLY", value),
            None => std::env::remove_var("HEADROOM_LOCAL_ONLY"),
        }
        match self.prev_remote.take() {
            Some(value) => std::env::set_var("HEADROOM_REMOTE_SERVICES", value),
            None => std::env::remove_var("HEADROOM_REMOTE_SERVICES"),
        }
    }
}

struct AppStorageEnvGuard {
    prev_xdg: Option<std::ffi::OsString>,
    prev_home: Option<std::ffi::OsString>,
}

impl AppStorageEnvGuard {
    fn isolated(root: &std::path::Path) -> Self {
        let prev_xdg = std::env::var_os("XDG_DATA_HOME");
        let prev_home = std::env::var_os("HOME");
        std::env::set_var("XDG_DATA_HOME", root);
        std::env::set_var("HOME", root);
        Self {
            prev_xdg,
            prev_home,
        }
    }
}

impl Drop for AppStorageEnvGuard {
    fn drop(&mut self) {
        match self.prev_xdg.take() {
            Some(value) => std::env::set_var("XDG_DATA_HOME", value),
            None => std::env::remove_var("XDG_DATA_HOME"),
        }
        match self.prev_home.take() {
            Some(value) => std::env::set_var("HOME", value),
            None => std::env::remove_var("HOME"),
        }
    }
}
use tauri::{LogicalPosition, LogicalSize, PhysicalSize, Position, Rect, Size};

const TEST_UPDATER_PUBLIC_KEY: &str = "test-updater-public-key";

struct FakePendingUpdate {
    metadata: AvailableAppUpdate,
    install_result: Result<(), String>,
}

impl InstallableAppUpdate for FakePendingUpdate {
    fn metadata(&self) -> AvailableAppUpdate {
        self.metadata.clone()
    }

    fn install(&mut self, _progress: AppUpdateProgressEmitter) -> InstallPendingUpdateFuture<'_> {
        Box::pin(async move { self.install_result.clone() })
    }
}

fn sample_available_update(version: &str) -> AvailableAppUpdate {
    AvailableAppUpdate {
        current_version: "0.2.9".into(),
        version: version.into(),
        published_at: Some("2026-04-02T12:00:00Z".into()),
        notes: Some("Bug fixes.".into()),
    }
}

fn daily_point(
    date: &str,
    savings_usd: f64,
    tokens_saved: u64,
    cost_usd: f64,
    tokens_sent: u64,
) -> DailySavingsPoint {
    DailySavingsPoint {
        date: date.into(),
        estimated_savings_usd: savings_usd,
        estimated_tokens_saved: tokens_saved,
        actual_cost_usd: cost_usd,
        total_tokens_sent: tokens_sent,
    }
}

fn repo_summary_fixture(repo_root: String, indexed_at: &str) -> RepoIntelligenceSummary {
    RepoIntelligenceSummary {
        indexed_at: indexed_at.to_string(),
        repo_root,
        indexer_version: Some(repo_intelligence::current_indexer_version().to_string()),
        total_files: 1,
        indexed_files: 1,
        skipped_files: 0,
        estimated_full_scan_tokens: 10,
        role_counts: BTreeMap::new(),
        index_metadata: Some(RepoIndexMetadata {
            schema_version: 1,
            indexer_version: repo_intelligence::current_indexer_version().to_string(),
            parser_version: "tree-sitter-graph-v2".to_string(),
            cache_key: "test".to_string(),
            cache_state: "unchanged".to_string(),
            index_mode: "cache_reuse".to_string(),
            reused_file_count: 1,
            changed_file_count: 0,
            removed_file_count: 0,
            rebuild_reason: None,
            generated_at: indexed_at.to_string(),
            previous_indexed_at: None,
            file_count: 1,
            indexed_file_count: 1,
            skipped_file_count: 0,
            file_fingerprints: vec![RepoFileIndexEntry {
                path: "src/App.tsx".to_string(),
                bytes: 10,
                modified_unix_ms: 0,
                fingerprint: "abc123".to_string(),
            }],
            skipped_files: Vec::new(),
            graph_inputs: Vec::new(),
        }),
        graph: None,
        packs: Vec::new(),
    }
}

fn learn_prereq(claude: bool, codex_cli: bool, codex_logged_in: bool) -> HeadroomLearnPrereqStatus {
    HeadroomLearnPrereqStatus {
        claude_cli_available: claude,
        claude_cli_path: claude.then(|| "/usr/bin/claude".to_string()),
        codex_cli_available: codex_cli,
        codex_cli_path: codex_cli.then(|| "/usr/bin/codex".to_string()),
        codex_logged_in,
    }
}

fn make_command_failure(stderr: &str) -> crate::process_runner::CommandFailure {
    crate::process_runner::CommandFailure {
        program: "/usr/bin/pip".into(),
        args: vec!["install".into()],
        stdout: String::new(),
        stderr: stderr.into(),
        exit_code: Some(1),
        signal: None,
    }
}

fn write_claude_md_with_headroom_block(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("CLAUDE.md");
    let content = "\
# Project notes

Some unrelated content.

<!-- headroom:learn:start -->
## Headroom Learned Patterns
*Auto-generated by `headroom learn`*

### First Section
- First bullet.
- Second bullet.

### Second Section
- Third bullet.
<!-- headroom:learn:end -->
";
    std::fs::write(&path, content).expect("write CLAUDE.md");
    path
}

#[path = "lib_tests/part1.rs"]
mod part1;
#[path = "lib_tests/part2.rs"]
mod part2;
#[path = "lib_tests/part3.rs"]
mod part3;
#[path = "lib_tests/part4.rs"]
mod part4;
#[path = "lib_tests/part5.rs"]
mod part5;
#[path = "lib_tests/part6.rs"]
mod part6;
