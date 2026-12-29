use super::*;

#[test]
fn read_applied_patterns_parses_claude_md_headroom_block() {
    let tmp = tempfile::tempdir().expect("tempdir");
    write_claude_md_with_headroom_block(tmp.path());

    let result = read_applied_patterns_for_project(tmp.path().to_str().unwrap());
    let titles: Vec<&str> = result.claude_md.iter().map(|s| s.title.as_str()).collect();
    assert!(
        titles.iter().any(|t| *t == "First Section"),
        "first section parsed, got titles: {titles:?}"
    );
    assert!(
        titles.iter().any(|t| *t == "Second Section"),
        "second section parsed, got titles: {titles:?}"
    );
    let first = result
        .claude_md
        .iter()
        .find(|s| s.title == "First Section")
        .expect("first section");
    assert_eq!(first.bullets.len(), 2);
}

#[tokio::test]
async fn delete_applied_pattern_removes_one_bullet_and_keeps_section() {
    let tmp = tempfile::tempdir().expect("tempdir");
    write_claude_md_with_headroom_block(tmp.path());

    delete_applied_pattern(
        tmp.path().to_str().unwrap().to_string(),
        "claude".into(),
        "First Section".into(),
        "First bullet.".into(),
    )
    .await
    .expect("delete bullet");

    let result = read_applied_patterns_for_project(tmp.path().to_str().unwrap());
    let first = result
        .claude_md
        .iter()
        .find(|s| s.title == "First Section")
        .expect("First Section preserved when one of two bullets deleted");
    assert_eq!(first.bullets, vec!["Second bullet.".to_string()]);
    assert!(
        result.claude_md.iter().any(|s| s.title == "Second Section"),
        "other sections preserved"
    );
}

#[tokio::test]
async fn delete_applied_pattern_drops_last_section_and_keeps_block_parseable() {
    // Regression: deleting the last bullet in the last section used to
    // truncate the block's trailing end marker, leaving the file
    // unparseable. After the fix, the block must still be reparseable
    // and the surviving section intact.
    let tmp = tempfile::tempdir().expect("tempdir");
    write_claude_md_with_headroom_block(tmp.path());

    delete_applied_pattern(
        tmp.path().to_str().unwrap().to_string(),
        "claude".into(),
        "Second Section".into(),
        "Third bullet.".into(),
    )
    .await
    .expect("delete bullet");

    let result = read_applied_patterns_for_project(tmp.path().to_str().unwrap());
    let titles: Vec<&str> = result.claude_md.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["First Section"],
        "Second Section dropped, First Section preserved"
    );
    let first = result
        .claude_md
        .iter()
        .find(|s| s.title == "First Section")
        .expect("First Section");
    assert_eq!(
        first.bullets,
        vec!["First bullet.".to_string(), "Second bullet.".to_string()]
    );

    // The on-disk file should still contain the end marker so a future
    // read won't return an empty result.
    let on_disk = std::fs::read_to_string(tmp.path().join("CLAUDE.md")).unwrap();
    assert!(
        on_disk.contains("<!-- headroom:learn:end -->"),
        "end marker preserved on disk, got:\n{on_disk}"
    );
}

#[tokio::test]
async fn delete_applied_pattern_rejects_unknown_file_kind() {
    let tmp = tempfile::tempdir().expect("tempdir");
    write_claude_md_with_headroom_block(tmp.path());

    let err = delete_applied_pattern(
        tmp.path().to_str().unwrap().to_string(),
        "garbage".into(),
        "First Section".into(),
        "First bullet.".into(),
    )
    .await
    .expect_err("unknown file_kind rejected");
    assert!(
        err.contains("Unknown file_kind"),
        "expected Unknown file_kind error, got: {err}"
    );
}

#[test]
fn watchdog_should_be_up_requires_runtime_installed() {
    // Even if every other gate is "ready", a missing runtime means the
    // watchdog should not expect Python to be reachable yet.
    assert!(!watchdog_should_be_up(false, false, false, false, false));
}

#[test]
fn watchdog_should_be_up_when_all_gates_clear() {
    // Installed, not paused, not booting, not upgrading, not bypassed —
    // this is the one input combination that must return true.
    assert!(watchdog_should_be_up(true, false, false, false, false));
}

#[test]
fn watchdog_should_be_up_respects_user_pause() {
    assert!(!watchdog_should_be_up(true, true, false, false, false));
}

#[test]
fn watchdog_should_be_up_skips_during_boot() {
    assert!(!watchdog_should_be_up(true, false, true, false, false));
}

