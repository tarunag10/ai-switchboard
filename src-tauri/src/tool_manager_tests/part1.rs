use super::*;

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
