use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::client_connectors::{
    planned_connector_has_implemented_setup, CONNECTOR_MANIFEST_JSON, PLANNED_CLIENT_SPECS,
    PLANNED_CONFIG_CREATION_STEPS, PLANNED_CONFIG_CREATION_STEP_IDS,
};
use crate::client_paths::{
    grok_config_path, planned_sidecar_routing_path, SWITCHBOARD_ROUTING_FILE,
};
use crate::client_provider_configs::HEADROOM_OPENAI_BASE_URL;
use crate::models::{
    ClientConnectorSupportStatus, ClientHealth, ClientStatus, CodexThreadRetaggingMode,
    CodexThreadRetaggingSettings, ManagedRollbackExecutionStatus, SwitchboardMode,
};

use super::{
    build_headroom_markitdown_hook, build_headroom_rtk_hook, build_markitdown_codex_nudge,
    build_markitdown_office_nudge, claude_code_user_state_exists, claude_hook_present_in_value,
    codex_home, default_shell_targets_for_family, entry_contains_hook, find_on_path_entries,
    list_client_connectors, normalize_setup_state, normalized_setup_id, nvm_binary_candidates,
    parse_json_object, planned_switchboard_sidecar_matches, remove_managed_block,
    remove_pre_tool_use_markers, serialize_paths, shell_block_contains_in_files,
    shell_block_contains_text_in_files, shell_double_quote, strip_headroom_hook_from_settings,
    upsert_managed_block, write_file_if_changed, ClientSetupState,
};
use crate::client_connector_status::MANAGED_CLIENT_SPECS;
use crate::client_footprint;
use crate::client_paths::{zed_config_path, OPENCODE_CONFIG_FILE};
use rusqlite::Connection;

fn test_cursor_root(home: &std::path::Path) -> PathBuf {
    crate::client_paths::cursor_config_root(home)
}

fn test_windsurf_root(home: &std::path::Path) -> PathBuf {
    crate::client_paths::windsurf_config_root(home)
}

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time went backwards")
        .as_nanos();
    std::env::temp_dir().join(format!("{prefix}-{nanos}"))
}

/// RAII-style guard that snapshots HOME / XDG_DATA_HOME / SHELL, points
/// them at a fresh tempdir, and restores them on drop. Used to keep
/// lifecycle tests from touching the developer's real profile.
static TEST_HOME_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();