#[test]
fn watchdog_should_be_up_skips_during_runtime_upgrade() {
    assert!(!watchdog_should_be_up(true, false, false, true, false));
}

/// Critical regression guard. Removing the bypass clause from
/// `watchdog_should_be_up` would silently turn the watchdog into a thrash
/// loop the moment the pricing gate fires — it would keep restarting
/// Python while the bypass forwarder is doing its job, eventually
/// tripping the auto-pause path that strips Claude Code's env var.
#[test]
fn watchdog_should_be_up_skips_when_pricing_gate_bypassed() {
    assert!(!watchdog_should_be_up(true, false, false, false, true));
}

#[test]
fn auto_resume_backoff_escalates_then_caps() {
    use std::time::Duration;
    // 30s -> 1m -> 2m for the first three attempts, then a 5m cap that holds
    // for all later attempts so a persistent outage retries indefinitely
    // without hammering restart.
    assert_eq!(auto_resume_backoff(0), Duration::from_secs(30));
    assert_eq!(auto_resume_backoff(1), Duration::from_secs(60));
    assert_eq!(auto_resume_backoff(2), Duration::from_secs(120));
    assert_eq!(auto_resume_backoff(3), Duration::from_secs(300));
    assert_eq!(auto_resume_backoff(50), Duration::from_secs(300));
}

#[test]
fn is_port_conflict_failure_matches_non_headroom_bail() {
    assert!(is_port_conflict_failure(
        "port 6768 is occupied by a non-headroom process (python3.1 pid 1073); ..."
    ));
}

#[test]
fn is_port_conflict_failure_matches_already_running_message() {
    // Distinct from a foreign-process conflict: a stale headroom child
    // still bound to the port.
    assert!(is_port_conflict_failure(
        "spawn aborted: headroom proxy already running on port 6768"
    ));
}

#[test]
fn is_port_conflict_failure_rejects_unrelated_errors() {
    // Generic startup failures must NOT route to the rate-limited port-
    // conflict fingerprint — they need the Error-level capture.
    assert!(!is_port_conflict_failure(
        "ModuleNotFoundError: No module named 'headroom'"
    ));
    assert!(!is_port_conflict_failure(
        "venv interpreter exited with status 1"
    ));
    assert!(!is_port_conflict_failure(""));
}

#[test]
fn parse_request_count_reads_nested_requests_total() {
    let body = json!({
        "requests": { "total": 42, "active": 1 },
        "tokens": { "saved": 100 }
    })
    .to_string();
    assert_eq!(parse_request_count_from_stats_body(&body), Some(42));
}

#[test]
fn parse_request_count_falls_back_to_legacy_keys() {
    // Older /stats payloads exposed the count under flat keys. The
    // verification poller has to keep working against any of them or it
    // will get stuck on a runtime mid-upgrade between schema versions.
    let body = json!({ "total_requests": 7 }).to_string();
    assert_eq!(parse_request_count_from_stats_body(&body), Some(7));

    let body = json!({ "totalRequests": 9 }).to_string();
    assert_eq!(parse_request_count_from_stats_body(&body), Some(9));

    let body = json!({ "nested": { "requests_total": 11 } }).to_string();
    assert_eq!(parse_request_count_from_stats_body(&body), Some(11));
}

#[test]
fn parse_request_count_returns_none_when_absent() {
    let body = json!({ "tokens": { "saved": 100 } }).to_string();
    assert_eq!(parse_request_count_from_stats_body(&body), None);
    assert_eq!(parse_request_count_from_stats_body("not json"), None);
}

#[test]
fn parse_request_counts_by_agent_keys_by_agent_id() {
    let body = json!({
        "agent_usage": {
            "agents": [
                { "agent": "claude-code", "requests": 5 },
                { "agent": "codex", "requests": 2 }
            ]
        }
    })
    .to_string();
    let counts = parse_request_counts_by_agent(&body).unwrap();
    assert_eq!(counts.get("claude-code"), Some(&5));
    assert_eq!(counts.get("codex"), Some(&2));

    // Proxy up, no traffic yet: empty map, not None.
    let empty = json!({ "agent_usage": { "agents": [] } }).to_string();
    assert!(parse_request_counts_by_agent(&empty).unwrap().is_empty());

    // Unparseable body is None so the poller treats it as unreachable.
    assert!(parse_request_counts_by_agent("not json").is_none());
}

