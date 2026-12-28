use super::super::*;
use super::*;
use serde_json::json;

#[test]
#[serial_test::serial]
// lifecycle-intent: apply,verify,off
fn opencode_setup_writes_verifies_and_cleans_native_routing_only() {
    let home = TestHome::new();
    let sidecar = home
        .path()
        .join(".config")
        .join("opencode")
        .join(SWITCHBOARD_ROUTING_FILE);
    let config = home
        .path()
        .join(".config")
        .join("opencode")
        .join(OPENCODE_CONFIG_FILE);
    fs::create_dir_all(sidecar.parent().unwrap()).expect("create opencode dir");
    fs::write(&sidecar, "# opencode user note\nkeep this\n").expect("seed sidecar");
    fs::write(
        &config,
        r#"{"provider":{"custom":{"name":"Custom"}},"theme":"system"}"#,
    )
    .expect("seed opencode config");

    let result = super::super::apply_client_setup("opencode").expect("apply opencode setup");
    assert!(result.applied);
    assert!(!result.already_configured);
    assert!(result.changed_files.contains(&config.display().to_string()));
    assert!(result
        .changed_files
        .contains(&sidecar.display().to_string()));
    assert_eq!(result.backup_files.len(), 2);
    assert!(result.verification.verified);
    assert!(result
        .summary
        .contains("OpenCode Switchboard sidecar written"));

    let content = fs::read_to_string(&sidecar).expect("read sidecar");
    assert!(content.contains("# opencode user note\nkeep this"));
    assert!(content.contains("# >>> ai-switchboard:opencode >>>"));
    assert!(content.contains(super::super::HEADROOM_OPENAI_BASE_URL));
    let config_value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&config).expect("read config"))
            .expect("parse config");
    assert_eq!(config_value["theme"], "system");
    assert_eq!(config_value["provider"]["custom"]["name"], "Custom");
    assert_eq!(
        config_value["provider"]["headroom"]["options"]["baseURL"],
        super::super::HEADROOM_OPENAI_BASE_URL
    );

    let detected_clients = vec![ClientStatus {
        id: "opencode".into(),
        name: "OpenCode".into(),
        installed: true,
        configured: false,
        health: ClientHealth::Attention,
        notes: vec![
            "OpenCode binary: /opt/homebrew/bin/opencode".into(),
            format!(
                "OpenCode config surface: {}",
                home.path().join(".config").join("opencode").display()
            ),
        ],
    }];
    let connectors = list_client_connectors(&detected_clients).expect("list connectors");
    let opencode = connectors
        .iter()
        .find(|connector| connector.client_id == "opencode")
        .expect("opencode connector");
    assert!(opencode.enabled);
    assert!(opencode.verified);
    assert!(opencode.last_configured_at.is_some());
    assert!(opencode
        .automation_path
        .iter()
        .all(|stage| stage.status == "ready"));

    super::super::disable_client_setup("opencode").expect("disable opencode setup");
    let content = fs::read_to_string(&sidecar).expect("read cleaned sidecar");
    assert_eq!(content, "# opencode user note\nkeep this\n");
    let config_value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&config).expect("read config"))
            .expect("parse config");
    assert!(config_value["provider"]["headroom"].is_null());
    assert_eq!(config_value["provider"]["custom"]["name"], "Custom");
    let verification =
        super::super::verify_client_setup("opencode").expect("verify cleaned opencode setup");
    assert!(!verification.verified);
}

