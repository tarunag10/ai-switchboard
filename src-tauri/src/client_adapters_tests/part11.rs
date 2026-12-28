use super::super::*;
use super::*;
use serde_json::json;

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,backup,rollback
fn managed_config_apply_preview_and_execute_promotes_windsurf_rollback_safely() {
    let home = TestHome::new();
    let windsurf_dir = test_windsurf_root(home.path()).join("User");
    fs::create_dir_all(&windsurf_dir).unwrap();
    let settings_json = windsurf_dir.join("settings.json");
    let original = serde_json::json!({
        "workbench.colorTheme": "Quiet Light",
        "assistant": { "defaultModel": "claude-3-5-sonnet" }
    });
    fs::write(
        &settings_json,
        serde_json::to_vec_pretty(&original).unwrap(),
    )
    .unwrap();

    let preview = super::super::preview_managed_config_apply("windsurf-routing")
        .expect("preview windsurf apply");
    assert_eq!(preview.record_id, "windsurf-routing");
    assert!(preview.target_path.ends_with(if cfg!(target_os = "linux") {
        ".config/Windsurf/User/settings.json"
    } else {
        "Application Support/Windsurf/User/settings.json"
    }));
    assert!(preview.current_state.contains("Quiet Light"));
    assert!(preview.proposed_state.contains("anthropic.baseUrl"));
    assert!(preview.rollback_preview.contains("Rollback Center"));

    let result = super::super::execute_managed_config_apply(
        "windsurf-routing",
        &preview.confirmation_phrase,
    )
    .expect("execute windsurf apply");
    assert!(result.changed);
    assert!(result.backup_path.is_some());
    assert!(super::super::windsurf_provider_config_matches().expect("verify windsurf"));

    let applied: serde_json::Value =
        serde_json::from_slice(&fs::read(&settings_json).unwrap()).unwrap();
    assert_eq!(applied["workbench.colorTheme"], "Quiet Light");
    assert_eq!(applied["assistant"]["defaultModel"], "claude-3-5-sonnet");
    assert_eq!(
        applied["anthropic.baseUrl"],
        super::super::HEADROOM_ANTHROPIC_BASE_URL
    );

    let rollback_preview = super::super::preview_managed_rollback("windsurf-routing")
        .expect("preview windsurf rollback");
    assert_eq!(rollback_preview.record_id, "windsurf-routing");
    assert_eq!(rollback_preview.marker, "ai-switchboard:windsurf");
    assert!(rollback_preview.backup_path.is_some());
    assert!(rollback_preview
        .proposed_action
        .contains("Restore the Windsurf settings"));

    let rollback = super::super::execute_managed_rollback(
        "windsurf-routing",
        result.backup_path.as_deref().expect("backup"),
        "Restore ai-switchboard:windsurf for Windsurf routing",
    )
    .expect("rollback applied windsurf config");
    assert_eq!(rollback.record_id, "windsurf-routing");
    let restored: serde_json::Value =
        serde_json::from_slice(&fs::read(&settings_json).unwrap()).unwrap();
    assert_eq!(restored, original);
}

#[test]
#[serial_test::serial]
fn managed_config_apply_rejects_wrong_confirmation_for_opencode() {
    let _home = TestHome::new();
    let err = super::super::execute_managed_config_apply("opencode-routing", "Apply OpenCode")
        .expect_err("wrong confirmation must be rejected");
    assert!(
        err.to_string().contains("confirmation phrase"),
        "unexpected error: {err:#}"
    );
}

