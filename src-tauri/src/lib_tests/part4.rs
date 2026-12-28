use super::*;

#[test]
fn token_milestone_kind_labels_first_and_repeating_thresholds() {
    assert_eq!(lifetime_token_milestone_kind(1_000_000), "first_1m");
    assert_eq!(lifetime_token_milestone_kind(5_000_000), "first_5m");
    assert_eq!(lifetime_token_milestone_kind(10_000_000), "first_10m");
    assert_eq!(lifetime_token_milestone_kind(20_000_000), "repeating_10m");
}

#[test]
fn check_headroom_learn_prereqs_passes_when_cli_available() {
    let prereq = learn_prereq(true, false, false);
    assert!(check_headroom_learn_prereqs(LearnAgent::Claude, None, &prereq).is_ok());
}

#[test]
fn check_headroom_learn_prereqs_returns_install_message_when_cli_missing() {
    let prereq = learn_prereq(false, false, false);
    let err = check_headroom_learn_prereqs(LearnAgent::Claude, None, &prereq).unwrap_err();
    assert!(
        err.contains("Install the Claude Code CLI"),
        "expected install hint, got: {err}"
    );
}

#[test]
fn check_headroom_learn_prereqs_prefers_platform_message_over_cli_check() {
    let prereq = learn_prereq(false, false, false);
    let err =
        check_headroom_learn_prereqs(LearnAgent::Claude, Some("Linux not supported"), &prereq)
            .unwrap_err();
    assert_eq!(err, "Linux not supported");
}

#[test]
fn check_headroom_learn_prereqs_codex_passes_when_cli_present_and_logged_in() {
    let prereq = learn_prereq(false, true, true);
    assert!(check_headroom_learn_prereqs(LearnAgent::Codex, None, &prereq).is_ok());
}

#[test]
fn check_headroom_learn_prereqs_codex_requires_cli_install() {
    let prereq = learn_prereq(true, false, false);
    let err = check_headroom_learn_prereqs(LearnAgent::Codex, None, &prereq).unwrap_err();
    assert!(
        err.contains("Install the Codex CLI"),
        "expected codex install hint, got: {err}"
    );
}

#[test]
fn check_headroom_learn_prereqs_codex_requires_login_when_cli_present() {
    let prereq = learn_prereq(false, true, false);
    let err = check_headroom_learn_prereqs(LearnAgent::Codex, None, &prereq).unwrap_err();
    assert!(
        err.contains("Sign in to the Codex CLI"),
        "expected codex sign-in hint, got: {err}"
    );
}

#[test]
fn fetch_transformations_feed_decodes_proxy_response() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    std::env::set_var("HEADROOM_FULL_MESSAGE_LOGGING", "0");
    let app_storage_temp = tempfile::tempdir().expect("app storage tempdir");
    let _app_storage = AppStorageEnvGuard::isolated(app_storage_temp.path());
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 1024];
        let _ = stream.read(&mut buf);
        let body = serde_json::json!({
            "log_full_messages": true,
            "transformations": [{
                "request_id": "req-1",
                "timestamp": "2026-04-21T10:00:00Z",
                "provider": "anthropic",
                "model": "claude-sonnet-4-6",
                "input_tokens_original": 1000,
                "input_tokens_optimized": 250,
                "tokens_saved": 750,
                "savings_percent": 75.0,
                "transforms_applied": ["interceptor:ast-grep"],
                "request_messages": [{
                    "role": "user",
                    "content": "sk-ant-test Authorization: Bearer abcdefghijklmnop"
                }]
            }]
        })
        .to_string();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).unwrap();
    });

    let result = fetch_transformations_feed_from(&format!("http://127.0.0.1:{port}"), 50).unwrap();
    server.join().unwrap();

    assert!(result.proxy_reachable);
    assert!(!result.log_full_messages);
    assert_eq!(result.message_log_retention_hours, 24);
    assert_eq!(result.transformations.len(), 1);
    let event = &result.transformations[0];
    assert_eq!(event.request_id.as_deref(), Some("req-1"));
    assert_eq!(event.provider.as_deref(), Some("anthropic"));
    assert_eq!(event.tokens_saved, Some(750));
    assert_eq!(event.transforms_applied, vec!["interceptor:ast-grep"]);
    let redacted = serde_json::to_string(&event.request_messages).unwrap();
    assert!(!redacted.contains("sk-ant-test"));
    assert!(!redacted.contains("abcdefghijklmnop"));
    assert!(redacted.contains("[REDACTED]"));
}