#[test]
#[serial_test::serial]
// lifecycle-intent: apply,verify,off
fn windsurf_setup_writes_verifies_and_off_cleanup_removes_native_routing_only() {
    let home = TestHome::new();
    let windsurf_dir = test_windsurf_root(home.path()).join("User");
    fs::create_dir_all(&windsurf_dir).unwrap();
    let settings_json = windsurf_dir.join("settings.json");
    fs::write(
            &settings_json,
            r#"{"workbench.colorTheme":"Quiet Light","assistant":{"defaultModel":"claude-3-5-sonnet"}}"#,
        )
        .unwrap();

    let result = super::super::apply_client_setup("windsurf").expect("apply windsurf setup");
    assert!(result.applied);
    assert!(!result.already_configured);
    assert!(result
        .changed_files
        .contains(&settings_json.display().to_string()));
    assert_eq!(result.backup_files.len(), 1);
    assert!(result.verification.verified);

    let configured: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings_json).expect("read settings"))
            .expect("parse settings");
    assert_eq!(configured["workbench.colorTheme"], "Quiet Light");
    assert_eq!(configured["assistant"]["defaultModel"], "claude-3-5-sonnet");
    assert_eq!(
        configured["anthropic.baseUrl"],
        super::super::HEADROOM_ANTHROPIC_BASE_URL
    );
    assert!(configured
        .get(format!(
            "// >>> {} >>>",
            super::super::WINDSURF_MARKER_PREFIX
        ))
        .is_some());

    super::super::disable_client_setup("windsurf").expect("disable windsurf setup");
    let cleaned: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings_json).expect("read cleaned"))
            .expect("parse cleaned settings");
    assert_eq!(cleaned["workbench.colorTheme"], "Quiet Light");
    assert_eq!(cleaned["assistant"]["defaultModel"], "claude-3-5-sonnet");
    assert!(cleaned.get("anthropic.baseUrl").is_none());
    assert!(cleaned
        .get(format!(
            "// >>> {} >>>",
            super::super::WINDSURF_MARKER_PREFIX
        ))
        .is_none());
    assert!(cleaned
        .get(format!(
            "// <<< {} <<<",
            super::super::WINDSURF_MARKER_PREFIX
        ))
        .is_none());

    let verification =
        super::super::verify_client_setup("windsurf").expect("verify cleaned windsurf setup");
    assert!(!verification.verified);
}

#[test]
#[serial_test::serial]
// lifecycle-intent: apply,verify,off
fn zed_setup_writes_verifies_and_off_cleanup_removes_native_routing_only() {
    let home = TestHome::new();
    let zed_dir = home.path().join(".config").join("zed");
    fs::create_dir_all(&zed_dir).unwrap();
    let settings_json = zed_dir.join("settings.json");
    fs::write(
        &settings_json,
        r#"{"theme":"One Dark","assistant":{"default_model":"claude-3-5-sonnet"}}"#,
    )
    .unwrap();

    let result = super::super::apply_client_setup("zed_ai").expect("apply zed setup");
    assert!(result.applied);
    assert!(!result.already_configured);
    assert!(result
        .changed_files
        .contains(&settings_json.display().to_string()));
    assert!(result.backup_files.len() == 1);
    assert!(result.verification.verified);

    let configured: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings_json).expect("read settings"))
            .expect("parse settings");
    assert_eq!(configured["theme"], "One Dark");
    assert_eq!(
        configured["assistant"]["default_model"],
        "claude-3-5-sonnet"
    );
    assert_eq!(
        configured["anthropic.baseUrl"],
        super::super::HEADROOM_ANTHROPIC_BASE_URL
    );
    assert!(configured
        .get(format!("// >>> {} >>>", super::super::ZED_MARKER_PREFIX))
        .is_some());

    super::super::disable_client_setup("zed_ai").expect("disable zed setup");
    let cleaned: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings_json).expect("read cleaned"))
            .expect("parse cleaned settings");
    assert_eq!(cleaned["theme"], "One Dark");
    assert_eq!(cleaned["assistant"]["default_model"], "claude-3-5-sonnet");
    assert!(cleaned.get("anthropic.baseUrl").is_none());
    assert!(cleaned
        .get(format!("// >>> {} >>>", super::super::ZED_MARKER_PREFIX))
        .is_none());
    assert!(cleaned
        .get(format!("// <<< {} <<<", super::super::ZED_MARKER_PREFIX))
        .is_none());

    let verification =
        super::super::verify_client_setup("zed_ai").expect("verify cleaned zed setup");
    assert!(!verification.verified);
}

