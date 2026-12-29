use super::*;

#[cfg(target_os = "macos")]
#[test]
#[serial_test::serial]
fn dedicated_cleanup_rollback_removes_app_state_only() {
    let scratch = tempfile::tempdir().expect("scratch");
    let _guard = AppStorageEnvGuard::isolated(scratch.path());
    let app_dir = crate::storage::app_data_dir();
    std::fs::create_dir_all(&app_dir).expect("create app storage");
    std::fs::write(app_dir.join("runtime.json"), "{}").expect("write app storage");
    let library = scratch.path().join("Library");
    let preferences = library
        .join("Preferences")
        .join("com.tarunagarwal.mac-ai-switchboard.plist");
    let caches = library
        .join("Caches")
        .join("com.tarunagarwal.mac-ai-switchboard");
    let logs = library.join("Logs").join("Mac AI Switchboard");
    let webkit = library
        .join("WebKit")
        .join("com.tarunagarwal.mac-ai-switchboard");
    for path in [
        preferences.clone(),
        caches.join("cache.db"),
        logs.join("app.log"),
        webkit.join("data"),
    ] {
        std::fs::create_dir_all(path.parent().expect("state parent")).expect("create state parent");
        std::fs::write(path, "state").expect("write state file");
    }

    let preview = crate::dedicated_cleanup_rollback::preview_dedicated_cleanup_rollback_inner(
        None,
        "app-state".to_string(),
    )
    .expect("preview");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert_eq!(
        preview.confirmation_phrase,
        "Delete com.tarunagarwal.mac-ai-switchboard app state"
    );

    let result = crate::dedicated_cleanup_rollback::execute_dedicated_cleanup_rollback_inner(
        None,
        "app-state".to_string(),
        preview.confirmation_phrase,
    )
    .expect("execute cleanup");

    assert!(!preferences.exists());
    assert!(!caches.exists());
    assert!(!logs.exists());
    assert!(!webkit.exists());
    assert!(app_dir.exists());
    assert!(result
        .verification
        .join(" ")
        .contains("App-state cleanup completed"));
}

#[test]
fn zero_spend_ignores_days_with_only_cli_filtering_savings() {
    // CLI/RTK filtering inflates the token total but never the compression
    // dollar figure (those tokens never reach a model request), so a day with
    // token savings but zero compression-USD is not an anomaly.
    let days = vec![daily_point("2026-06-16", 0.0, 5_000, 0.0, 0)];
    assert!(zero_spend_affected_days(&days).is_empty());
}

#[test]
fn zero_spend_flags_compression_savings_with_no_spend() {
    // Compression dollars recorded but the spend pipeline reported nothing.
    let days = vec![daily_point("2026-06-16", 0.12, 5_000, 0.0, 0)];
    assert_eq!(zero_spend_affected_days(&days), vec!["2026-06-16"]);
}

#[test]
fn zero_spend_ignores_compression_days_that_recorded_spend() {
    let days = vec![daily_point("2026-06-16", 0.12, 5_000, 0.34, 8_000)];
    assert!(zero_spend_affected_days(&days).is_empty());
}

#[test]
fn zero_spend_ignores_pre_schema_cutoff_days() {
    // Pre-v6 records deserialize spend fields as 0; never flag them.
    let days = vec![daily_point("2026-04-12", 0.12, 5_000, 0.0, 0)];
    assert!(zero_spend_affected_days(&days).is_empty());
}

#[test]
fn app_quit_requested_properties_include_source_and_runtime_state() {
    assert_eq!(
        app_quit_requested_properties(QuitSource::SettingsButton, false),
        json!({
            "source": "settings_button",
            "runtime_paused": false,
        })
    );
    assert_eq!(
        app_quit_requested_properties(QuitSource::TrayMenu, true),
        json!({
            "source": "tray_menu",
            "runtime_paused": true,
        })
    );
}

#[test]
fn tray_visual_keeps_running_during_brief_unhealthy_probe_blips() {
    let mut unhealthy_streak = 0;

    for _ in 0..7 {
        assert_eq!(
            debounced_tray_runtime_visual(
                TrayRuntimeVisual::Unhealthy,
                Some(TrayRuntimeVisual::Running),
                &mut unhealthy_streak,
            ),
            TrayRuntimeVisual::Running
        );
    }

    assert_eq!(
        debounced_tray_runtime_visual(
            TrayRuntimeVisual::Unhealthy,
            Some(TrayRuntimeVisual::Running),
            &mut unhealthy_streak,
        ),
        TrayRuntimeVisual::Unhealthy
    );
}