#[test]
fn fetch_transformations_feed_returns_error_on_non_2xx_status() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 1024];
        let _ = stream.read(&mut buf);
        let response =
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        stream.write_all(response.as_bytes()).unwrap();
    });

    let err = fetch_transformations_feed_from(&format!("http://127.0.0.1:{port}"), 50).unwrap_err();
    server.join().unwrap();
    assert!(
        err.contains("503"),
        "expected status code in error, got: {err}"
    );
}

#[test]
fn count_memories_created_today_only_counts_today_entries() {
    use chrono::TimeZone;
    let json = r#"[
        {"id":"a","created_at":"2026-04-22T10:00:00"},
        {"id":"b","created_at":"2026-04-22T23:59:59"},
        {"id":"c","created_at":"2026-04-21T23:00:00"},
        {"id":"d","created_at":null},
        {"id":"e"}
    ]"#;
    let now = chrono::Utc.with_ymd_and_hms(2026, 4, 22, 12, 0, 0).unwrap();
    assert_eq!(count_memories_created_today(json, now).unwrap(), 2);
}

#[test]
fn count_memories_created_today_accepts_rfc3339_with_tz() {
    use chrono::TimeZone;
    let json = r#"[
        {"id":"a","created_at":"2026-04-22T10:00:00Z"},
        {"id":"b","created_at":"2026-04-22T02:00:00-09:00"}
    ]"#;
    // 2026-04-22T02:00:00-09:00 == 2026-04-22T11:00:00Z, both land on today.
    let now = chrono::Utc.with_ymd_and_hms(2026, 4, 22, 12, 0, 0).unwrap();
    assert_eq!(count_memories_created_today(json, now).unwrap(), 2);
}

#[test]
fn count_memories_created_today_handles_empty_and_errors() {
    let now = chrono::Utc::now();
    assert_eq!(count_memories_created_today("[]", now).unwrap(), 0);
    assert!(count_memories_created_today("not json", now).is_err());
}

#[test]
fn pattern_matches_project_requires_path_boundary() {
    assert!(pattern_matches_project(
        "File `/x/a/b/foo.py` missing",
        &[],
        "/x/a/b",
    ));
    // /x/ab must not match when root is /x/a
    assert!(!pattern_matches_project(
        "File `/x/ab/foo.py` missing",
        &[],
        "/x/a",
    ));
}

#[test]
fn pattern_matches_project_via_entity_refs() {
    assert!(pattern_matches_project(
        "Command failed",
        &["/x/a/tool.py".to_string()],
        "/x/a",
    ));
}

#[test]
fn parse_live_learnings_filters_and_parses() {
    let json = serde_json::to_string(&json!([
        {
            "id": "1",
            "content": "Pattern mentioning /x/a/foo.py",
            "created_at": "2026-04-22T10:00:00Z",
            "importance": 0.8,
            "metadata": {
                "source": "traffic_learner",
                "category": "environment",
                "evidence_count": 3
            },
            "entity_refs": []
        },
        {
            "id": "2",
            "content": "Unrelated project /y/z",
            "metadata": {"source": "traffic_learner", "category": "environment"},
            "entity_refs": []
        },
        {
            "id": "3",
            "content": "/x/a/bar.py",
            "metadata": {"source": "other"},
            "entity_refs": []
        }
    ]))
    .unwrap();

    let learnings = parse_live_learnings(&json, "/x/a").unwrap();
    assert_eq!(learnings.len(), 1);
    assert_eq!(learnings[0].id, "1");
    assert_eq!(learnings[0].category, "environment");
    assert_eq!(learnings[0].evidence_count, 3);
    assert_eq!(learnings[0].importance, 0.8);
}

#[test]
fn aggregate_live_learnings_returns_entry_per_path_including_empty() {
    let json = serde_json::to_string(&json!([
        {
            "id": "a1",
            "content": "Pattern in /x/a/foo.py",
            "metadata": {"source": "traffic_learner", "category": "environment"},
            "entity_refs": []
        },
        {
            "id": "b1",
            "content": "Pattern in /x/b/bar.py",
            "metadata": {"source": "traffic_learner", "category": "environment"},
            "entity_refs": []
        }
    ]))
    .unwrap();

    let paths = vec![
        "/x/a".to_string(),
        "/x/b".to_string(),
        "/x/empty".to_string(),
    ];
    let map = aggregate_live_learnings(&json, &paths).unwrap();

    assert_eq!(map.len(), 3, "one entry per requested path");
    assert_eq!(map.get("/x/a").unwrap().len(), 1);
    assert_eq!(map.get("/x/a").unwrap()[0].id, "a1");
    assert_eq!(map.get("/x/b").unwrap().len(), 1);
    assert_eq!(map.get("/x/b").unwrap()[0].id, "b1");
    assert!(
        map.get("/x/empty").unwrap().is_empty(),
        "paths with no matches get an empty Vec, not a missing key",
    );
}