#[test]
#[serial_test::serial]
fn managed_config_apply_rejects_opencode_drift_after_preview() {
    let home = TestHome::new();
    let opencode_dir = home.path().join(".config").join("opencode");
    fs::create_dir_all(&opencode_dir).unwrap();
    let config_json = opencode_dir.join("opencode.json");
    fs::write(&config_json, r#"{"provider":{},"theme":"system"}"#).unwrap();

    let preview =
        super::super::preview_managed_config_apply("opencode-routing").expect("preview apply");
    fs::write(&config_json, r#"{"provider":{},"theme":"midnight"}"#).unwrap();

    let err = super::super::execute_managed_config_apply(
        "opencode-routing",
        &preview.confirmation_phrase,
    )
    .expect_err("post-preview drift must be rejected");

    assert!(
        err.to_string().contains("confirmation phrase"),
        "unexpected error: {err:#}"
    );
    let current: serde_json::Value =
        serde_json::from_slice(&fs::read(&config_json).unwrap()).unwrap();
    assert_eq!(current["theme"], "midnight");
    assert!(current["provider"].as_object().unwrap().is_empty());
}

#[test]
#[serial_test::serial]
fn managed_rollback_rejects_backup_outside_opencode_config_directory() {
    let home = TestHome::new();
    let opencode_dir = home.path().join(".config").join("opencode");
    fs::create_dir_all(&opencode_dir).unwrap();
    fs::write(opencode_dir.join("opencode.json"), "{}").unwrap();
    super::super::apply_client_setup("opencode").expect("apply opencode");
    let wrong_backup = home.path().join("opencode.json.headroom-backup-wrong");
    fs::write(&wrong_backup, "{}").unwrap();

    let err = super::super::execute_managed_rollback(
        "opencode-routing",
        wrong_backup.to_str().unwrap(),
        "Restore ai-switchboard:opencode for OpenCode routing",
    )
    .expect_err("wrong backup must be rejected");

    assert!(
        err.to_string().contains("must live next to"),
        "unexpected error: {err:#}"
    );
}

#[test]
#[serial_test::serial]
fn managed_rollback_rejects_backup_outside_promoted_editor_config_directories() {
    let home = TestHome::new();

    let windsurf_dir = test_windsurf_root(home.path()).join("User");
    fs::create_dir_all(&windsurf_dir).unwrap();
    fs::write(windsurf_dir.join("settings.json"), "{}").unwrap();
    super::super::apply_client_setup("windsurf").expect("apply windsurf");
    let wrong_windsurf_backup = home.path().join("settings.json.headroom-backup-wrong");
    fs::write(&wrong_windsurf_backup, "{}").unwrap();

    let windsurf_err = super::super::execute_managed_rollback(
        "windsurf-routing",
        wrong_windsurf_backup.to_str().unwrap(),
        "Restore ai-switchboard:windsurf for Windsurf routing",
    )
    .expect_err("wrong Windsurf backup must be rejected");

    assert!(
        windsurf_err.to_string().contains("must live next to"),
        "unexpected error: {windsurf_err:#}"
    );

    let zed_dir = home.path().join(".config").join("zed");
    fs::create_dir_all(&zed_dir).unwrap();
    fs::write(zed_dir.join("settings.json"), "{}").unwrap();
    super::super::apply_client_setup("zed_ai").expect("apply zed");
    let wrong_zed_backup = home.path().join("settings.json.headroom-backup-wrong");
    fs::write(&wrong_zed_backup, "{}").unwrap();

    let zed_preview =
        super::super::preview_managed_rollback("zed-ai-routing").expect("preview zed rollback");
    assert!(zed_preview
        .evidence
        .contains(&"Allowlisted rollback execution row: zed-ai-routing.".to_string()));

    let zed_err = super::super::execute_managed_rollback(
        "zed-ai-routing",
        wrong_zed_backup.to_str().unwrap(),
        "Restore ai-switchboard:zed for Zed routing",
    )
    .expect_err("wrong Zed backup must be rejected");

    assert!(
        zed_err.to_string().contains("must live next to"),
        "unexpected error: {zed_err:#}"
    );
}

#[test]
#[serial_test::serial]
fn managed_rollback_rejects_missing_opencode_provider() {
    let home = TestHome::new();
    let opencode_dir = home.path().join(".config").join("opencode");
    fs::create_dir_all(&opencode_dir).unwrap();
    let config_json = opencode_dir.join("opencode.json");
    fs::write(&config_json, "{}").unwrap();
    super::super::apply_client_setup("opencode").expect("apply opencode");
    let preview = super::super::preview_managed_rollback("opencode-routing").expect("preview");
    let backup_path = preview.backup_path.expect("backup");
    fs::write(&config_json, "{}").unwrap();

    let err = super::super::execute_managed_rollback(
        "opencode-routing",
        &backup_path,
        "Restore ai-switchboard:opencode for OpenCode routing",
    )
    .expect_err("missing provider must be rejected");

    assert!(
        err.to_string().contains("marker is missing"),
        "unexpected error: {err:#}"
    );
}

#[test]
#[serial_test::serial]
fn apply_codex_emits_requires_openai_auth_for_chatgpt_users() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    let codex_dir = home.path().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    fs::write(
        codex_dir.join("auth.json"),
        "{\"auth_mode\":\"chatgpt\",\"tokens\":{\"account_id\":\"acct_123\"}}",
    )
    .unwrap();

    super::super::apply_client_setup("codex").expect("apply_client_setup succeeds");
    let toml = fs::read_to_string(codex_dir.join("config.toml")).unwrap();
    assert!(
        toml.contains("requires_openai_auth = true"),
        "ChatGPT-OAuth users need the flag for the account menu, got:\n{toml}"
    );
}

#[test]
#[serial_test::serial]
fn apply_codex_omits_requires_openai_auth_for_api_key_users() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    let codex_dir = home.path().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    fs::write(
        codex_dir.join("auth.json"),
        "{\"auth_mode\":\"apikey\",\"OPENAI_API_KEY\":\"sk-test\"}",
    )
    .unwrap();

    super::super::apply_client_setup("codex").expect("apply_client_setup succeeds");
    let toml = fs::read_to_string(codex_dir.join("config.toml")).unwrap();
    assert!(
        !toml.contains("requires_openai_auth"),
        "API-key users must not be forced into an OpenAI OAuth login (#406), got:\n{toml}"
    );
}