#[test]
fn tray_visual_resets_unhealthy_streak_after_recovery() {
    let mut unhealthy_streak = 0;

    assert_eq!(
        debounced_tray_runtime_visual(
            TrayRuntimeVisual::Unhealthy,
            Some(TrayRuntimeVisual::Running),
            &mut unhealthy_streak,
        ),
        TrayRuntimeVisual::Running
    );
    assert_eq!(
        debounced_tray_runtime_visual(
            TrayRuntimeVisual::Running,
            Some(TrayRuntimeVisual::Running),
            &mut unhealthy_streak,
        ),
        TrayRuntimeVisual::Running
    );
    assert_eq!(unhealthy_streak, 0);
}

#[test]
fn updater_endpoint_parser_accepts_json_arrays() {
    let parsed = parse_updater_endpoint_list(
        r#"["https://updates.example.com/latest.json", " https://backup.example.com/feed "]"#,
    )
    .expect("json endpoint list");

    assert_eq!(parsed.len(), 2);
    assert_eq!(
        parsed[0].as_str(),
        "https://updates.example.com/latest.json"
    );
    assert_eq!(parsed[1].as_str(), "https://backup.example.com/feed");
}

#[test]
fn updater_endpoint_parser_accepts_comma_or_newline_lists() {
    let parsed = parse_updater_endpoint_list(
        "https://updates.example.com/latest.json,\nhttps://backup.example.com/feed",
    )
    .expect("delimited endpoint list");

    assert_eq!(parsed.len(), 2);
    assert_eq!(
        parsed[0].as_str(),
        "https://updates.example.com/latest.json"
    );
    assert_eq!(parsed[1].as_str(), "https://backup.example.com/feed");
}

#[test]
fn updater_endpoint_parser_rejects_empty_or_insecure_values() {
    let empty = parse_updater_endpoint_list(" \n , ").expect_err("empty list should fail");
    assert!(empty.contains("HEADROOM_UPDATER_ENDPOINTS"));

    let insecure = parse_updater_endpoint_list("http://updates.example.com/latest.json")
        .expect_err("http endpoint should fail");
    assert!(insecure.contains("must use HTTPS"));
}

#[test]
#[test]
#[serial_test::serial]
fn local_only_blocks_contact_request_before_url_or_email_validation() {
    let _local_only = LocalOnlyEnvGuard::enabled();
    let err =
        reject_contact_request_in_local_only().expect_err("local-only blocks contact requests");

    assert_eq!(
        err,
        "Support/contact requests are disabled in local-only mode."
    );
}

#[test]
fn contact_request_url_validator_rejects_ssrf_and_injection_shapes() {
    assert!(
        validate_contact_request_url("https://github.com/tarunag10/mac-ai-switchboard/issues",)
            .is_some()
    );
    for raw in [
        "http://github.com/tarunag10/mac-ai-switchboard/issues",
        "https://127.0.0.1/contact",
        "https://localhost/contact",
        "https://10.0.0.4/contact",
        "https://user:pass@github.com/tarunag10/mac-ai-switchboard/issues",
        "https://github.com.evil.example/contact",
        "https://github.com/tarunag10/mac-ai-switchboard/issues\nhttps://evil.example",
    ] {
        assert!(
            validate_contact_request_url(raw).is_none(),
            "{raw} should be rejected"
        );
    }
}

#[test]
fn connector_smoke_shell_command_uses_login_shell_safe_fixed_prompts() {
    assert_eq!(
        crate::connector_smoke::shell_single_quote("don't drift"),
        "'don'\"'\"'t drift'"
    );
    let codex = crate::connector_smoke::connector_smoke_shell_command("codex", "say it's ok")
        .expect("codex smoke supported");
    assert!(codex.starts_with("codex exec --ephemeral --sandbox read-only"));
    assert!(codex.contains("--skip-git-repo-check --ignore-rules"));
    assert!(codex.ends_with("'say it'\"'\"'s ok'"));

    let claude = crate::connector_smoke::connector_smoke_shell_command("claude_code", "verify")
        .expect("claude smoke supported");
    assert!(claude.starts_with("claude --print --no-session-persistence"));
    assert!(claude.contains("--tools '' --output-format text 'verify'"));
    assert!(crate::connector_smoke::connector_smoke_shell_command("cursor", "verify").is_none());
}

#[test]
fn connector_smoke_requires_the_exact_expected_response() {
    assert!(crate::connector_smoke::connector_smoke_response_matches(
        "switchboard verification ok\n"
    ));
    assert!(crate::connector_smoke::connector_smoke_response_matches(
        "  switchboard verification ok  \n"
    ));
    assert!(!crate::connector_smoke::connector_smoke_response_matches(
        "switchboard verification okay\n"
    ));
    assert!(!crate::connector_smoke::connector_smoke_response_matches(
        "prefix\nswitchboard verification ok\n"
    ));
    assert!(!crate::connector_smoke::connector_smoke_response_matches(
        ""
    ));
}

