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

#[test]
fn rtk_command_family_aggregation_is_weighted_and_argument_free() {
    let rows = vec![
        RtkHistoryRow {
            timestamp: "2026-07-13T01:00:00Z".into(),
            original_cmd: "git status --short".into(),
            rtk_cmd: "rtk git status --short".into(),
            input_tokens: 100,
            output_tokens: 40,
            saved_tokens: 60,
            exec_time_ms: 10,
        },
        RtkHistoryRow {
            timestamp: "2026-07-13T02:00:00Z".into(),
            original_cmd: "git diff -- path/with-secret".into(),
            rtk_cmd: "rtk git diff -- path/with-secret".into(),
            input_tokens: 900,
            output_tokens: 300,
            saved_tokens: 600,
            exec_time_ms: 20,
        },
        RtkHistoryRow {
            timestamp: "2026-07-13T03:00:00Z".into(),
            original_cmd: "npm test".into(),
            rtk_cmd: "rtk npm test".into(),
            input_tokens: 50,
            output_tokens: 50,
            saved_tokens: 0,
            exec_time_ms: 30,
        },
    ];

    let families = aggregate_rtk_command_families(rows);
    assert_eq!(families.len(), 2);
    let git = families
        .iter()
        .find(|family| family.family == "git")
        .unwrap();
    assert_eq!(git.commands, 2);
    assert_eq!(git.input_tokens, 1_000);
    assert_eq!(git.output_tokens, 340);
    assert_eq!(git.saved_tokens, 660);
    assert_eq!(git.savings_pct, Some(66.0));
    assert_eq!(git.total_time_ms, 30);
    assert_eq!(git.avg_time_ms, Some(15));
    assert_eq!(
        git.last_observed_at.as_deref(),
        Some("2026-07-13T02:00:00Z")
    );
    assert_eq!(
        command_family("/usr/bin/cargo test --quiet", "rtk cargo test"),
        Some("cargo".into())
    );
    assert_eq!(
        command_family("echo 'secret token'", "rtk echo"),
        Some("echo".into())
    );
    assert_eq!(
        command_family("sk-proj_abc123456789012345678901234", "rtk sk-proj"),
        None
    );
}

#[test]
fn rtk_command_family_reader_is_read_only_and_aggregates_history_db() {
    let path = std::env::temp_dir().join(format!("rtk-history-{}.db", uuid::Uuid::new_v4()));
    let connection = rusqlite::Connection::open(&path).expect("open test database");
    connection
        .execute_batch(
            "CREATE TABLE commands (id INTEGER PRIMARY KEY, timestamp TEXT NOT NULL, original_cmd TEXT NOT NULL, rtk_cmd TEXT NOT NULL, input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL, saved_tokens INTEGER NOT NULL, savings_pct REAL NOT NULL, exec_time_ms INTEGER DEFAULT 0); INSERT INTO commands (timestamp, original_cmd, rtk_cmd, input_tokens, output_tokens, saved_tokens, savings_pct, exec_time_ms) VALUES ('2026-07-13T00:00:00Z', 'rg -n pattern src', 'rtk rg', 120, 20, 100, 83.3, 44);",
        )
        .expect("seed test database");
    drop(connection);

    let families = read_rtk_command_families_from_db(&path).expect("read test database");
    assert_eq!(families[0].family, "rg");
    assert_eq!(families[0].saved_tokens, 100);
    assert_eq!(families[0].avg_time_ms, Some(44));
    assert_eq!(
        families[0].last_observed_at.as_deref(),
        Some("2026-07-13T00:00:00Z")
    );
    let _ = fs::remove_file(path);
}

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