#[test]
#[serial_test::serial]
fn apply_codex_replaces_unmarked_legacy_headroom_provider_table() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    let codex_dir = home.path().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    fs::write(
        codex_dir.join("config.toml"),
        "model_provider = \"headroom\"\n\
model = \"gpt-5.5\"\n\n\
[model_providers.headroom]\n\
name = \"OpenAI via old Headroom proxy\"\n\
base_url = \"http://127.0.0.1:8787/v1\"\n\
supports_websockets = true\n\n\
[features]\n\
js_repl = false\n",
    )
    .unwrap();

    super::super::apply_client_setup("codex").expect("apply_client_setup repairs stale provider");
    let toml = fs::read_to_string(codex_dir.join("config.toml")).unwrap();
    let parsed: toml::Value = toml.parse().expect("repaired config parses");

    assert_eq!(
        toml.matches("[model_providers.headroom]").count(),
        1,
        "stale provider table should be replaced, got:\n{toml}"
    );
    assert!(
        !toml.contains("127.0.0.1:8787"),
        "stale proxy port should be removed, got:\n{toml}"
    );
    assert_eq!(
        parsed
            .get("model_providers")
            .and_then(|providers| providers.get("headroom"))
            .and_then(|headroom| headroom.get("base_url"))
            .and_then(|value| value.as_str()),
        Some(super::super::HEADROOM_OPENAI_BASE_URL),
        "managed provider should point at current Headroom proxy, got:\n{toml}"
    );
    assert_eq!(
        parsed
            .get("features")
            .and_then(|features| features.get("js_repl"))
            .and_then(|value| value.as_bool()),
        Some(false),
        "unrelated user tables should be preserved, got:\n{toml}"
    );
}

#[test]
#[serial_test::serial]
fn apply_codex_keeps_root_keys_at_root_scope_when_config_ends_in_a_table() {
    // Regression for the `invalid type: string "headroom", expected a
    // boolean in features` error: a config whose last table is `[features]`
    // (boolean-only values) used to absorb the appended root keys.
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    let codex_dir = home.path().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    let config_toml = codex_dir.join("config.toml");
    fs::write(
        &config_toml,
        "model = \"gpt-5.4\"\n\n[features]\njs_repl = false\n",
    )
    .unwrap();

    super::super::apply_client_setup("codex").expect("apply succeeds");

    let raw = fs::read_to_string(&config_toml).unwrap();
    let parsed: toml::Value = raw
        .parse()
        .unwrap_or_else(|e| panic!("valid toml: {e}\n{raw}"));

    assert_eq!(
        parsed.get("model_provider").and_then(|v| v.as_str()),
        Some("headroom"),
        "model_provider must resolve at root scope, got:\n{raw}"
    );
    assert!(
        parsed
            .get("features")
            .and_then(|f| f.get("model_provider"))
            .is_none(),
        "model_provider must not leak into [features], got:\n{raw}"
    );
    assert_eq!(
        parsed
            .get("model_providers")
            .and_then(|m| m.get("headroom"))
            .and_then(|h| h.get("base_url"))
            .and_then(|v| v.as_str()),
        Some(super::super::HEADROOM_OPENAI_BASE_URL),
        "provider table base_url points at the proxy, got:\n{raw}"
    );
    // The user's own content survives untouched.
    assert_eq!(
        parsed.get("model").and_then(|v| v.as_str()),
        Some("gpt-5.4"),
        "existing root key preserved, got:\n{raw}"
    );
    assert_eq!(
        parsed
            .get("features")
            .and_then(|f| f.get("js_repl"))
            .and_then(|v| v.as_bool()),
        Some(false),
        "existing [features] table preserved, got:\n{raw}"
    );
}

#[test]
#[serial_test::serial]
fn apply_codex_repairs_a_previously_corrupted_features_block() {
    // A machine upgraded mid-bug: the old single block sits at end-of-file,
    // its root keys absorbed into [features]. Re-applying must repair it so
    // the file parses and the keys resolve at root scope.
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    let codex_dir = home.path().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    let config_toml = codex_dir.join("config.toml");
    fs::write(
        &config_toml,
        "[features]\njs_repl = false\n\
             # >>> ai-switchboard:codex_cli >>>\n\
             model_provider = \"headroom\"\n\
             openai_base_url = \"http://127.0.0.1:6767/v1\"\n\n\
             [model_providers.headroom]\n\
             name = \"Headroom persistent proxy\"\n\
             base_url = \"http://127.0.0.1:6767/v1\"\n\
             supports_websockets = true\n\
             # <<< ai-switchboard:codex_cli <<<\n",
    )
    .unwrap();

    // The corrupted file is invalid against Codex's schema, but still parses
    // as TOML with the key wrongly nested under [features].
    let before: toml::Value = fs::read_to_string(&config_toml).unwrap().parse().unwrap();
    assert_eq!(
        before
            .get("features")
            .and_then(|f| f.get("model_provider"))
            .and_then(|v| v.as_str()),
        Some("headroom"),
        "precondition: corruption present"
    );

    super::super::apply_client_setup("codex").expect("re-apply repairs config");

    let after: toml::Value = fs::read_to_string(&config_toml).unwrap().parse().unwrap();
    assert_eq!(
        after.get("model_provider").and_then(|v| v.as_str()),
        Some("headroom")
    );
    assert!(after
        .get("features")
        .and_then(|f| f.get("model_provider"))
        .is_none());
}