#[test]
fn prerelease_versions_are_detected() {
    assert!(is_prerelease_version("0.2.44-rc.1"));
    assert!(is_prerelease_version("0.2.44-staging"));
    assert!(!is_prerelease_version("0.2.44"));
    assert!(!is_prerelease_version("1.0.0"));
}

#[test]
fn beta_channel_enabled_from_recognises_truthy_env_values() {
    assert!(beta_channel_enabled_from(Some("1"), false));
    assert!(beta_channel_enabled_from(Some("true"), false));
    assert!(beta_channel_enabled_from(Some("TRUE"), false));
    assert!(beta_channel_enabled_from(Some(" yes "), false));
}

#[test]
fn beta_channel_enabled_from_rejects_other_env_values() {
    assert!(!beta_channel_enabled_from(None, false));
    assert!(!beta_channel_enabled_from(Some(""), false));
    assert!(!beta_channel_enabled_from(Some("0"), false));
    assert!(!beta_channel_enabled_from(Some("false"), false));
    assert!(!beta_channel_enabled_from(Some("no"), false));
}

#[test]
fn beta_channel_enabled_from_honours_sentinel_file() {
    assert!(beta_channel_enabled_from(None, true));
    assert!(beta_channel_enabled_from(Some("0"), true));
}

#[test]
fn select_updater_endpoints_uses_stable_when_not_preferring_staging() {
    assert_eq!(
        select_updater_endpoints(Some("https://stable"), Some("https://staging"), false),
        Some("https://stable")
    );
    assert_eq!(
        select_updater_endpoints(Some("https://stable"), None, false),
        Some("https://stable")
    );
    assert_eq!(
        select_updater_endpoints(None, Some("https://staging"), false),
        None
    );
}

#[test]
fn select_updater_endpoints_prefers_staging_when_available() {
    assert_eq!(
        select_updater_endpoints(Some("https://stable"), Some("https://staging"), true),
        Some("https://staging")
    );
}

#[test]
fn select_updater_endpoints_falls_back_to_stable_when_staging_missing() {
    assert_eq!(
        select_updater_endpoints(Some("https://stable"), None, true),
        Some("https://stable")
    );
    assert_eq!(select_updater_endpoints(None, None, true), None);
}

#[test]
fn resolve_release_updater_config_picks_stable_for_stable_version_with_beta_off() {
    let config = resolve_release_updater_config(
        "0.3.0",
        false,
        Some(TEST_UPDATER_PUBLIC_KEY),
        Some("https://stable.example.com/latest.json"),
        Some("https://staging.example.com/latest.json"),
        false,
    )
    .expect("config")
    .expect("Some(config)");

    assert_eq!(config.endpoints.len(), 1);
    assert_eq!(
        config.endpoints[0].as_str(),
        "https://stable.example.com/latest.json"
    );
}

#[test]
fn resolve_release_updater_config_picks_staging_when_beta_channel_on() {
    let config = resolve_release_updater_config(
        "0.3.0",
        true,
        Some(TEST_UPDATER_PUBLIC_KEY),
        Some("https://stable.example.com/latest.json"),
        Some("https://staging.example.com/latest.json"),
        false,
    )
    .expect("config")
    .expect("Some(config)");

    assert_eq!(
        config.endpoints[0].as_str(),
        "https://staging.example.com/latest.json"
    );
}

#[test]
fn resolve_release_updater_config_picks_staging_for_prerelease_even_with_beta_off() {
    let config = resolve_release_updater_config(
        "0.3.1-rc.2",
        false,
        Some(TEST_UPDATER_PUBLIC_KEY),
        Some("https://stable.example.com/latest.json"),
        Some("https://staging.example.com/latest.json"),
        false,
    )
    .expect("config")
    .expect("Some(config)");

    assert_eq!(
        config.endpoints[0].as_str(),
        "https://staging.example.com/latest.json"
    );
}

#[test]
fn resolve_release_updater_config_falls_back_to_stable_when_staging_unconfigured() {
    let config = resolve_release_updater_config(
        "0.3.0",
        true,
        Some(TEST_UPDATER_PUBLIC_KEY),
        Some("https://stable.example.com/latest.json"),
        None,
        false,
    )
    .expect("config")
    .expect("Some(config)");

    assert_eq!(
        config.endpoints[0].as_str(),
        "https://stable.example.com/latest.json"
    );
}

#[test]
fn resolve_release_updater_config_disables_updates_when_unconfigured_in_release() {
    let config =
        resolve_release_updater_config("0.3.0", false, None, None, None, false).expect("config");

    assert!(config.is_none());
}

#[test]
fn resolve_release_updater_config_disables_updates_in_debug_when_unconfigured() {
    let result = resolve_release_updater_config("0.3.0", true, None, None, None, true)
        .expect("debug config resolves to None");
    assert!(result.is_none());
}