#[test]
fn build_watchdog_give_up_report_uses_exit_status_when_present() {
    let report = build_watchdog_give_up_report(
        3,
        false,
        false,
        Some("exit status: 1".to_string()),
        Some("Traceback (most recent call last):\n  ...".to_string()),
        None,
        None,
        false,
        None,
        None,
        "ok".to_string(),
    );
    assert_eq!(report.tracked_child_exit_status, "exit status: 1");
    assert_eq!(report.consecutive_failures, 3);
    assert_eq!(
        report.message,
        "proxy_unreachable_post_boot (auto_paused after 3 failures)"
    );
    assert_eq!(
        report.log_tail.as_deref(),
        Some("Traceback (most recent call last):\n  ...")
    );
}

#[test]
fn build_watchdog_give_up_report_falls_back_when_child_untracked() {
    // headroom_process_exited returns None when no Child handle is held
    // or the OS hasn't reaped the child. Payload must still be useful.
    let report = build_watchdog_give_up_report(
        5,
        true,
        false,
        None,
        None,
        None,
        None,
        false,
        None,
        None,
        "refused".to_string(),
    );
    assert_eq!(report.tracked_child_exit_status, "still_alive_or_untracked");
    assert!(report.bypass_active);
    assert!(report.log_tail.is_none());
}

#[test]
fn build_watchdog_give_up_report_drops_empty_log_tail() {
    // tail_log_file returns "" when the log file is missing or unreadable.
    // Empty tails must not become an empty `proxy_log_tail` Sentry extra.
    let report = build_watchdog_give_up_report(
        3,
        false,
        false,
        None,
        Some(String::new()),
        None,
        None,
        false,
        None,
        None,
        "timeout".to_string(),
    );
    assert!(report.log_tail.is_none());
}

#[test]
fn build_watchdog_give_up_report_propagates_upgrade_flag() {
    let report = build_watchdog_give_up_report(
        3,
        false,
        true,
        None,
        None,
        None,
        None,
        false,
        None,
        None,
        "timeout".to_string(),
    );
    assert!(report.runtime_upgrade_in_progress);
}

#[test]
fn build_watchdog_give_up_report_carries_last_startup_error() {
    let report = build_watchdog_give_up_report(
        3,
        false,
        false,
        None,
        None,
        Some("Address already in use (os error 48)".to_string()),
        None,
        false,
        None,
        None,
        "refused".to_string(),
    );
    assert_eq!(
        report.last_startup_error.as_deref(),
        Some("Address already in use (os error 48)")
    );
}

#[test]
fn build_watchdog_give_up_report_drops_empty_last_startup_error() {
    let report = build_watchdog_give_up_report(
        3,
        false,
        false,
        None,
        None,
        Some(String::new()),
        None,
        false,
        None,
        None,
        "ok".to_string(),
    );
    assert!(report.last_startup_error.is_none());
}

#[test]
fn build_watchdog_give_up_report_carries_diagnostic_fields() {
    // Busy-event-loop signature: process alive, port still binds,
    // backend /readyz times out, log silent for ~30s.
    let report = build_watchdog_give_up_report(
        3,
        false,
        false,
        None,
        None,
        None,
        Some(54321),
        true,
        Some(120),
        Some(30),
        "timeout".to_string(),
    );
    assert_eq!(report.tracked_pid, Some(54321));
    assert!(report.port_accepts_tcp);
    assert_eq!(report.process_cpu_secs, Some(120));
    assert_eq!(report.log_silent_secs, Some(30));
    assert_eq!(report.backend_readyz_outcome, "timeout");
}

#[test]
fn readyz_failed_checks_csv_lists_only_unhealthy_sorted() {
    let body = serde_json::json!({
        "checks": {
            "startup": { "ready": true },
            "upstream": { "ready": false },
            "memory": { "ready": false },
            "cache": { "ready": true },
        }
    });
    assert_eq!(readyz_failed_checks_csv(&body), "memory,upstream");
}

#[test]
fn readyz_failed_checks_csv_empty_when_all_ready_or_no_checks() {
    let all_ready = serde_json::json!({ "checks": { "upstream": { "ready": true } } });
    assert_eq!(readyz_failed_checks_csv(&all_ready), "");
    let no_checks = serde_json::json!({ "ready": false });
    assert_eq!(readyz_failed_checks_csv(&no_checks), "");
}

#[test]
fn readyz_failure_is_upstream_only_matches_only_upstream() {
    assert!(readyz_failure_is_upstream_only("http_503:upstream"));
    assert!(!readyz_failure_is_upstream_only("http_503:upstream,memory"));
    assert!(!readyz_failure_is_upstream_only("http_503:memory"));
    assert!(!readyz_failure_is_upstream_only("http_503"));
    assert!(!readyz_failure_is_upstream_only("ok"));
    assert!(!readyz_failure_is_upstream_only("timeout"));
}