#[test]
#[serial_test::serial]
fn grok_sidecar_setup_is_managed_and_never_reads_or_writes_xai_credentials() {
    let home = TestHome::new();
    let connectors = [("grok_cli", "Grok / xAI CLI")];

    for (client_id, name) in connectors {
        let sidecar = planned_sidecar_routing_path(client_id).expect("sidecar path available");
        fs::create_dir_all(sidecar.parent().unwrap()).expect("create sidecar parent");
        fs::write(&sidecar, format!("# {client_id} user note\nkeep this\n")).expect("seed sidecar");

        let result =
            super::super::apply_client_setup(client_id).expect("apply managed sidecar setup");
        assert!(result.verification.verified);
        let content = fs::read_to_string(&sidecar).expect("read sidecar");
        assert!(content.contains(&format!("# {client_id} user note\nkeep this")));
        assert!(content.contains("routing-intent sidecar"));

        let detected_clients = vec![ClientStatus {
            id: client_id.into(),
            name: name.into(),
            installed: true,
            configured: false,
            health: ClientHealth::Attention,
            notes: vec![format!("{name} config surface: {}", sidecar.display())],
        }];
        let listed = list_client_connectors(&detected_clients).expect("list connectors");
        let connector = listed
            .iter()
            .find(|connector| connector.client_id == client_id)
            .unwrap_or_else(|| panic!("{client_id} connector listed"));
        assert_eq!(
            connector.support_status,
            ClientConnectorSupportStatus::Managed,
            "{client_id} sidecar lifecycle is safely managed"
        );
        assert!(connector.enabled, "{client_id} should be enabled");
        assert!(connector.verified, "{client_id} should be verified");
        assert!(connector.config_creation_steps.is_empty());
        let preview = connector
            .config_dry_run_preview
            .as_ref()
            .expect("managed connector dry-run preview");
        assert!(preview.apply_blocked_reason.contains("read-only"));
        assert!(preview.writes.is_empty());
        assert!(connector.automation_path.is_empty());
        super::super::disable_client_setup(client_id).expect("off cleanup");
    }

    assert!(
        !home.path().join(".aws").join("credentials").exists(),
        "Amazon Q sidecar setup must not create AWS credentials"
    );
}

#[test]
#[serial_test::serial]
fn caveman_block_round_trips_for_configured_clients() {
    let home = TestHome::new();
    seed_caveman_clients_configured();

    super::super::enable_caveman_integration("scoped").expect("enable caveman");

    let claude =
        fs::read_to_string(home.path().join(".claude").join("CLAUDE.md")).expect("read claude");
    let codex =
        fs::read_to_string(home.path().join(".codex").join("AGENTS.md")).expect("read codex");
    assert!(claude.contains("ai-switchboard:caveman"));
    assert!(claude.contains("Switchboard Caveman, scoped"));
    assert!(codex.contains("ai-switchboard:caveman"));
    assert!(codex.contains("Switchboard Caveman, scoped"));
}

#[test]
#[serial_test::serial]
fn caveman_level_switch_rewrites_managed_body() {
    let home = TestHome::new();
    seed_caveman_clients_configured();

    super::super::enable_caveman_integration("scoped").expect("enable scoped");
    super::super::enable_caveman_integration("aggressive").expect("enable aggressive");

    let agents =
        fs::read_to_string(home.path().join(".codex").join("AGENTS.md")).expect("read codex");
    assert!(agents.contains("Switchboard Caveman, aggressive"));
    assert!(!agents.contains("Switchboard Caveman, scoped"));
}

#[test]
#[serial_test::serial]
fn caveman_integration_match_detects_stale_level_body() {
    let _home = TestHome::new();
    seed_caveman_clients_configured();

    super::super::enable_caveman_integration("scoped").expect("enable scoped");

    assert!(
        super::super::caveman_integration_matches_level("scoped").expect("check scoped"),
        "scoped body should match"
    );
    assert!(
        !super::super::caveman_integration_matches_level("compact_chinese")
            .expect("check compact chinese"),
        "compact Chinese should not match stale scoped body"
    );
}

#[test]
#[serial_test::serial]
fn caveman_compact_chinese_profile_is_internal_only() {
    let home = TestHome::new();
    seed_caveman_clients_configured();

    super::super::enable_caveman_integration("compact_chinese").expect("enable compact chinese");

    let agents =
        fs::read_to_string(home.path().join(".codex").join("AGENTS.md")).expect("read codex");
    assert!(agents.contains("Switchboard Caveman, compact Chinese experimental"));
    assert!(agents.contains("private internal planning notes"));
    assert!(agents.contains("user-visible replies"));
    assert!(agents.contains("legal, safety"));
    assert!(agents.contains("debugging"));
    assert!(agents.contains("release-readiness"));
    assert!(agents.contains("Never translate code"));
}