struct TestHome {
    _lock: std::sync::MutexGuard<'static, ()>,
    _tmp: tempfile::TempDir,
    home: PathBuf,
    prev_home: Option<std::ffi::OsString>,
    prev_continue: Option<std::ffi::OsString>,
    prev_xdg: Option<std::ffi::OsString>,
    prev_shell: Option<std::ffi::OsString>,
    prev_codex: Option<std::ffi::OsString>,
    prev_goose_env: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl TestHome {
    fn new() -> Self {
        let lock = TEST_HOME_LOCK
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .expect("lock test home env");
        let tmp = tempfile::tempdir().expect("create temp home");
        let home = tmp.path().to_path_buf();
        let prev_home = std::env::var_os("HOME");
        let prev_continue = std::env::var_os("CONTINUE_PATH_ROOT");
        let prev_xdg = std::env::var_os("XDG_DATA_HOME");
        let prev_shell = std::env::var_os("SHELL");
        let prev_codex = std::env::var_os("CODEX_HOME");
        let goose_env_keys = [
            "GOOSE_PROVIDER",
            "OPENAI_HOST",
            "OPENAI_BASE_URL",
            "OPENAI_BASE_PATH",
            "ANTHROPIC_HOST",
        ];
        let prev_goose_env = goose_env_keys
            .iter()
            .map(|key| (*key, std::env::var_os(key)))
            .collect::<Vec<_>>();
        std::env::set_var("HOME", &home);
        std::env::set_var("CONTINUE_PATH_ROOT", home.join(".continue"));
        std::env::set_var("XDG_DATA_HOME", home.join(".local").join("share"));
        // Force a deterministic shell family so tests don't depend on the
        // dev's login shell.
        std::env::set_var("SHELL", "/bin/zsh");
        // Clear any real CODEX_HOME so codex_home() falls back to the temp
        // $HOME/.codex and the Codex tests stay hermetic on dev machines.
        std::env::remove_var("CODEX_HOME");
        // Goose treats endpoint environment variables as higher priority
        // than config.yaml. Clear them for fixture-home lifecycle tests so
        // the native adapter exercises its documented persisted schema;
        // the original values are restored by Drop.
        for (key, _) in &prev_goose_env {
            std::env::remove_var(key);
        }
        // Mirror what the app does at startup so write_setup_state has a
        // config dir to land in.
        crate::storage::ensure_data_dirs(&crate::storage::app_data_dir())
            .expect("ensure_data_dirs in test home");
        TestHome {
            _lock: lock,
            _tmp: tmp,
            home,
            prev_home,
            prev_continue,
            prev_xdg,
            prev_shell,
            prev_codex,
            prev_goose_env,
        }
    }

    fn path(&self) -> &Path {
        &self.home
    }
}

impl Drop for TestHome {
    fn drop(&mut self) {
        match self.prev_home.take() {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
        match self.prev_continue.take() {
            Some(v) => std::env::set_var("CONTINUE_PATH_ROOT", v),
            None => std::env::remove_var("CONTINUE_PATH_ROOT"),
        }
        match self.prev_xdg.take() {
            Some(v) => std::env::set_var("XDG_DATA_HOME", v),
            None => std::env::remove_var("XDG_DATA_HOME"),
        }
        match self.prev_shell.take() {
            Some(v) => std::env::set_var("SHELL", v),
            None => std::env::remove_var("SHELL"),
        }
        match self.prev_codex.take() {
            Some(v) => std::env::set_var("CODEX_HOME", v),
            None => std::env::remove_var("CODEX_HOME"),
        }
        for (key, value) in self.prev_goose_env.drain(..) {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

/// RTK is opt-in: its PATH block and Claude Code hook are only wired when the
/// managed binary exists on disk. Drop a fake one at the default location so
/// tests covering a fully-configured environment exercise the RTK wiring.
fn seed_installed_rtk() {
    let rtk = super::default_headroom_rtk_path();
    fs::create_dir_all(rtk.parent().unwrap()).unwrap();
    fs::write(&rtk, "#!/bin/sh\n").unwrap();
}

fn read_settings_json(path: &Path) -> serde_json::Value {
    let raw = fs::read_to_string(path).expect("read settings.json");
    serde_json::from_str(&raw).expect("parse settings.json")
}

fn seed_caveman_clients_configured() {
    super::write_setup_state(&ClientSetupState {
        configured_clients: BTreeMap::from([
            ("claude_code".into(), "2026-06-27T00:00:00Z".into()),
            ("codex_cli".into(), "2026-06-27T00:00:01Z".into()),
        ]),
        remembered_clients: BTreeMap::new(),
        managed_shell_files: BTreeMap::new(),
        remembered_shell_files: BTreeMap::new(),
        rtk_disabled: false,
        switchboard_mode: None,
        savings_mode: None,
    })
    .expect("write setup state");
}

fn seed_codex_threads_db(path: &Path, rows: &[(&str, &str)]) {
    let conn = Connection::open(path).unwrap();
    conn.execute(
        "CREATE TABLE threads (id TEXT PRIMARY KEY, model_provider TEXT NOT NULL)",
        [],
    )
    .unwrap();
    for (id, provider) in rows {
        conn.execute(
            "INSERT INTO threads (id, model_provider) VALUES (?, ?)",
            [id, provider],
        )
        .unwrap();
    }
}

fn provider_count(path: &Path, provider: &str) -> i64 {
    let conn = Connection::open(path).unwrap();
    conn.query_row(
        "SELECT COUNT(*) FROM threads WHERE model_provider = ?1",
        [provider],
        |r| r.get(0),
    )
    .unwrap()
}

fn enable_codex_retagging() {
    crate::codex_threads::set_codex_thread_retagging_settings(CodexThreadRetaggingSettings {
        codex_thread_retagging: CodexThreadRetaggingMode::Enabled,
    })
    .unwrap();
}

#[path = "client_adapters_tests/part1.rs"]
mod part1;
#[path = "client_adapters_tests/part10.rs"]
mod part10;
#[path = "client_adapters_tests/part11.rs"]
mod part11;
#[path = "client_adapters_tests/part12.rs"]
mod part12;
#[path = "client_adapters_tests/part13.rs"]
mod part13;
#[path = "client_adapters_tests/part2.rs"]
mod part2;
#[path = "client_adapters_tests/part3.rs"]
mod part3;
#[path = "client_adapters_tests/part4.rs"]
mod part4;
#[path = "client_adapters_tests/part5.rs"]
mod part5;
#[path = "client_adapters_tests/part6.rs"]
mod part6;
#[path = "client_adapters_tests/part7.rs"]
mod part7;
#[path = "client_adapters_tests/part8.rs"]
mod part8;
#[path = "client_adapters_tests/part9.rs"]
mod part9;