#[test]
fn repair_console_script_interpreter_rewrites_legacy_python_path() {
    let root = unique_temp_dir("repair-console-script");
    let bin = root.join("venv").join("bin");
    fs::create_dir_all(&bin).unwrap();
    let entrypoint = bin.join("headroom");
    let python = bin.join("python3");
    fs::write(&python, "#!/bin/sh\n").unwrap();
    fs::write(
        &entrypoint,
        "#!/bin/sh\n'''exec' \"/Users/t/Library/Application Support/Headroom/headroom/runtime/venv/bin/python3\" \"$0\" \"$@\"\n' '''\nimport sys\n",
    )
    .unwrap();

    repair_console_script_interpreter(&entrypoint, &python).unwrap();

    let updated = fs::read_to_string(&entrypoint).unwrap();
    assert!(updated.contains(&format!("'''exec' \"{}\"", python.display())));
    assert!(!updated.contains("Application Support/Headroom/headroom/runtime/venv/bin/python3"));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn classify_kompress_prefetch_failure_buckets_known_causes() {
    assert_eq!(classify_kompress_prefetch_failure(""), "no output");
    assert_eq!(
        classify_kompress_prefetch_failure("python3 abort trap: 6 (SIGABRT)"),
        "native abort"
    );
    assert_eq!(
        classify_kompress_prefetch_failure("OSError: [Errno 28] No space left on device"),
        "disk full"
    );
    assert_eq!(
        classify_kompress_prefetch_failure(
            "requests.exceptions.ConnectionError: Max retries exceeded with url"
        ),
        "network"
    );
    assert_eq!(
        classify_kompress_prefetch_failure("PermissionError: [Errno 13] Permission denied"),
        "permission denied"
    );
    assert_eq!(
        classify_kompress_prefetch_failure("ValueError: something unexpected"),
        "other"
    );
}

#[test]
fn summarize_kompress_prefetch_failure_uses_last_meaningful_line() {
    let dir = std::env::temp_dir().join(format!(
        "kompress-prefetch-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let log = dir.join("kompress-prefetch.log");
    fs::write(
        &log,
        "Downloading model...\nTraceback (most recent call last):\n  File x\nConnectionError: Max retries exceeded\n\n",
    )
    .unwrap();

    let cause = summarize_kompress_prefetch_failure(&log);
    assert_eq!(cause, "[network] ConnectionError: Max retries exceeded");

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn summarize_kompress_prefetch_failure_handles_missing_log() {
    let cause = summarize_kompress_prefetch_failure(&PathBuf::from("/no/such/prefetch.log"));
    assert_eq!(cause, "[no output] (no output in kompress-prefetch.log)");
}

#[test]
fn redact_sensitive_strips_anthropic_keys() {
    let line = "POST /v1/messages x-api-key: sk-ant-api03-AbCdEf-12_34 done";
    let out = redact_sensitive(line);
    assert!(!out.contains("sk-ant-"), "leak: {out}");
    assert!(out.contains("[REDACTED]"));
    assert!(out.contains("done"));
}

#[test]
fn redact_sensitive_strips_bearer_tokens() {
    let line = "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig trailing";
    let out = redact_sensitive(line);
    assert!(!out.contains("eyJhbGciOiJIUzI1NiJ9"), "leak: {out}");
    assert!(out.contains("[REDACTED]"));
    assert!(out.contains("trailing"));
}

#[test]
fn redact_sensitive_passes_through_clean_lines() {
    let line = "2026-05-03T20:31:34Z proxy started on 127.0.0.1:6767";
    assert_eq!(redact_sensitive(line), line);
}

#[test]
fn redact_sensitive_ignores_short_bearer_word() {
    // "Bearer" followed by something too short to be a real token shouldn't
    // be redacted — we don't want to nuke unrelated prose.
    let line = "the Bearer of the message is fine";
    assert_eq!(redact_sensitive(line), line);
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

#[test]
fn looks_like_corrupt_venv_error_matches_module_not_found() {
    let err = cmd_failure_with_stderr(
        "Traceback (most recent call last):\n\
         ...\n\
         ModuleNotFoundError: No module named 'opentelemetry'\n",
    );
    assert!(looks_like_corrupt_venv_error(&err));
}

#[test]
fn looks_like_corrupt_venv_error_matches_import_error() {
    let err = cmd_failure_with_stderr(
        "Traceback (most recent call last):\n\
         ImportError: cannot import name 'X' from partially initialized module 'Y'\n",
    );
    assert!(looks_like_corrupt_venv_error(&err));
}

#[test]
fn looks_like_corrupt_venv_error_ignores_unrelated_failures() {
    let err = cmd_failure_with_stderr("error: invalid --proxy-url\n");
    assert!(!looks_like_corrupt_venv_error(&err));
}

#[test]
fn looks_like_corrupt_venv_error_ignores_non_command_errors() {
    let err = anyhow::anyhow!("some other failure with ModuleNotFoundError in the message");
    // Only CommandFailure errors carry the structured stderr we trust as a
    // corrupt-venv signal — a bare anyhow message could be anything.
    assert!(!looks_like_corrupt_venv_error(&err));
}

#[test]
fn looks_like_corrupt_venv_error_survives_anyhow_context() {
    use anyhow::Context as _;
    let err = cmd_failure_with_stderr("ModuleNotFoundError: No module named 'opentelemetry'\n");
    let wrapped = Err::<(), _>(err)
        .context("configuring Headroom MCP integration")
        .unwrap_err();
    assert!(looks_like_corrupt_venv_error(&wrapped));
}

#[test]
fn requirements_lock_sha_ignores_comments_and_blank_lines() {
    let a = "# header one\n\nabsl-py==2.4.0\naiohttp==3.13.5\n";
    let b = "# header two — different\naiohttp==3.13.5\nabsl-py==2.4.0\n";
    let c = "absl-py==2.4.0\naiohttp==3.13.6\n";
    // Same pinned versions, different comments/whitespace → same hash.
    assert_eq!(requirements_lock_sha(a), requirements_lock_sha(a));
    // Order still matters (pip resolution order), so (a) and (b) differ.
    assert_ne!(requirements_lock_sha(a), requirements_lock_sha(b));
    // A real version bump changes the hash.
    assert_ne!(requirements_lock_sha(a), requirements_lock_sha(c));
    // Adding/removing a comment or blank line must not change the hash.
    let a_more_comments =
        "# header one\n# extra note\n\n\nabsl-py==2.4.0\n# inline\naiohttp==3.13.5\n";
    assert_eq!(
        requirements_lock_sha(a),
        requirements_lock_sha(a_more_comments)
    );
}

#[test]
fn run_command_failure_carries_structured_output() {
    let tmp = std::env::temp_dir();
    let err = run_command(
        std::path::Path::new("/bin/sh"),
        &["-c", "echo hi-out; echo hi-err 1>&2; exit 7"],
        &tmp,
    )
    .expect_err("command should have failed");

    let failure = err
        .chain()
        .find_map(|e| e.downcast_ref::<CommandFailure>())
        .expect("CommandFailure should be in the error chain");

    assert_eq!(failure.exit_code, Some(7));
    assert!(
        failure.stdout.contains("hi-out"),
        "stdout: {}",
        failure.stdout
    );
    assert!(
        failure.stderr.contains("hi-err"),
        "stderr: {}",
        failure.stderr
    );
    assert_eq!(failure.program, "/bin/sh");
}

#[test]
fn managed_python_paths_live_inside_headroom_root() {
    let root = std::env::temp_dir().join("headroom-tool-manager-test");
    let runtime = ManagedRuntime::bootstrap_root(&root);

    assert!(runtime.managed_python().starts_with(&runtime.root_dir));
    assert!(runtime.standalone_python().starts_with(&runtime.root_dir));
    assert!(runtime.managed_pip().starts_with(&runtime.root_dir));
    assert!(runtime.bin_dir.starts_with(&runtime.root_dir));
}

#[test]
fn kompress_marker_scan_treats_lazy_load_as_enabled() {
    let (root, runtime, manager) = seed_test_runtime("kompress-marker");
    fs::create_dir_all(runtime.logs_dir()).expect("logs dir");
    let enabled: &[&str] = &[
        "kompress: enabled",
        "kompress onnx loaded",
        "kompress pytorch loaded",
    ];
    let disabled: &[&str] = &["kompress: not installed", "kompress: disabled"];

    // Cold-cache startup logs "not installed"; a later first-use lazy load
    // logs "Kompress ONNX loaded". The most-recent marker (lazy load) wins,
    // so the desktop reports enabled without a restart.
    let log = runtime.logs_dir().join("kompress-lazy.log");
    fs::write(
        &log,
        "2026-06-12 10:00:00 - headroom.proxy - INFO - Kompress: not installed (pip install headroom-ai[ml])\n\
         2026-06-12 10:05:00 - headroom.proxy - INFO - Kompress ONNX loaded: chopratejas/kompress-v2-base backend=onnx\n",
    )
    .expect("write lazy log");
    assert_eq!(
        manager.scan_file_for_marker_state_cached("k-lazy", &log, enabled, disabled),
        Some(true),
        "a lazy-load line after a not-installed line should report enabled"
    );

    // A pure cold-cache log (no lazy load yet) still reports disabled.
    let log2 = runtime.logs_dir().join("kompress-cold.log");
    fs::write(
        &log2,
        "2026-06-12 10:00:00 - headroom.proxy - INFO - Kompress: not installed (pip install headroom-ai[ml])\n",
    )
    .expect("write cold log");
    assert_eq!(
        manager.scan_file_for_marker_state_cached("k-cold", &log2, enabled, disabled),
        Some(false),
        "a not-installed line with no later load should report disabled"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn rtk_distribution_artifact_is_pinned_to_current_release_with_checksum() {
    let artifact = rtk_distribution_artifact().expect("supported RTK target");

    assert!(artifact.url.contains(&format!("/v{RTK_VERSION}/")));
    assert!(
        artifact.sha256.is_some(),
        "RTK artifact checksum should be pinned"
    );
}

#[test]
fn tool_manifest_exposes_platform_rtk_checksum() {
    let root = std::env::temp_dir().join("headroom-tool-manager-manifest-test");
    let runtime = ManagedRuntime::bootstrap_root(&root);
    let manager = ToolManager::new(runtime);

    let rtk = manager
        .list_tools()
        .into_iter()
        .find(|tool| tool.id == "rtk")
        .expect("rtk manifest should exist");
    assert_eq!(rtk.version, RTK_VERSION);
    assert!(rtk.checksum.is_some(), "RTK checksum should be exposed");
}

#[test]
fn caveman_compact_chinese_level_round_trips() {
    let (_root, _runtime, manager) = seed_test_runtime("caveman-compact-chinese");

    manager.install_caveman().expect("install caveman");
    manager
        .set_caveman_level(CAVEMAN_LEVEL_COMPACT_CHINESE)
        .expect("set compact chinese");

    let caveman = manager
        .list_tools()
        .into_iter()
        .find(|tool| tool.id == "caveman")
        .expect("caveman manifest should exist");
    assert_eq!(manager.caveman_level(), CAVEMAN_LEVEL_COMPACT_CHINESE);
    assert_eq!(
        caveman.metadata.as_ref().and_then(|meta| meta.get("level")),
        Some(&json!(CAVEMAN_LEVEL_COMPACT_CHINESE))
    );
}

#[test]
fn caveman_unknown_level_falls_back_to_scoped() {
    let (_root, _runtime, manager) = seed_test_runtime("caveman-unknown-level");

    manager.install_caveman().expect("install caveman");
    manager
        .set_caveman_level("translate_everything")
        .expect("set unknown level");

    assert_eq!(manager.caveman_level(), CAVEMAN_LEVEL_SCOPED);
}

#[test]
fn rtk_installed_requires_binary_and_receipt() {
    let (root, runtime, manager) = seed_test_runtime("rtk-installed");

    assert!(!manager.rtk_installed(), "no binary or receipt yet");

    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nexit 0\n",
    );
    assert!(
        !manager.rtk_installed(),
        "binary alone should not count as installed"
    );

    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");
    assert!(manager.rtk_installed(), "binary + receipt should count");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn installed_rtk_version_reads_receipt() {
    let (root, runtime, manager) = seed_test_runtime("rtk-version");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nexit 0\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": "0.37.2-test" }))
        .expect("rtk receipt");

    assert_eq!(
        manager.installed_rtk_version().as_deref(),
        Some("0.37.2-test")
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn rtk_needs_install_true_when_binary_missing() {
    let (root, _runtime, manager) = seed_test_runtime("rtk-needs-install-missing");
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");
    assert!(manager.rtk_needs_install());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rtk_needs_install_true_when_version_stale() {
    let (root, runtime, manager) = seed_test_runtime("rtk-needs-install-stale");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nexit 0\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": "0.0.1-old" }))
        .expect("rtk receipt");
    assert!(manager.rtk_needs_install());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rtk_needs_install_false_when_current() {
    let (root, runtime, manager) = seed_test_runtime("rtk-needs-install-current");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nexit 0\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");
    assert!(!manager.rtk_needs_install());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn ensure_rtk_current_is_noop_when_already_current() {
    let (root, runtime, manager) = seed_test_runtime("rtk-ensure-current-noop");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nexit 0\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");
    let did_work = manager.ensure_rtk_current().expect("ensure_rtk_current");
    assert!(!did_work, "should skip install when already current");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn ensure_rtk_current_is_noop_when_binary_absent() {
    // RTK is opt-in: a missing binary means uninstalled/never-installed, so
    // launch must not create a fresh install.
    let (root, _runtime, manager) = seed_test_runtime("rtk-ensure-current-absent");
    let did_work = manager.ensure_rtk_current().expect("ensure_rtk_current");
    assert!(!did_work, "should not install rtk when binary is absent");
    assert!(!manager.rtk_installed(), "rtk must remain uninstalled");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn read_rtk_activity_reports_not_installed_when_missing() {
    let (root, _runtime, manager) = seed_test_runtime("rtk-not-installed");

    let lines = manager
        .read_rtk_activity(10)
        .expect("not-installed fallback");
    assert_eq!(lines, vec!["RTK is not installed yet.".to_string()]);

    let _ = fs::remove_dir_all(root);
}

#[test]
fn read_rtk_activity_returns_last_lines_from_session_output() {
    let (root, runtime, manager) = seed_test_runtime("rtk-activity");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nif [ \"$1\" = \"session\" ]; then\n  printf 'line-1\\nline-2\\nline-3\\nline-4\\n';\n  exit 0\nfi\nexit 9\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");

    let lines = manager.read_rtk_activity(2).expect("session output");
    assert_eq!(lines, vec!["line-3".to_string(), "line-4".to_string()]);

    let _ = fs::remove_dir_all(root);
}

#[test]
fn read_rtk_activity_surfaces_session_failures() {
    let (root, runtime, manager) = seed_test_runtime("rtk-activity-fail");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nif [ \"$1\" = \"session\" ]; then\n  echo 'session stdout';\n  echo 'session stderr' 1>&2;\n  exit 7\nfi\nexit 9\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");

    let err = manager
        .read_rtk_activity(10)
        .expect_err("failing session should surface an error");
    let msg = err.to_string();
    assert!(msg.contains("session stdout"), "stdout preserved: {msg}");
    assert!(msg.contains("session stderr"), "stderr preserved: {msg}");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn rtk_today_stats_returns_matching_daily_row() {
    let (root, runtime, manager) = seed_test_runtime("rtk-today");
    let today = Local::now().date_naive().to_string();
    let script = format!(
        "#!/usr/bin/env bash\nif [ \"$1\" = \"gain\" ]; then\n  cat <<'EOF'\n{{\"daily\":[{{\"date\":\"1999-01-01\",\"commands\":1,\"saved_tokens\":2}},{{\"date\":\"{today}\",\"commands\":7,\"saved_tokens\":1234}}]}}\nEOF\n  exit 0\nfi\nexit 9\n",
    );
    write_executable(&runtime.bin_dir.join("rtk"), &script);
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");

    let stats = manager.rtk_today_stats().expect("today stats");
    assert_eq!(stats.date, today);
    assert_eq!(stats.commands, 7);
    assert_eq!(stats.saved_tokens, 1234);
    assert_eq!(stats.input_tokens, 0);
    assert_eq!(stats.output_tokens, 0);
    assert_eq!(stats.savings_pct, None);
    assert_eq!(stats.total_time_ms, 0);
    assert_eq!(stats.avg_time_ms, None);

    let _ = fs::remove_dir_all(root);
}

#[test]
fn rtk_daily_stats_returns_all_daily_rows() {
    let (root, runtime, manager) = seed_test_runtime("rtk-daily");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nif [ \"$1\" = \"gain\" ]; then\n  echo '{\"daily\":[{\"date\":\"2026-06-24\",\"commands\":2,\"input_tokens\":900,\"output_tokens\":600,\"saved_tokens\":300,\"savings_pct\":33.3,\"total_time_ms\":1200,\"avg_time_ms\":600},{\"date\":\"2026-06-25\",\"commands\":7,\"input_tokens\":2000,\"output_tokens\":766,\"saved_tokens\":1234,\"savings_pct\":61.7,\"total_time_ms\":3500,\"avg_time_ms\":500}]}';\n  exit 0\nfi\nexit 9\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");

    let stats = manager.rtk_daily_stats().expect("daily stats");
    assert_eq!(stats.len(), 2);
    assert_eq!(stats[0].date, "2026-06-24");
    assert_eq!(stats[0].commands, 2);
    assert_eq!(stats[0].input_tokens, 900);
    assert_eq!(stats[0].output_tokens, 600);
    assert_eq!(stats[0].saved_tokens, 300);
    assert_eq!(stats[0].savings_pct, Some(33.3));
    assert_eq!(stats[0].total_time_ms, 1200);
    assert_eq!(stats[0].avg_time_ms, Some(600));
    assert_eq!(stats[1].date, "2026-06-25");
    assert_eq!(stats[1].commands, 7);
    assert_eq!(stats[1].input_tokens, 2000);
    assert_eq!(stats[1].output_tokens, 766);
    assert_eq!(stats[1].saved_tokens, 1234);
    assert_eq!(stats[1].savings_pct, Some(61.7));
    assert_eq!(stats[1].total_time_ms, 3500);
    assert_eq!(stats[1].avg_time_ms, Some(500));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn rtk_gain_summary_preserves_lifetime_token_and_timing_totals() {
    let (root, runtime, manager) = seed_test_runtime("rtk-summary");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nif [ \"$1\" = \"gain\" ]; then\n  echo '{\"summary\":{\"total_commands\":12,\"total_input\":1500,\"total_output\":600,\"total_saved\":900,\"avg_savings_pct\":60.0,\"total_time_ms\":3500,\"avg_time_ms\":292},\"daily\":[]}';\n  exit 0\nfi\nexit 9\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");

    let summary = manager.rtk_gain_summary().expect("summary");
    assert_eq!(summary.total_commands, 12);
    assert_eq!(summary.total_input, 1500);
    assert_eq!(summary.total_output, 600);
    assert_eq!(summary.total_saved, 900);
    assert_eq!(summary.avg_savings_pct, 60.0);
    assert_eq!(summary.total_time_ms, 3500);
    assert_eq!(summary.avg_time_ms, Some(292));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn rtk_today_stats_returns_none_when_today_absent() {
    let (root, runtime, manager) = seed_test_runtime("rtk-today-missing");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nif [ \"$1\" = \"gain\" ]; then\n  echo '{\"daily\":[{\"date\":\"1999-01-01\",\"commands\":1,\"saved_tokens\":2}]}';\n  exit 0\nfi\nexit 9\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");

    assert!(manager.rtk_today_stats().is_none());

    let _ = fs::remove_dir_all(root);
}

#[test]
fn rtk_today_stats_returns_none_on_command_failure() {
    let (root, runtime, manager) = seed_test_runtime("rtk-today-fail");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nif [ \"$1\" = \"gain\" ]; then\n  echo 'boom' 1>&2;\n  exit 4\nfi\nexit 9\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");

    assert!(manager.rtk_today_stats().is_none());

    let _ = fs::remove_dir_all(root);
}

#[test]
fn rtk_today_stats_returns_none_on_invalid_json() {
    let (root, runtime, manager) = seed_test_runtime("rtk-today-invalid-json");
    write_executable(
        &runtime.bin_dir.join("rtk"),
        "#!/usr/bin/env bash\nif [ \"$1\" = \"gain\" ]; then\n  echo 'not-json';\n  exit 0\nfi\nexit 9\n",
    );
    manager
        .write_tool_receipt("rtk", serde_json::json!({ "version": RTK_VERSION }))
        .expect("rtk receipt");

    assert!(manager.rtk_today_stats().is_none());

    let _ = fs::remove_dir_all(root);
}

#[test]
fn bootstrap_all_installs_into_temp_root_when_enabled() {
    if std::env::var("HEADROOM_RUN_NETWORK_TESTS").is_err() {
        return;
    }

    let root = std::env::temp_dir().join(format!("headroom-e2e-{}", uuid::Uuid::new_v4()));
    let runtime = ManagedRuntime::bootstrap_root(&root);
    let manager = ToolManager::new(runtime.clone());

    manager.bootstrap_all().expect("bootstrap succeeds");

    assert!(runtime.managed_python().exists());
    assert!(runtime.tools_dir.join("headroom.json").exists());
    assert!(runtime.bin_dir.join("rtk").exists());
}

#[test]
fn proxy_argv_matches_when_all_expected_flags_present() {
    std::env::remove_var("HEADROOM_FULL_MESSAGE_LOGGING");
    let argv = "/usr/bin/nice -n 5 /Users/x/headroom proxy --port 6768 --log-messages \
                --learn --no-memory-tools --no-memory-context --memory-db-path /tmp/m.db";
    assert!(proxy_argv_contains_expected_flags_for(
        argv,
        &SavingsMode::Balanced
    ));
}

#[test]
fn proxy_argv_mismatch_when_core_flags_missing() {
    let argv = "/Users/x/headroom proxy --port 6768";
    assert!(!proxy_argv_contains_expected_flags_for(
        argv,
        &SavingsMode::Balanced
    ));
}

#[test]
fn proxy_argv_requires_log_messages_only_during_explicit_opt_in() {
    std::env::set_var("HEADROOM_FULL_MESSAGE_LOGGING", "1");
    let argv = "headroom proxy --port 6768 --learn --no-memory-tools \
                --no-memory-context --memory-db-path /tmp/m.db";
    assert!(!proxy_argv_contains_expected_flags_for(
        argv,
        &SavingsMode::Balanced
    ));
    std::env::remove_var("HEADROOM_FULL_MESSAGE_LOGGING");
}

#[test]
fn proxy_argv_mismatch_when_learn_missing() {
    let argv = "headroom proxy --port 6768 --log-messages --no-memory-tools \
                --no-memory-context --memory-db-path /tmp/m.db";
    assert!(!proxy_argv_contains_expected_flags_for(
        argv,
        &SavingsMode::Balanced
    ));
}

#[test]
fn proxy_argv_match_does_not_get_fooled_by_negated_flag_substring() {
    // `--no-learn` contains `--learn` as a substring; whitespace tokenizing
    // ensures we don't false-positive on it.
    let argv = "headroom proxy --port 6768 --log-messages --no-learn \
                --no-memory-tools --no-memory-context --memory-db-path /tmp/m.db";
    assert!(!proxy_argv_contains_expected_flags_for(
        argv,
        &SavingsMode::Balanced
    ));
}

#[test]
fn proxy_argv_match_works_for_python_module_invocation() {
    let argv = "/Users/x/venv/bin/python3 -m headroom.proxy.server --port 6768 \
                --no-http2 --log-messages --learn --no-memory-tools --no-memory-context \
                --memory-db-path /tmp/m.db";
    assert!(proxy_argv_contains_expected_flags_for(
        argv,
        &SavingsMode::Balanced
    ));
}

#[test]
fn aggressive_proxy_argv_requires_tool_result_interception() {
    let balanced_argv = "headroom proxy --port 6768 --log-messages --learn \
                         --no-memory-tools --no-memory-context --memory-db-path /tmp/m.db";
    let aggressive_argv = "headroom proxy --port 6768 --log-messages \
                           --intercept-tool-results --learn --no-memory-tools \
                           --no-memory-context --memory-db-path /tmp/m.db";

    assert!(!proxy_argv_contains_expected_flags_for(
        balanced_argv,
        &SavingsMode::Aggressive
    ));
    assert!(proxy_argv_contains_expected_flags_for(
        aggressive_argv,
        &SavingsMode::Aggressive
    ));
}

#[test]
fn sanitize_log_variant_replaces_path_separators() {
    let raw = "proxy---memory-db-path-/Users/x/Library/Application Support/Headroom/memory.db";
    let cleaned = sanitize_log_variant(raw);
    assert!(
        !cleaned.contains('/'),
        "expected no slashes, got: {cleaned}"
    );
    assert!(!cleaned.contains('\\'));
    assert!(cleaned.contains("memory-db-path"));
}

#[test]
fn sanitize_log_variant_truncates_long_input() {
    let raw = "a".repeat(500);
    let cleaned = sanitize_log_variant(&raw);
    assert_eq!(cleaned.len(), 80);
}

#[test]
fn sanitize_log_variant_keeps_short_safe_input_unchanged() {
    let raw = "proxy---port-6768---log-messages---learn";
    let cleaned = sanitize_log_variant(raw);
    assert_eq!(cleaned, raw);
}

#[test]
fn parse_pid_from_lsof_detail_extracts_numeric_pid() {
    assert_eq!(parse_pid_from_lsof_detail("rapportd pid 594"), Some(594));
    assert_eq!(
        parse_pid_from_lsof_detail("python3.12 pid 1073"),
        Some(1073)
    );
    assert_eq!(
        parse_pid_from_lsof_detail("Google Chrome Helper pid 4242"),
        Some(4242)
    );
}

#[test]
fn parse_pid_from_lsof_detail_returns_none_for_unknown_or_malformed() {
    assert_eq!(parse_pid_from_lsof_detail("unknown process"), None);
    assert_eq!(parse_pid_from_lsof_detail(""), None);
    assert_eq!(
        parse_pid_from_lsof_detail("rapportd pid not-a-number"),
        None
    );
    // Missing the " pid " separator entirely.
    assert_eq!(parse_pid_from_lsof_detail("rapportd 594"), None);
}

/// Round-trip: the bail string produced by `format_all_foreign_bail` must
/// be matched by `port_conflict::is_port_conflict` (so the persistent-
/// conflict marker keeps tracking it) AND the occupant must be parseable
/// by `port_conflict::parse_occupant` (so analytics/Sentry get the
/// process name and pid).
#[test]
fn all_foreign_bail_round_trips_through_port_conflict_helpers() {
    let bail = format_all_foreign_bail(6768, "rapportd pid 594", (6769, 6790));
    assert!(
        port_conflict::is_port_conflict(&bail),
        "bail must match is_port_conflict so the marker keeps tracking; got: {bail}"
    );
    let (cmd, pid) = port_conflict::parse_occupant(&bail);
    assert_eq!(cmd.as_deref(), Some("rapportd"), "bail: {bail}");
    assert_eq!(pid, Some(594), "bail: {bail}");
}

/// Mirror round-trip for the unknown-occupant path (lsof returned nothing
/// useful). `parse_occupant` should return None/None instead of inventing
/// a fake cmd from "unknown process".
#[test]
fn all_foreign_bail_with_unknown_occupant_round_trips() {
    let bail = format_all_foreign_bail(6768, "unknown process", (6769, 6790));
    assert!(port_conflict::is_port_conflict(&bail));
    let (cmd, pid) = port_conflict::parse_occupant(&bail);
    assert!(cmd.is_none(), "got cmd: {cmd:?} from bail: {bail}");
    assert!(pid.is_none(), "got pid: {pid:?} from bail: {bail}");
}

/// The "stale headroom proxy holding the port" bail must NOT trigger
/// the foreign-process port-conflict path — those are separate
/// fingerprints in Sentry. Verifies the boundary stays intact.
#[test]
fn already_running_bail_is_not_classified_as_foreign_conflict() {
    let bail = format_already_running_bail(6768);
    assert!(
        !port_conflict::is_port_conflict(&bail),
        "stale-proxy bail must not match foreign-port classifier; got: {bail}"
    );
    // But the lib.rs port-conflict-failure classifier (which fingerprints
    // both shapes the same way) still catches it via its second condition.
    assert!(crate::is_port_conflict_failure(&bail));
}

#[test]
fn wait_for_port_free_detects_release() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    assert!(
        !wait_for_port_free(port, Duration::from_millis(200)),
        "port held by a live listener must not report free"
    );
    drop(listener);
    assert!(
        wait_for_port_free(port, Duration::from_secs(2)),
        "port must report free shortly after the listener is dropped"
    );
}

/// Reproduces the upgrade-rollback scenario from the Sentry report: a
/// *healthy* orphaned proxy (answers /readyz) squatting on the backend
/// port. Normal launch (`force_unhealthy_too=false`) must leave it alone
/// and bail; an upgrade boot validation (`true`) must reclaim it anyway so
/// the new venv can bind. Ignored by default — spawns a child process,
/// binds a port, and kills the process. Run locally:
/// `cargo test --manifest-path src-tauri/Cargo.toml --lib -- --ignored reclaim_orphan`
#[test]
#[ignore]
fn reclaim_orphan_proxy_respects_upgrade_override() {
    let port = {
        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        l.local_addr().unwrap().port()
    };

    // Stand-in for a live old-version proxy: answers 200 on every path so
    // `/readyz` reads healthy. argv is `python3 -c ...`, which deliberately
    // does NOT match `stop_headroom`'s pattern-kill — exactly the orphan
    // that survives into the spawn pre-flight.
    let script = r#"
import http.server, socketserver, sys
class S(socketserver.TCPServer):
allow_reuse_address = True
class H(http.server.BaseHTTPRequestHandler):
def do_GET(self):
    self.send_response(200); self.end_headers(); self.wfile.write(b'ok')
def log_message(self, *a):
    pass
S(('127.0.0.1', int(sys.argv[1])), H).serve_forever()
"#;

    let mut child = std::process::Command::new("/usr/bin/python3")
        .arg("-c")
        .arg(script)
        .arg(port.to_string())
        .spawn()
        .expect("spawn stand-in proxy");

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !probe_backend_readyz_ok(port) {
        assert!(
            std::time::Instant::now() < deadline,
            "stand-in proxy never became healthy on port {port}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    // Normal launch: a healthy occupant is left alone, reclaim bails.
    assert!(
        reclaim_orphan_proxy(port, false).is_err(),
        "force=false must bail on a healthy occupant"
    );
    assert!(
        probe_backend_readyz_ok(port),
        "force=false must NOT kill the healthy occupant"
    );

    // Upgrade validation: the healthy old proxy is reclaimed regardless.
    assert!(
        reclaim_orphan_proxy(port, true).is_ok(),
        "force=true must reclaim even a healthy occupant"
    );
    assert!(
        wait_for_port_free(port, Duration::from_secs(3)),
        "force=true must free the port"
    );

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn probe_backend_readyz_ok_false_when_nothing_listening() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    assert!(
        !probe_backend_readyz_ok(port),
        "no server listening means /readyz is not healthy"
    );
}

#[test]
fn extract_required_pydantic_core_version_pulls_pin_from_systemerror() {
    let log = "Traceback (most recent call last):\n  File \"<frozen runpy>\", line 189, in _run_module_as_main\n  ...\nSystemError: The installed pydantic-core version (2.46.3) is incompatible with the current pydantic version, which requires 2.41.5. If you encounter this error, make sure that you haven't upgraded pydantic-core manually.\n";
    assert_eq!(
        extract_required_pydantic_core_version(log),
        Some("2.41.5".into())
    );
}

#[test]
fn extract_required_pydantic_core_version_returns_none_on_unrelated_traceback() {
    let log = "Traceback (most recent call last):\n  File \"x.py\", line 1, in <module>\nImportError: No module named 'foo'\n";
    assert!(extract_required_pydantic_core_version(log).is_none());
}

#[test]
fn extract_required_pydantic_core_version_returns_none_when_marker_missing_version() {
    // Future-proof: if pydantic ever changes the message format and there's
    // no version after "which requires ", we must not return an empty pin.
    let log = "pydantic-core mismatch: which requires nothing useful here";
    assert!(extract_required_pydantic_core_version(log).is_none());
}

#[test]
fn managed_headroom_startup_uses_supported_proxy_args() {
    if crate::test_support::skip_if_app_storage_unavailable() {
        return;
    }
    std::env::set_var("HEADROOM_FULL_MESSAGE_LOGGING", "0");
    let _app_storage = AppStorageEnvGuard::new();
    crate::message_logging::save_settings(&crate::models::MessageLoggingSettings::default())
        .expect("disable message logging for startup test");
    backend_port::reset_for_tests();
    let default_port = backend_port::DEFAULT_BACKEND_PORT.to_string();
    let entrypoint_args = headroom_entrypoint_startup_args(&SavingsMode::Balanced);
    assert!(entrypoint_args.starts_with(&[
        "proxy".to_string(),
        "--port".to_string(),
        default_port.clone(),
    ]));
    assert!(!entrypoint_args.contains(&"--log-messages".to_string()));
    assert!(entrypoint_args.contains(&"--learn".to_string()));
    assert!(entrypoint_args.contains(&"--no-memory-tools".to_string()));
    assert!(entrypoint_args.contains(&"--no-memory-context".to_string()));
    assert!(entrypoint_args.contains(&"--memory-db-path".to_string()));

    let python_args = headroom_python_startup_args();
    assert_eq!(
        python_args,
        vec![
            "-m".to_string(),
            "headroom.proxy.server".to_string(),
            "--port".to_string(),
            default_port,
            "--no-http2".to_string(),
        ]
    );
    // The python -m fallback must not pass learn flags; argparse on
    // headroom.proxy.server doesn't define them and would exit 2.
    assert!(!python_args.contains(&"--learn".to_string()));
    assert!(!python_args.contains(&"--no-memory-tools".to_string()));
    assert!(!python_args.contains(&"--no-memory-context".to_string()));
    assert!(!python_args.contains(&"--memory-db-path".to_string()));

    backend_port::reset_for_tests();
}

#[test]
fn full_message_logging_startup_args_require_explicit_opt_in() {
    std::env::set_var("HEADROOM_FULL_MESSAGE_LOGGING", "1");
    let entrypoint_args = headroom_entrypoint_startup_args(&SavingsMode::Balanced);
    let python_args = headroom_python_startup_args();
    std::env::remove_var("HEADROOM_FULL_MESSAGE_LOGGING");

    assert!(entrypoint_args.contains(&"--log-messages".to_string()));
    assert!(python_args.contains(&"--log-messages".to_string()));
}

#[test]
fn aggressive_startup_args_enable_tool_result_interception() {
    let balanced_args = headroom_entrypoint_startup_args(&SavingsMode::Balanced);
    let aggressive_args = headroom_entrypoint_startup_args(&SavingsMode::Aggressive);

    assert!(!balanced_args.contains(&"--intercept-tool-results".to_string()));
    assert!(aggressive_args.contains(&"--intercept-tool-results".to_string()));
}

/// Regression: `start_headroom_background` previously built `startup_variants`
/// before pre-flight ran, so when fallback called `backend_port::set(6769)`
/// the variants still spawned with `--port 6768` and both failed with
/// EADDRINUSE. The arg helpers read the atomic at call time, so as long as
/// the helpers are invoked AFTER fallback has updated the atomic, the
/// chosen fallback port flows through.
#[test]
fn startup_args_reflect_fallback_port_set_after_default() {
    backend_port::reset_for_tests();
    backend_port::set(6770);

    let entrypoint_args = headroom_entrypoint_startup_args(&SavingsMode::Balanced);
    let port_idx = entrypoint_args
        .iter()
        .position(|a| a == "--port")
        .expect("entrypoint args contain --port");
    assert_eq!(entrypoint_args[port_idx + 1], "6770");

    let python_args = headroom_python_startup_args();
    let port_idx = python_args
        .iter()
        .position(|a| a == "--port")
        .expect("python args contain --port");
    assert_eq!(python_args[port_idx + 1], "6770");

    backend_port::reset_for_tests();
}

#[test]
fn linux_bootstrap_requirements_skip_optional_memory_and_ml_packages() {
    let linux_requirements = bootstrap_requirements_lock_for_target("linux");

    assert!(linux_requirements.contains("ast-grep-cli=="));
    assert!(!linux_requirements.contains("hnswlib=="));
    assert!(linux_requirements.contains("opentelemetry-api=="));
    assert!(!linux_requirements.contains("torch=="));
    assert!(!linux_requirements.contains("sentence-transformers=="));
    assert!(linux_requirements.contains("mcp=="));
    assert!(linux_requirements.contains("onnxruntime=="));
    assert!(linux_requirements.contains("transformers=="));
}

#[test]
fn verify_sha256_file_accepts_matching_content_and_rejects_mismatches() {
    let root = unique_temp_dir("headroom-sha256");
    fs::create_dir_all(&root).expect("create root");
    let artifact = root.join("artifact.bin");
    fs::write(&artifact, b"headroom").expect("write artifact");

    let checksum = sha256_bytes(b"headroom");
    verify_sha256_file(&artifact, &checksum).expect("matching checksum");

    let err = verify_sha256_file(&artifact, "not-the-right-checksum")
        .expect_err("mismatched checksum should fail");
    assert!(err.to_string().contains("checksum mismatch"));

    let _ = fs::remove_dir_all(root);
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

#[test]
#[serial_test::serial]
fn install_repo_memory_mcp_writes_receipt_and_server() {
    let home = TestHome::new("repo-memory-install-home");
    let (root, runtime, manager) = seed_test_runtime("repo-memory-install");

    manager
        .install_repo_memory_mcp()
        .expect("install repo memory mcp");

    let receipt: Value = serde_json::from_slice(
        &fs::read(runtime.tools_dir.join("repo-memory.json")).expect("read receipt"),
    )
    .expect("parse receipt");
    assert_eq!(receipt["mcp"]["configured"], true);
    assert_eq!(receipt["mcp"]["readOnly"], true);
    assert_eq!(receipt["mcp"]["transport"], "stdio");
    assert!(receipt["mcp"]["command"]
        .as_str()
        .expect("receipt command")
        .contains("repo-intelligence.mjs"));
    assert!(receipt["mcp"]["descriptorPath"]
        .as_str()
        .expect("descriptor path")
        .ends_with("repo-memory.json"));
    let claude: Value =
        serde_json::from_slice(&fs::read(home.root.join(".claude.json")).expect("read claude"))
            .expect("parse claude");
    assert_eq!(
        claude["mcpServers"]["repo-memory"]["env"]["MAC_AI_SWITCHBOARD_REPO_MEMORY_READ_ONLY"],
        "1"
    );
    assert_eq!(manager.repo_memory_mcp_configured(), Some(true));
    assert!(manager.repo_memory_mcp_error().is_none());
    let service = manager
        .repo_memory_mcp_service_status()
        .expect("repo memory service status");
    assert!(service.managed_by_app);
    assert!(service.read_only);
    assert_eq!(service.transport, "stdio");
    assert!(service.command.contains("repo-intelligence.mjs"));
    assert!(service.descriptor_path.ends_with("repo-memory.json"));
    assert!(service.descriptor_present);
    assert!(service.script_path.ends_with("repo-intelligence.mjs"));
    assert!(service.script_present);
    assert!(service.node_available);

    let _ = fs::remove_dir_all(root);
}

#[test]
#[serial_test::serial]
fn repo_memory_mcp_config_detects_missing_server_separately_from_headroom() {
    let home = TestHome::new("repo-memory-missing-home");
    let (_root, runtime, manager) = seed_test_runtime("repo-memory-missing");
    fs::write(
        runtime.tools_dir.join("repo-memory.json"),
        br#"{"version":"1","mcp":{"configured":true,"serverName":"repo-memory"}}"#,
    )
    .expect("write receipt");
    fs::write(
        home.root.join(".claude.json"),
        br#"{"mcpServers":{"headroom":{"command":"headroom"}}}"#,
    )
    .expect("write claude json");

    assert_eq!(manager.repo_memory_mcp_configured(), Some(false));
    assert!(manager
        .repo_memory_mcp_error()
        .expect("repo memory error")
        .contains("repo-memory missing"));
}

#[test]
fn tool_enabled_reads_receipt_flag_and_defaults_true() {
    let (_root, runtime, manager) = seed_test_runtime("tool-enabled");
    // No receipt -> default enabled.
    assert!(manager.tool_enabled("markitdown"));

    fs::write(
        runtime.tools_dir.join("markitdown.json"),
        br#"{"version":"0.1.6","enabled":false}"#,
    )
    .expect("receipt");
    assert!(!manager.tool_enabled("markitdown"));

    fs::write(
        runtime.tools_dir.join("markitdown.json"),
        br#"{"version":"0.1.6","enabled":true}"#,
    )
    .expect("receipt");
    assert!(manager.tool_enabled("markitdown"));
}

#[test]
fn commit_headroom_upgrade_removes_backup() {
    let (root, runtime, manager) = seed_test_runtime("commit-backup");
    let backup = manager.venv_backup_dir();
    fs::create_dir_all(&backup).expect("backup dir");
    fs::write(backup.join("old-marker"), b"old").expect("old marker");
    fs::write(
        manager.headroom_receipt_backup_path(),
        br#"{"version":"0.0.0"}"#,
    )
    .expect("receipt backup");

    manager.commit_headroom_upgrade().expect("commit ok");

    assert!(!backup.exists(), "backup should be removed");
    assert!(!manager.headroom_receipt_backup_path().exists());
    assert!(
        runtime.venv_dir.join("marker").exists(),
        "live venv untouched"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn commit_headroom_upgrade_is_noop_without_backup() {
    let (root, _runtime, manager) = seed_test_runtime("commit-noop");
    manager.commit_headroom_upgrade().expect("noop ok");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn collect_native_extensions_walks_recursively_and_filters_by_extension() {
    let root = unique_temp_dir("collect-natives");
    let sp = root.join("site-packages");
    let pkg = sp.join("torch").join("_C");
    fs::create_dir_all(&pkg).expect("nested dirs");
    // Should be collected:
    fs::write(sp.join("mmh3.cpython-312-darwin.so"), b"").expect("so file");
    fs::write(pkg.join("libtorch_python.dylib"), b"").expect("dylib file");
    fs::write(
        sp.join("hnswlib").join("hnswlib.cpython-312-darwin.so"),
        b"",
    )
    .or_else(|_| {
        fs::create_dir_all(sp.join("hnswlib")).and_then(|_| {
            fs::write(
                sp.join("hnswlib").join("hnswlib.cpython-312-darwin.so"),
                b"",
            )
        })
    })
    .expect("nested so");
    // Should NOT be collected:
    fs::write(sp.join("README.md"), b"docs").expect("md file");
    fs::write(sp.join("module.py"), b"code").expect("py file");
    fs::write(pkg.join("_C.pyi"), b"stubs").expect("pyi file");

    let mut paths = Vec::new();
    super::collect_native_extensions(&sp, &mut paths).expect("walk ok");
    paths.sort();

    assert_eq!(paths.len(), 3, "expected 3 native files, got {paths:?}");
    assert!(paths
        .iter()
        .any(|p| p.ends_with("mmh3.cpython-312-darwin.so")));
    assert!(paths.iter().any(|p| p.ends_with("libtorch_python.dylib")));
    assert!(paths
        .iter()
        .any(|p| p.ends_with("hnswlib.cpython-312-darwin.so")));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn ad_hoc_sign_venv_natives_returns_zero_when_site_packages_missing() {
    // Fresh venv dir with no lib/python3.12/site-packages subtree — the
    // helper must silently return 0 rather than error. This is the path
    // exercised on every install before pip has populated the venv.
    let (root, _runtime, manager) = seed_test_runtime("codesign-no-sitepackages");
    assert_eq!(manager.ad_hoc_sign_venv_natives(), 0);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn commit_headroom_upgrade_removes_lock_backup() {
    let (root, _runtime, manager) = seed_test_runtime("commit-lock-backup");
    let lock_backup = manager.lock_backup_path();
    fs::write(&lock_backup, b"old-lock==1.0\n").expect("seed lock backup");

    manager.commit_headroom_upgrade().expect("commit ok");

    assert!(
        !lock_backup.exists(),
        "in-place lock backup should be removed on commit"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn write_and_read_in_place_marker_roundtrip() {
    let (root, _runtime, manager) = seed_test_runtime("marker-roundtrip");
    let lock_backup = manager.lock_backup_path();
    fs::write(&lock_backup, b"old-lock\n").expect("seed lock backup");

    manager
        .write_upgrade_marker("0.11.0", Some("0.10.8"), Some(&lock_backup))
        .expect("marker");

    let (prev, target, backup) = manager
        .read_in_place_marker()
        .expect("marker should parse as in-place");
    assert_eq!(prev, "0.10.8");
    assert_eq!(target, "0.11.0");
    assert_eq!(backup.as_deref(), Some(lock_backup.as_path()));

    // Atomic-rebuild markers (no previous_version) must not parse as in-place.
    manager
        .write_upgrade_marker("0.11.0", None, None)
        .expect("atomic marker");
    assert!(manager.read_in_place_marker().is_none());

    // Wheel-only shape (previous_version but no lock backup).
    manager
        .write_upgrade_marker("0.10.8", Some("0.10.7"), None)
        .expect("wheel-only marker");
    let (prev, target, backup) = manager.read_in_place_marker().expect("parse");
    assert_eq!(prev, "0.10.7");
    assert_eq!(target, "0.10.8");
    assert!(backup.is_none());

    let _ = fs::remove_dir_all(root);
}

#[test]
fn update_headroom_receipt_after_in_place_upgrade_rewrites_artifact() {
    // Guards the legacy-sha migration path. When LEGACY_REQUIREMENTS_LOCK_SHAS
    // is empty (current state after the 0.19.0 lock regen), there is no
    // legacy fixture to inject — re-enable when a future cosmetic-only lock
    // change re-populates the list.
    if super::LEGACY_REQUIREMENTS_LOCK_SHAS.is_empty() {
        return;
    }
    let (root, runtime, manager) = seed_test_runtime("receipt-rewrite");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.10.4",
            "artifact": {
                "url": "https://old.example/headroom_ai-0.10.4.whl",
                "sha256": "oldoldold",
                "requirementsLockSha256": super::LEGACY_REQUIREMENTS_LOCK_SHAS[0],
            },
            "mcp": { "configured": false },
        }))
        .unwrap(),
    )
    .expect("seed receipt");

    let release = HeadroomRelease {
        version: "0.10.8".into(),
        wheel_url: "https://new.example/headroom_ai-0.10.8.whl".into(),
        sha256: "newnewnew".into(),
    };
    let mcp = serde_json::json!({ "configured": true, "proxyUrl": "http://127.0.0.1:6767" });
    manager
        .update_headroom_receipt_after_in_place_upgrade(&release, mcp.clone())
        .expect("receipt update ok");

    let receipt: serde_json::Value = serde_json::from_slice(
        &fs::read(runtime.tools_dir.join("headroom.json")).expect("read receipt"),
    )
    .expect("parse receipt");
    assert_eq!(receipt["version"], "0.10.8");
    assert_eq!(receipt["artifact"]["url"], release.wheel_url);
    assert_eq!(receipt["artifact"]["sha256"], release.sha256);
    assert_eq!(
        receipt["artifact"]["requirementsLockSha256"],
        requirements_lock_sha(super::bootstrap_requirements_lock()),
        "legacy sha must be migrated to the comment-insensitive form"
    );
    assert_eq!(receipt["mcp"], mcp);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rollback_headroom_upgrade_restores_from_backup() {
    // Simulate state after a boot-validation failure: a NEW venv is live
    // at venv_dir, the previous one is at venv_dir.backup, and the old
    // receipt is snapshotted.
    let (root, runtime, manager) = seed_test_runtime("rollback");
    let backup = manager.venv_backup_dir();

    // "Move" the current live venv to backup and create a fake "new" venv.
    fs::rename(&runtime.venv_dir, &backup).expect("move aside");
    fs::create_dir_all(&runtime.venv_dir).expect("new venv dir");
    fs::write(runtime.venv_dir.join("new-marker"), b"new").expect("new marker");
    fs::copy(
        runtime.tools_dir.join("headroom.json"),
        manager.headroom_receipt_backup_path(),
    )
    .expect("snapshot receipt");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        br#"{"version":"9.9.9"}"#,
    )
    .expect("new receipt");

    manager
        .rollback_headroom_upgrade()
        .expect("rollback succeeds");

    // The live venv should now be the original (contains "marker", not "new-marker").
    assert!(
        runtime.venv_dir.join("marker").exists(),
        "restored marker present"
    );
    assert!(
        !runtime.venv_dir.join("new-marker").exists(),
        "new venv wiped"
    );
    assert!(!backup.exists(), "backup consumed");
    let receipt = fs::read(runtime.tools_dir.join("headroom.json")).expect("receipt");
    assert!(
        String::from_utf8_lossy(&receipt).contains("0.0.1"),
        "receipt restored to previous: {}",
        String::from_utf8_lossy(&receipt)
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rollback_headroom_upgrade_is_noop_without_backup() {
    let (root, _runtime, manager) = seed_test_runtime("rollback-noop");
    manager.rollback_headroom_upgrade().expect("noop ok");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn recover_from_interrupted_upgrade_restores_backup_as_live() {
    // Simulate an interrupted upgrade: marker present, venv.backup has
    // the real old venv, venv has some partial new content.
    let (root, runtime, manager) = seed_test_runtime("interrupted");
    let backup = manager.venv_backup_dir();

    // Move original venv aside (as atomic_upgrade would).
    fs::rename(&runtime.venv_dir, &backup).expect("move aside");
    // Simulate a partial new venv left by an interrupted pip install.
    fs::create_dir_all(&runtime.venv_dir).expect("partial venv");
    fs::write(runtime.venv_dir.join("partial-marker"), b"interrupted").expect("partial");
    // Marker file and receipt backup (written by atomic_upgrade).
    manager
        .write_upgrade_marker("0.8.2", None, None)
        .expect("marker");
    fs::copy(
        runtime.tools_dir.join("headroom.json"),
        manager.headroom_receipt_backup_path(),
    )
    .expect("receipt snapshot");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        br#"{"version":"9.9.9-partial"}"#,
    )
    .expect("new receipt");

    let recovered = manager.recover_from_interrupted_upgrade();
    assert!(recovered, "recovery should fire");

    // The live venv should be the restored original.
    assert!(
        runtime.venv_dir.join("marker").exists(),
        "original restored"
    );
    assert!(
        !runtime.venv_dir.join("partial-marker").exists(),
        "partial new venv discarded"
    );
    assert!(!backup.exists(), "backup consumed");
    assert!(
        !manager.upgrade_marker_path().exists(),
        "marker cleared after recovery"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn recover_from_interrupted_upgrade_is_noop_without_marker() {
    let (root, _runtime, manager) = seed_test_runtime("interrupted-noop");
    assert!(!manager.recover_from_interrupted_upgrade());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn recover_from_interrupted_upgrade_handles_wheel_only_marker() {
    // In-place marker without a lock backup (wheel-only interrupted
    // upgrade). The pip reinstall inside recovery fails harmlessly without
    // a real python; we only assert the file-manipulation side: receipt
    // restored, marker cleared.
    let (root, runtime, manager) = seed_test_runtime("recover-wheel-only");
    manager
        .write_upgrade_marker("0.10.8", Some("0.10.7"), None)
        .expect("marker");
    fs::write(
        manager.headroom_receipt_backup_path(),
        br#"{"version":"0.10.7"}"#,
    )
    .expect("receipt snapshot");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        br#"{"version":"0.10.8-partial"}"#,
    )
    .expect("partial receipt");

    assert!(manager.recover_from_interrupted_upgrade());

    assert!(
        !manager.upgrade_marker_path().exists(),
        "marker cleared after recovery"
    );
    assert!(
        !manager.headroom_receipt_backup_path().exists(),
        "receipt backup consumed"
    );
    let receipt: serde_json::Value = serde_json::from_slice(
        &fs::read(runtime.tools_dir.join("headroom.json")).expect("read receipt"),
    )
    .expect("parse receipt");
    assert_eq!(receipt["version"], "0.10.7", "receipt restored to previous");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn recover_from_interrupted_upgrade_handles_in_place_marker_with_lock_backup() {
    // In-place marker with a lock backup. Recovery should: copy the lock
    // backup back to the active lock path, remove the backup, restore the
    // receipt, and clear the marker. Pip calls fail harmlessly without a
    // real python.
    let (root, runtime, manager) = seed_test_runtime("recover-lock-backup");
    let active_lock = manager.active_lock_path();
    let lock_backup = manager.lock_backup_path();
    fs::write(&active_lock, b"new-lock==2.0\n").expect("seed active lock");
    fs::write(&lock_backup, b"old-lock==1.0\n").expect("seed lock backup");

    manager
        .write_upgrade_marker("0.11.0", Some("0.10.8"), Some(&lock_backup))
        .expect("marker");
    fs::write(
        manager.headroom_receipt_backup_path(),
        br#"{"version":"0.10.8"}"#,
    )
    .expect("receipt snapshot");

    assert!(manager.recover_from_interrupted_upgrade());

    assert!(!manager.upgrade_marker_path().exists(), "marker cleared");
    assert!(!lock_backup.exists(), "lock backup consumed");
    assert_eq!(
        fs::read(&active_lock).expect("read active lock"),
        b"old-lock==1.0\n",
        "active lock rolled back to snapshot content"
    );
    assert!(!manager.headroom_receipt_backup_path().exists());
    let receipt: serde_json::Value = serde_json::from_slice(
        &fs::read(runtime.tools_dir.join("headroom.json")).expect("read receipt"),
    )
    .expect("parse receipt");
    assert_eq!(receipt["version"], "0.10.8");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn atomic_upgrade_purges_stale_backup_and_reports_failure_without_python() {
    // Without a real standalone python available, the upgrade will fail.
    // We still want to verify that a stale backup from a previous aborted
    // upgrade is removed before the attempt, and that the live venv is
    // preserved or restored byte-for-byte after the failure.
    let (root, runtime, manager) = seed_test_runtime("atomic-stale");

    // Pre-seed a stale backup (simulating a previous aborted upgrade).
    let stale_backup = manager.venv_backup_dir();
    fs::create_dir_all(&stale_backup).expect("stale backup");
    fs::write(stale_backup.join("stale-marker"), b"stale").expect("stale marker");

    // Fake release — bogus URL ensures download/install would fail even
    // if we somehow reached that step.
    let release = HeadroomRelease {
        version: "0.0.0-test".into(),
        wheel_url: "https://example.invalid/headroom.whl".into(),
        sha256: "deadbeef".into(),
    };

    let outcome = manager.atomic_upgrade_headroom(&release, |_| {}, true);

    match outcome {
        UpgradeOutcome::InstallFailed { .. } => {}
        UpgradeOutcome::InstalledPendingValidation { .. } => {
            panic!("unexpected success without python");
        }
    }

    // Live venv is still present with its original content. Depending on
    // which preflight failed, the old venv may never have been moved.
    assert!(
        runtime.venv_dir.join("marker").exists(),
        "original marker preserved or restored"
    );
    // Stale backup purged (either consumed during restore or cleaned at start).
    assert!(!stale_backup.exists(), "stale backup removed");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn requirements_are_stale_recognizes_legacy_sha_and_migrates_receipt() {
    if super::LEGACY_REQUIREMENTS_LOCK_SHAS.is_empty() {
        return;
    }
    let (root, runtime, manager) = seed_test_runtime("legacy-sha-migrate");
    let legacy_sha = super::LEGACY_REQUIREMENTS_LOCK_SHAS[0];
    let receipt_path = runtime.tools_dir.join("headroom.json");
    fs::write(
        &receipt_path,
        serde_json::to_vec(&serde_json::json!({
            "version": "0.2.50",
            "artifact": { "requirementsLockSha256": legacy_sha },
        }))
        .unwrap(),
    )
    .expect("receipt");

    assert!(
        !manager.requirements_are_stale(),
        "legacy sha should be treated as current"
    );

    let receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(&receipt_path).expect("receipt read")).expect("json");
    assert_eq!(
        receipt["artifact"]["requirementsLockSha256"],
        requirements_lock_sha(super::bootstrap_requirements_lock()),
        "receipt should be migrated to the new-format sha"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn requirements_are_stale_flags_unknown_sha() {
    let (root, runtime, manager) = seed_test_runtime("unknown-sha");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.2.45",
            "artifact": { "requirementsLockSha256": "deadbeef".repeat(8) },
        }))
        .unwrap(),
    )
    .expect("receipt");

    assert!(
        manager.requirements_are_stale(),
        "unknown sha must force a reinstall"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_skips_lock_snapshot_when_sha_matches() {
    let (root, runtime, manager) = seed_test_runtime("in-place-current");
    let current_sha = requirements_lock_sha(super::bootstrap_requirements_lock());
    // Receipt must be ≥ ATOMIC_REBUILD_FLOOR_VERSION or `prepare_in_place_upgrade`
    // forces an atomic rebuild before reaching the lock-snapshot logic.
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.20.0",
            "artifact": { "requirementsLockSha256": current_sha },
        }))
        .unwrap(),
    )
    .expect("receipt");

    let ctx = manager
        .prepare_in_place_upgrade()
        .expect("eligible for in-place");
    assert_eq!(ctx.previous_version, "0.20.0");
    assert!(
        ctx.previous_lock_backup.is_none(),
        "lock unchanged => no snapshot"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_skips_lock_snapshot_when_stored_sha_is_legacy() {
    if super::LEGACY_REQUIREMENTS_LOCK_SHAS.is_empty() {
        return;
    }
    let (root, runtime, manager) = seed_test_runtime("in-place-legacy");
    let legacy_sha = super::LEGACY_REQUIREMENTS_LOCK_SHAS[0];
    // Receipt must be ≥ ATOMIC_REBUILD_FLOOR_VERSION; this test exercises
    // the legacy-sha path, not the version-floor path.
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.20.0",
            "artifact": { "requirementsLockSha256": legacy_sha },
        }))
        .unwrap(),
    )
    .expect("receipt");

    let ctx = manager
        .prepare_in_place_upgrade()
        .expect("eligible for in-place");
    assert_eq!(ctx.previous_version, "0.20.0");
    assert!(ctx.previous_lock_backup.is_none());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_snapshots_lock_when_pins_differ() {
    let (root, runtime, manager) = seed_test_runtime("in-place-lock-churn");
    // Receipt must be ≥ ATOMIC_REBUILD_FLOOR_VERSION; this test is about
    // the lock-snapshot path, not the version-floor path (covered by
    // `receipt_requires_atomic_rebuild_below_floor`).
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.20.0",
            "artifact": { "requirementsLockSha256": "deadbeef".repeat(8) },
        }))
        .unwrap(),
    )
    .expect("receipt");
    fs::write(manager.active_lock_path(), b"old-lock-content==1.0\n").expect("seed active lock");

    let ctx = manager
        .prepare_in_place_upgrade()
        .expect("eligible for in-place");
    assert_eq!(ctx.previous_version, "0.20.0");
    let backup = ctx
        .previous_lock_backup
        .as_ref()
        .expect("lock changed => snapshot taken");
    assert_eq!(
        fs::read(backup).expect("backup readable"),
        b"old-lock-content==1.0\n"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_falls_back_to_atomic_when_lock_missing() {
    // Lock pins differ AND the active lock is missing on disk => caller
    // should fall through to the full atomic rebuild so rollback stays
    // safe. Receipt must be ≥ ATOMIC_REBUILD_FLOOR_VERSION so the
    // version-floor early-return doesn't pre-empt the assertion target.
    let (root, runtime, manager) = seed_test_runtime("in-place-no-lock-on-disk");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.20.0",
            "artifact": { "requirementsLockSha256": "deadbeef".repeat(8) },
        }))
        .unwrap(),
    )
    .expect("receipt");
    // no active lock written
    assert!(manager.prepare_in_place_upgrade().is_none());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_skipped_without_installed_version() {
    let (root, runtime, manager) = seed_test_runtime("in-place-no-receipt");
    fs::remove_file(runtime.tools_dir.join("headroom.json")).expect("drop receipt");
    assert!(manager.prepare_in_place_upgrade().is_none());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_falls_back_to_atomic_when_receipt_predates_floor() {
    // 0.8.2 (shipped in headroom-desktop 0.2.50-rc.1 and the fallback
    // version on every Sentry boot-validation stall observed for 0.3.6)
    // is below the 0.10.0 floor. Force the rebuild even when the lock
    // snapshot is takeable.
    let (root, runtime, manager) = seed_test_runtime("in-place-pre-floor");
    let current_sha = requirements_lock_sha(super::bootstrap_requirements_lock());
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.8.2",
            "artifact": { "requirementsLockSha256": current_sha },
        }))
        .unwrap(),
    )
    .expect("receipt");
    fs::write(manager.active_lock_path(), b"old-lock-content==1.0\n").expect("seed active lock");
    assert!(
        manager.prepare_in_place_upgrade().is_none(),
        "0.8.2 receipt must force atomic rebuild even when lock snapshot is takeable"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn repair_stale_requirements_updates_receipt_and_emits_progress() {
    let (root, runtime, manager) = seed_test_runtime("repair-requirements");
    write_executable(&runtime.managed_python(), "#!/bin/sh\nexit 0\n");
    write_executable(&manager.headroom_entrypoint(), "#!/bin/sh\nexit 0\n");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        br#"{
            "version":"0.8.2",
            "artifact":{"requirementsLockSha256":"stale"},
            "mcp":{"configured":false}
        }"#,
    )
    .expect("seed receipt");

    let mut steps = Vec::new();
    manager
        .repair_stale_requirements_with_progress(|step| steps.push(step.step.to_string()))
        .expect("repair succeeds");

    assert!(steps.iter().any(|step| step == "Repairing dependencies"));
    assert!(steps.iter().any(|step| step == "Configuring integrations"));
    assert!(steps.iter().any(|step| step == "Repair complete"));

    let receipt = fs::read(runtime.tools_dir.join("headroom.json")).expect("receipt");
    let receipt: serde_json::Value = serde_json::from_slice(&receipt).expect("receipt json");
    assert_eq!(
        receipt["artifact"]["requirementsLockSha256"],
        requirements_lock_sha(super::bootstrap_requirements_lock())
    );
    assert_eq!(receipt["mcp"]["configured"], true);

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_headroom_succeeds_with_executable_python() {
    let (root, runtime, manager) = seed_test_runtime("smoke-ok");
    write_executable(&runtime.managed_python(), "#!/bin/sh\nexit 0\n");

    manager
        .smoke_test_headroom_with_timeout(super::HEADROOM_SMOKE_TEST_TIMEOUT)
        .expect("smoke test succeeds");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_headroom_returns_command_failure_output_on_nonzero_exit() {
    let (root, runtime, manager) = seed_test_runtime("smoke-fail");
    write_executable(
        &runtime.managed_python(),
        "#!/bin/sh\necho failure-stdout\necho failure-stderr >&2\nexit 7\n",
    );

    let err = manager
        .smoke_test_headroom_with_timeout(super::HEADROOM_SMOKE_TEST_TIMEOUT)
        .expect_err("smoke test should fail");
    let failure = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<CommandFailure>())
        .expect("command failure");
    assert_eq!(failure.exit_code, Some(7));
    assert!(failure.stdout.contains("failure-stdout"));
    assert!(failure.stderr.contains("failure-stderr"));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_markitdown_is_noop_when_not_installed() {
    let (root, _runtime, manager) = seed_test_runtime("markitdown-smoke-absent");
    manager
        .smoke_test_markitdown_with_timeout(Duration::from_secs(2))
        .expect("no-op when markitdown is absent");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_ponytail_is_noop_when_not_installed() {
    let (root, _runtime, manager) = seed_test_runtime("ponytail-smoke-absent");
    manager
        .smoke_test_ponytail()
        .expect("no-op when ponytail receipt is absent");
    let _ = fs::remove_dir_all(root);
}

#[test]
#[serial_test::serial]
fn ponytail_disabled_receipt_reports_installed_not_missing() {
    // A bundled receipt with enabled:false means the app owns no active
    // guidance blocks, but the card remains installed and can be enabled.
    let _home = TestHome::new("ponytail-disabled-home");
    let (root, runtime, manager) = seed_test_runtime("ponytail-disabled");
    fs::write(
        runtime.tools_dir.join("ponytail.json"),
        br#"{"version":"4.9.0","enabled":false,"delivery":"bundled_guidance","sourceCommit":"2ed6c52c9d7e5e56942508591085fd45dea277d3","bundledResources":["ponytail","ponytail-review","ponytail-audit","ponytail-debt","ponytail-gain","ponytail-help"],"activeProfile":"ponytail","commandsExposed":false,"ownedClients":{},"legacyCleanupPending":[]}"#,
    )
    .expect("receipt");
    assert!(matches!(
        manager.detect_status("ponytail"),
        crate::models::ToolStatus::Healthy
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn uninstall_ponytail_is_noop_without_receipt() {
    // Cleanup must not touch client guidance or plugin config without an
    // app-owned receipt.
    let (root, _runtime, manager) = seed_test_runtime("ponytail-uninstall-noreceipt");
    manager
        .uninstall_ponytail()
        .expect("no-op when ponytail receipt is absent");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_markitdown_succeeds_when_entrypoint_runs() {
    let (root, runtime, manager) = seed_test_runtime("markitdown-smoke-ok");
    fs::write(
        runtime.tools_dir.join("markitdown.json"),
        br#"{"version":"0.1.6","enabled":true}"#,
    )
    .expect("receipt");
    write_executable(&manager.markitdown_entrypoint(), "#!/bin/sh\nexit 0\n");

    manager
        .smoke_test_markitdown_with_timeout(super::HEADROOM_SMOKE_TEST_TIMEOUT)
        .expect("smoke test succeeds");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_markitdown_fails_on_nonzero_exit() {
    let (root, runtime, manager) = seed_test_runtime("markitdown-smoke-fail");
    fs::write(
        runtime.tools_dir.join("markitdown.json"),
        br#"{"version":"0.1.6","enabled":true}"#,
    )
    .expect("receipt");
    write_executable(&manager.markitdown_entrypoint(), "#!/bin/sh\nexit 3\n");

    manager
        .smoke_test_markitdown_with_timeout(super::HEADROOM_SMOKE_TEST_TIMEOUT)
        .expect_err("smoke test should fail");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_headroom_repairs_pydantic_core_skew_and_retries() {
    let (root, runtime, manager) = seed_test_runtime("smoke-pydantic-skew");
    let state_file = root.join("smoke-attempts");
    let pip_log = root.join("pip-args");
    let script = format!(
        r#"#!/bin/sh
case "$1" in
  -c)
if [ -f '{state}' ]; then
  exit 0
fi
touch '{state}'
cat >&2 <<'EOF'
Traceback (most recent call last):
  File "<string>", line 1, in <module>
SystemError: The installed pydantic-core version (2.41.5) is incompatible with the current pydantic version, which requires 2.46.3. If you encounter this error, make sure that you haven't upgraded pydantic-core manually.
EOF
exit 1
;;
  -m)
echo "$@" >> '{pip_log}'
exit 0
;;
esac
exit 0
"#,
        state = state_file.display(),
        pip_log = pip_log.display(),
    );
    write_executable(&runtime.managed_python(), &script);

    manager
        .smoke_test_headroom()
        .expect("repair should let smoke retry succeed");

    let pip_args = fs::read_to_string(&pip_log).expect("pip log written");
    assert!(
        pip_args.contains("pydantic-core==2.46.3"),
        "expected repair to install pydantic-core==2.46.3, got: {pip_args}"
    );
    // pydantic itself must also be force-reinstalled to collapse any
    // duplicate dist-info dirs that cause the flip-flop skew.
    let pydantic_invocations = pip_args
        .lines()
        .filter(|line| {
            line.contains("--force-reinstall")
                && line.split_whitespace().any(|tok| tok == "pydantic")
        })
        .count();
    assert_eq!(
        pydantic_invocations, 1,
        "expected exactly one force-reinstall of pydantic, got: {pip_args}"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_headroom_does_not_repair_unrelated_failures() {
    let (root, runtime, manager) = seed_test_runtime("smoke-unrelated-fail");
    let state_file = root.join("attempts");
    let script = format!(
        "#!/bin/sh\necho >> '{state}'\necho boom >&2\nexit 1\n",
        state = state_file.display(),
    );
    write_executable(&runtime.managed_python(), &script);

    let err = manager
        .smoke_test_headroom()
        .expect_err("smoke should fail without retry");
    let failure = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<CommandFailure>())
        .expect("command failure");
    assert_eq!(failure.exit_code, Some(1));

    let attempts = fs::read_to_string(&state_file).expect("attempts log");
    assert_eq!(
        attempts.lines().count(),
        1,
        "non-skew failures should not retry"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_headroom_times_out() {
    let (root, runtime, manager) = seed_test_runtime("smoke-timeout");
    write_executable(&runtime.managed_python(), "#!/bin/sh\nsleep 1\n");

    let err = manager
        .smoke_test_headroom_with_timeout(Duration::from_millis(100))
        .expect_err("smoke test should time out");
    let failure = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<CommandFailure>())
        .expect("command failure");
    assert_eq!(failure.exit_code, None);
    assert!(failure.stderr.contains("command timed out after 100ms"));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn pip_output_capture_keeps_last_n_lines() {
    let mut cap = PipOutputCapture::new(3);
    cap.push("first");
    cap.push("second");
    cap.push("third");
    // Buffer is now full; the next push must evict "first".
    cap.push("fourth");
    cap.push("fifth");
    let out = cap.into_string();
    // We keep the LAST 3 lines because the tail (warnings, "Successfully
    // installed", "Skipping X") is the diagnostically interesting part.
    assert_eq!(out, "third\nfourth\nfifth");
}

#[test]
fn pip_output_capture_handles_empty_and_partial_fill() {
    let cap = PipOutputCapture::new(10);
    assert_eq!(cap.into_string(), "");

    let mut cap = PipOutputCapture::new(10);
    cap.push("only line");
    assert_eq!(cap.into_string(), "only line");

    let mut cap = PipOutputCapture::new(10);
    cap.push("a");
    cap.push("b");
    assert_eq!(cap.into_string(), "a\nb");
}