#[test]
fn aggregate_live_learnings_bubbles_json_errors() {
    let paths = vec!["/x/a".to_string()];
    let err = aggregate_live_learnings("not json", &paths).unwrap_err();
    assert!(!err.is_empty());
}

#[test]
fn empty_live_learnings_for_projects_fills_each_path_with_empty_vec() {
    let paths = vec!["/x/a".to_string(), "/x/b".to_string()];
    let map = empty_live_learnings_for_projects(&paths);
    assert_eq!(map.len(), 2);
    assert!(map.get("/x/a").unwrap().is_empty());
    assert!(map.get("/x/b").unwrap().is_empty());
}

#[test]
fn fetch_transformations_feed_returns_error_when_proxy_unreachable() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    // Bind and immediately drop a listener so we know the port is free.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let err = fetch_transformations_feed_from(&format!("http://127.0.0.1:{port}"), 50).unwrap_err();
    assert!(!err.is_empty(), "expected a non-empty error message");
}

// ── classify_bootstrap_failure ───────────────────────────────────────────

#[test]
fn classify_bootstrap_failure_flags_certificate_verify_failed_as_ssl_interception() {
    let err: anyhow::Error = make_command_failure(
        "ssl.SSLError: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed",
    )
    .into();
    assert!(matches!(
        classify_bootstrap_failure(&err),
        BootstrapFailureKind::SslInterception
    ));
}

#[test]
fn classify_bootstrap_failure_flags_self_signed_with_hyphen_as_ssl_interception() {
    let err: anyhow::Error =
        make_command_failure("Could not fetch URL: self-signed certificate in certificate chain")
            .into();
    assert!(matches!(
        classify_bootstrap_failure(&err),
        BootstrapFailureKind::SslInterception
    ));
}

#[test]
fn classify_bootstrap_failure_flags_self_signed_without_hyphen_as_ssl_interception() {
    let err: anyhow::Error =
        make_command_failure("Could not fetch URL: self signed certificate in certificate chain")
            .into();
    assert!(matches!(
        classify_bootstrap_failure(&err),
        BootstrapFailureKind::SslInterception
    ));
}

#[test]
fn classify_bootstrap_failure_flags_no_usable_temporary_directory() {
    let err: anyhow::Error = make_command_failure(
        "FileNotFoundError: [Errno 2] No usable temporary directory found in \
         ['/var/folders/lp/.../T/', '/tmp', '/var/tmp', '/usr/tmp', \
         '/Users/x/Library/Application Support/Headroom/headroom']",
    )
    .into();
    assert!(matches!(
        classify_bootstrap_failure(&err),
        BootstrapFailureKind::NoUsableTempDir
    ));
}

#[test]
fn classify_bootstrap_failure_flags_pip_connection_reset_as_network() {
    let err: anyhow::Error =
        make_command_failure("ConnectionResetError: [Errno 54] Connection reset by peer").into();
    assert!(matches!(
        classify_bootstrap_failure(&err),
        BootstrapFailureKind::NetworkDownload
    ));
}

#[test]
fn classify_bootstrap_failure_returns_other_for_unrelated_command_errors() {
    let err: anyhow::Error =
        make_command_failure("ModuleNotFoundError: No module named 'headroom'").into();
    assert!(matches!(
        classify_bootstrap_failure(&err),
        BootstrapFailureKind::Other
    ));
}

#[test]
fn classify_bootstrap_failure_returns_other_for_unrecognized_non_command_chain() {
    let err = anyhow::anyhow!("something unexpected went wrong");
    assert!(matches!(
        classify_bootstrap_failure(&err),
        BootstrapFailureKind::Other
    ));
}

// ── read_applied_patterns_for_project + delete_applied_pattern ───────────

#[test]
fn read_applied_patterns_returns_empty_when_no_files_exist() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let result = read_applied_patterns_for_project(tmp.path().to_str().unwrap());
    assert!(result.claude_md.is_empty(), "no CLAUDE.md → empty sections");
    // memory.md lives under ~/.claude — we don't override HOME here, so we
    // can't assert it's empty. The CLAUDE.md side covers the parsing path.
}
