use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::Local;
use serde_json::{json, Value};

use super::{
    aggregate_rtk_command_families, bootstrap_requirements_lock_for_target,
    classify_kompress_prefetch_failure, command_family, extract_required_pydantic_core_version,
    format_all_foreign_bail, format_already_running_bail, headroom_entrypoint_startup_args,
    headroom_python_startup_args, looks_like_corrupt_venv_error, parse_major_minor_patch,
    parse_pid_from_lsof_detail, probe_backend_readyz_ok, proxy_argv_contains_expected_flags_for,
    read_rtk_command_families_from_db, receipt_requires_atomic_rebuild, reclaim_orphan_proxy,
    redact_sensitive, repair_console_script_interpreter, requirements_lock_sha,
    rtk_distribution_artifact, run_command, sanitize_log_variant, sha256_bytes,
    summarize_kompress_prefetch_failure, verify_sha256_file, wait_for_port_free, CommandFailure,
    HeadroomRelease, ManagedRuntime, PipOutputCapture, RtkHistoryRow, ToolManager, UpgradeOutcome,
    ATOMIC_REBUILD_FLOOR_VERSION, CAVEMAN_LEVEL_COMPACT_CHINESE, CAVEMAN_LEVEL_SCOPED, RTK_VERSION,
};
use crate::backend_port;
use crate::models::SavingsMode;
use crate::port_conflict;
use std::net::TcpListener;

struct AppStorageEnvGuard {
    prev_xdg: Option<std::ffi::OsString>,
    _temp_dir: std::path::PathBuf,
}

impl AppStorageEnvGuard {
    fn new() -> Self {
        let prev_xdg = std::env::var_os("XDG_DATA_HOME");
        let temp_dir = unique_temp_dir("app-storage");
        std::env::set_var("XDG_DATA_HOME", &temp_dir);
        Self {
            prev_xdg,
            _temp_dir: temp_dir,
        }
    }
}

impl Drop for AppStorageEnvGuard {
    fn drop(&mut self) {
        match self.prev_xdg.take() {
            Some(value) => std::env::set_var("XDG_DATA_HOME", value),
            None => std::env::remove_var("XDG_DATA_HOME"),
        }
    }
}

fn cmd_failure_with_stderr(stderr: &str) -> anyhow::Error {
    anyhow::Error::new(CommandFailure {
        program: "/runtime/venv/bin/headroom".into(),
        args: vec!["mcp".into(), "install".into()],
        stdout: String::new(),
        stderr: stderr.into(),
        exit_code: Some(1),
        signal: None,
    })
}

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time went backwards")
        .as_nanos();
    std::env::temp_dir().join(format!("{prefix}-{nanos}"))
}

fn write_executable(path: &std::path::Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, body).expect("write script");
    let mut perms = fs::metadata(path).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).expect("chmod");
}

fn seed_test_runtime(prefix: &str) -> (PathBuf, ManagedRuntime, ToolManager) {
    let root = unique_temp_dir(prefix);
    let runtime = ManagedRuntime::bootstrap_root(&root);
    runtime.ensure_layout().expect("layout");
    fs::create_dir_all(&runtime.venv_dir).expect("venv dir");
    fs::write(runtime.venv_dir.join("marker"), b"live-v1").expect("marker");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        br#"{"version":"0.0.1"}"#,
    )
    .expect("receipt");
    let manager = ToolManager::new(runtime.clone());
    (root, runtime, manager)
}

struct TestHome {
    root: PathBuf,
    previous_home: Option<std::ffi::OsString>,
}

impl TestHome {
    fn new(prefix: &str) -> Self {
        let root = unique_temp_dir(prefix);
        fs::create_dir_all(&root).expect("create home");
        let previous_home = std::env::var_os("HOME");
        std::env::set_var("HOME", &root);
        Self {
            root,
            previous_home,
        }
    }
}

impl Drop for TestHome {
    fn drop(&mut self) {
        match self.previous_home.take() {
            Some(home) => std::env::set_var("HOME", home),
            None => std::env::remove_var("HOME"),
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[path = "tool_manager_tests/part1.rs"]
mod part1;
#[path = "tool_manager_tests/part2.rs"]
mod part2;
#[path = "tool_manager_tests/part3.rs"]
mod part3;
#[path = "tool_manager_tests/part4.rs"]
mod part4;
#[path = "tool_manager_tests/part5.rs"]
mod part5;
#[path = "tool_manager_tests/part6.rs"]
mod part6;
