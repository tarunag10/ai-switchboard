use super::*;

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