#[test]
#[serial_test::serial]
fn caveman_disable_and_full_cleanup_remove_managed_blocks() {
    let home = TestHome::new();
    seed_caveman_clients_configured();

    super::super::enable_caveman_integration("scoped").expect("enable caveman");
    assert!(super::super::disable_caveman_integration().expect("disable caveman"));
    let claude_path = home.path().join(".claude").join("CLAUDE.md");
    assert!(!fs::read_to_string(&claude_path)
        .expect("read claude")
        .contains("ai-switchboard:caveman"));

    super::super::enable_caveman_integration("scoped").expect("enable again");
    super::super::perform_full_cleanup();
    let codex_path = home.path().join(".codex").join("AGENTS.md");
    assert!(!fs::read_to_string(codex_path)
        .expect("read codex")
        .contains("ai-switchboard:caveman"));
}

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,apply,verify
fn apply_then_verify_claude_code_writes_expected_files() {
    let home = TestHome::new();
    // Seed an empty zshrc/zshenv so the shell-block writers have files to
    // edit and don't depend on the dev's real shell config layout.
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();
    fs::create_dir_all(home.path().join(".claude")).unwrap();
    fs::write(
        home.path().join(".claude").join("settings.json"),
        r#"{"hooks": {}}"#,
    )
    .unwrap();
    seed_installed_rtk();

    let result =
        super::super::apply_client_setup("claude_code").expect("apply_client_setup succeeds");
    assert!(result.applied);
    assert_eq!(result.client_id, "claude_code");

    // Hook script and settings.json hook entry must be present.
    let hook_path = home
        .path()
        .join(".claude")
        .join("hooks")
        .join("headroom-rtk-rewrite.sh");
    assert!(hook_path.exists(), "hook script written to disk");
    let hook_contents = fs::read_to_string(&hook_path).unwrap();
    assert!(
        hook_contents.starts_with("#!/usr/bin/env bash"),
        "hook has expected shebang"
    );

    let settings = read_settings_json(&home.path().join(".claude").join("settings.json"));
    assert_eq!(
        settings["env"]["ANTHROPIC_BASE_URL"].as_str(),
        Some("http://127.0.0.1:6767"),
        "claude settings.json points env at headroom proxy"
    );
    let pre_tool_use = &settings["hooks"]["PreToolUse"];
    assert!(
        pre_tool_use.is_array() && !pre_tool_use.as_array().unwrap().is_empty(),
        "PreToolUse hook entry exists, got: {settings}"
    );

    // Shell block in zshenv (or whichever profile the writer chose) should
    // export ANTHROPIC_BASE_URL pointing at the loopback proxy.
    let zshrc = fs::read_to_string(home.path().join(".zshrc")).unwrap();
    let zshenv = fs::read_to_string(home.path().join(".zshenv")).unwrap();
    let combined = format!("{zshrc}\n{zshenv}");
    assert!(
        combined.contains("ANTHROPIC_BASE_URL=http://127.0.0.1:6767"),
        "ANTHROPIC_BASE_URL exported from a managed shell block, got:\n{combined}"
    );

    // verify_client_setup should report all the configured checks.
    // Proxy reachability is reported via `proxy_reachable` only, so a
    // missing proxy in the test environment no longer flips `verified`.
    let verification =
        super::super::verify_client_setup("claude_code").expect("verify_client_setup succeeds");
    assert_eq!(verification.client_id, "claude_code");
    assert!(
        verification
            .checks
            .iter()
            .any(|c| c.contains("ANTHROPIC_BASE_URL")),
        "verification reports the env check, got: {:?}",
        verification.checks
    );
    assert!(
        verification
            .checks
            .iter()
            .any(|c| c.contains("RTK Claude hook")),
        "verification reports the hook check, got: {:?}",
        verification.checks
    );
}
