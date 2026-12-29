use super::*;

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
