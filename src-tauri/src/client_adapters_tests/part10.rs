use super::super::*;
use super::*;
use serde_json::json;

#[test]
#[serial_test::serial]
// lifecycle-intent: backup,rollback
fn managed_rollback_preview_and_execute_restores_codex_backup() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();
    let codex_dir = home.path().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    let config_toml = codex_dir.join("config.toml");
    let original = "model = \"gpt-5\"\n[profiles.default]\napproval_policy = \"never\"\n";
    fs::write(&config_toml, original).unwrap();

    super::super::apply_client_setup("codex").expect("apply codex");
    let preview =
        super::super::preview_managed_rollback("codex-routing").expect("preview rollback");

    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.marker_present);
    assert!(preview.backup_exists);
    assert_eq!(
        preview.confirmation_phrase,
        "Restore ai-switchboard:codex_cli for Codex routing"
    );
    let backup_path = preview.backup_path.expect("backup path");

    let result = super::super::execute_managed_rollback(
        "codex-routing",
        &backup_path,
        "Restore ai-switchboard:codex_cli for Codex routing",
    )
    .expect("execute rollback");

    assert_eq!(result.record_id, "codex-routing");
    assert_eq!(result.restored_from, backup_path);
    assert!(
        result.safety_backup_path.is_some(),
        "fresh safety backup is created before restore"
    );
    assert_eq!(fs::read_to_string(&config_toml).unwrap(), original);
}

#[test]
#[serial_test::serial]
fn managed_rollback_rejects_backup_outside_codex_config_directory() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();
    let codex_dir = home.path().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    fs::write(codex_dir.join("config.toml"), "model = \"gpt-5\"\n").unwrap();
    super::super::apply_client_setup("codex").expect("apply codex");
    let wrong_backup = home.path().join("config.toml.headroom-backup-wrong");
    fs::write(&wrong_backup, "model = \"gpt-4\"\n").unwrap();

    let err = super::super::execute_managed_rollback(
        "codex-routing",
        wrong_backup.to_str().unwrap(),
        "Restore ai-switchboard:codex_cli for Codex routing",
    )
    .expect_err("wrong backup must be rejected");

    assert!(
        err.to_string().contains("must live next to"),
        "unexpected error: {err:#}"
    );
}

#[test]
#[serial_test::serial]
fn managed_rollback_rejects_missing_codex_marker() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();
    let codex_dir = home.path().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    let config_toml = codex_dir.join("config.toml");
    fs::write(&config_toml, "model = \"gpt-5\"\n").unwrap();
    super::super::apply_client_setup("codex").expect("apply codex");
    let preview = super::super::preview_managed_rollback("codex-routing").expect("preview");
    let backup_path = preview.backup_path.expect("backup");
    fs::write(&config_toml, "model = \"gpt-5\"\n").unwrap();

    let err = super::super::execute_managed_rollback(
        "codex-routing",
        &backup_path,
        "Restore ai-switchboard:codex_cli for Codex routing",
    )
    .expect_err("missing marker must be rejected");

    assert!(
        err.to_string().contains("marker is missing"),
        "unexpected error: {err:#}"
    );
}

#[test]
#[serial_test::serial]
// lifecycle-intent: rollback
fn managed_rollback_preview_and_execute_restores_opencode_backup() {
    let home = TestHome::new();
    let opencode_dir = home.path().join(".config").join("opencode");
    fs::create_dir_all(&opencode_dir).unwrap();
    let config_json = opencode_dir.join("opencode.json");
    let original = serde_json::json!({
        "provider": {
            "openai": {
                "npm": "@ai-sdk/openai",
                "name": "OpenAI",
                "options": {
                    "baseURL": "https://api.openai.com/v1"
                }
            }
        },
        "theme": "system"
    });
    fs::write(
        &config_json,
        serde_json::to_vec_pretty(&original).expect("serialize original opencode"),
    )
    .unwrap();

    super::super::apply_client_setup("opencode").expect("apply opencode");
    let preview =
        super::super::preview_managed_rollback("opencode-routing").expect("preview rollback");

    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.marker_present);
    assert!(preview.backup_exists);
    assert!(preview
        .evidence
        .join(" ")
        .contains("Relaunch-survival evidence"));
    assert_eq!(
        preview.confirmation_phrase,
        "Restore ai-switchboard:opencode for OpenCode routing"
    );
    let backup_path = preview.backup_path.expect("backup path");

    let result = super::super::execute_managed_rollback(
        "opencode-routing",
        &backup_path,
        "Restore ai-switchboard:opencode for OpenCode routing",
    )
    .expect("execute rollback");

    assert_eq!(result.record_id, "opencode-routing");
    assert_eq!(result.restored_from, backup_path);
    assert!(
        result.safety_backup_path.is_some(),
        "fresh safety backup is created before restore"
    );
    assert!(result
        .verification
        .join(" ")
        .contains("Relaunch-survival evidence"));
    let restored: serde_json::Value =
        serde_json::from_slice(&fs::read(&config_json).unwrap()).unwrap();
    assert_eq!(restored, original);
}

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,backup
fn managed_config_apply_preview_and_execute_promotes_opencode_safely() {
    let home = TestHome::new();
    let opencode_dir = home.path().join(".config").join("opencode");
    fs::create_dir_all(&opencode_dir).unwrap();
    let config_json = opencode_dir.join("opencode.json");
    let original = serde_json::json!({
        "provider": {
            "openai": {
                "name": "OpenAI",
                "options": {
                    "baseURL": "https://api.openai.com/v1"
                }
            }
        },
        "theme": "system"
    });
    fs::write(
        &config_json,
        serde_json::to_vec_pretty(&original).expect("serialize original opencode"),
    )
    .unwrap();

    let preview =
        super::super::preview_managed_config_apply("opencode-routing").expect("preview apply");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.confirmation_phrase.starts_with(&format!(
        "Apply ai-switchboard:opencode to {} after reviewing ",
        config_json.display()
    )));
    assert!(preview.current_state.contains("OpenAI"));
    assert!(preview.proposed_state.contains("AI Switchboard"));
    assert!(preview.proposed_state.contains("\"theme\": \"system\""));
    assert!(preview.rollback_preview.contains("Rollback Center"));

    let result = super::super::execute_managed_config_apply(
        "opencode-routing",
        &preview.confirmation_phrase,
    )
    .expect("execute apply");
    assert!(result.changed);
    assert!(result.backup_path.is_some());
    assert!(result
        .verification
        .join(" ")
        .contains("provider.headroom matches"));
    assert!(super::super::opencode_provider_config_matches().expect("verify opencode"));

    let applied: serde_json::Value =
        serde_json::from_slice(&fs::read(&config_json).unwrap()).unwrap();
    assert_eq!(applied["theme"], "system");
    assert_eq!(
        applied["provider"]["openai"],
        original["provider"]["openai"]
    );
    assert_eq!(
        applied["provider"]["headroom"]["options"]["baseURL"],
        super::super::HEADROOM_OPENAI_BASE_URL
    );

    let rollback = super::super::execute_managed_rollback(
        "opencode-routing",
        result.backup_path.as_deref().expect("backup"),
        "Restore ai-switchboard:opencode for OpenCode routing",
    )
    .expect("rollback applied config");
    assert_eq!(rollback.record_id, "opencode-routing");
    let restored: serde_json::Value =
        serde_json::from_slice(&fs::read(&config_json).unwrap()).unwrap();
    assert_eq!(restored, original);
}

#[test]
#[serial_test::serial]
fn cursor_sidecar_apply_is_profile_aware_and_preserves_user_owned_files() {
    let home = TestHome::new();
    let cursor_root = test_cursor_root(home.path());
    let profile_settings = cursor_root
        .join("User")
        .join("profiles")
        .join("work")
        .join("settings.json");
    fs::create_dir_all(profile_settings.parent().unwrap()).unwrap();
    let profile_contents = r#"{"cursor.model":"user-selected","token":"must-not-read"}"#;
    fs::write(&profile_settings, profile_contents).unwrap();

    let status = super::super::detect_cursor_client();
    assert!(status.installed);
    assert!(status
        .notes
        .iter()
        .any(|note| note.contains("User/profiles/work/settings.json")));
    assert_eq!(
        fs::read_to_string(&profile_settings).unwrap(),
        profile_contents
    );

    let sidecar = cursor_root.join(super::super::SWITCHBOARD_ROUTING_FILE);
    fs::write(&sidecar, "# user-owned cursor note\nkeep this\n").unwrap();
    let preview =
        super::super::preview_managed_config_apply(super::super::CURSOR_SIDECAR_APPLY_RECORD_ID)
            .expect("preview Cursor sidecar apply");
    assert_eq!(
        preview.record_id,
        super::super::CURSOR_SIDECAR_APPLY_RECORD_ID
    );
    assert_eq!(preview.target_path, sidecar.display().to_string());
    assert!(preview.current_state.contains("user-owned cursor note"));
    assert!(preview.proposed_state.contains("ai-switchboard:cursor"));
    assert!(!preview.proposed_state.contains("user-selected"));
    assert!(preview.confirmation_phrase.contains("after reviewing"));
    assert_eq!(
        fs::read_to_string(&sidecar).unwrap(),
        "# user-owned cursor note\nkeep this\n"
    );

    let result = super::super::execute_managed_config_apply(
        super::super::CURSOR_SIDECAR_APPLY_RECORD_ID,
        &preview.confirmation_phrase,
    )
    .expect("apply Cursor sidecar");
    assert!(result.changed);
    assert!(result.backup_path.is_some());
    assert!(super::super::planned_switchboard_sidecar_matches("cursor").unwrap());
    assert_eq!(
        fs::read_to_string(&profile_settings).unwrap(),
        profile_contents
    );

    let rollback = super::super::execute_managed_rollback(
        "cursor-routing",
        "",
        "Restore ai-switchboard:cursor for Cursor routing",
    )
    .expect("remove only Cursor sidecar block");
    assert!(rollback.safety_backup_path.is_some());
    assert_eq!(
        fs::read_to_string(&sidecar).unwrap(),
        "# user-owned cursor note\nkeep this\n"
    );
    assert_eq!(
        fs::read_to_string(&profile_settings).unwrap(),
        profile_contents
    );
}

#[test]
#[serial_test::serial]
fn cursor_sidecar_apply_rejects_stale_or_wrong_confirmation() {
    let home = TestHome::new();
    let sidecar = test_cursor_root(home.path()).join(super::super::SWITCHBOARD_ROUTING_FILE);
    fs::create_dir_all(sidecar.parent().unwrap()).unwrap();
    fs::write(&sidecar, "first\n").unwrap();
    let preview =
        super::super::preview_managed_config_apply(super::super::CURSOR_SIDECAR_APPLY_RECORD_ID)
            .expect("preview Cursor sidecar");
    fs::write(&sidecar, "changed outside Switchboard\n").unwrap();

    let err = super::super::execute_managed_config_apply(
        super::super::CURSOR_SIDECAR_APPLY_RECORD_ID,
        &preview.confirmation_phrase,
    )
    .expect_err("stale confirmation must be rejected");
    assert!(err.to_string().contains("confirmation phrase"));
    assert_eq!(
        fs::read_to_string(&sidecar).unwrap(),
        "changed outside Switchboard\n"
    );
}

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,backup,rollback
fn managed_config_apply_preview_and_execute_promotes_zed_rollback_safely() {
    let home = TestHome::new();
    let zed_dir = home.path().join(".config").join("zed");
    fs::create_dir_all(&zed_dir).unwrap();
    let settings_json = zed_dir.join("settings.json");
    let original = serde_json::json!({
        "theme": "One Dark",
        "assistant": { "default_model": "claude-3-5-sonnet" }
    });
    fs::write(
        &settings_json,
        serde_json::to_vec_pretty(&original).unwrap(),
    )
    .unwrap();

    let preview =
        super::super::preview_managed_config_apply("zed-ai-routing").expect("preview zed apply");
    assert_eq!(preview.record_id, "zed-ai-routing");
    assert!(preview.target_path.ends_with(".config/zed/settings.json"));
    assert!(preview.current_state.contains("One Dark"));
    assert!(preview.proposed_state.contains("anthropic.baseUrl"));
    assert!(preview.rollback_preview.contains("Rollback Center"));

    let result =
        super::super::execute_managed_config_apply("zed-ai-routing", &preview.confirmation_phrase)
            .expect("execute zed apply");
    assert!(result.changed);
    assert!(result.backup_path.is_some());
    assert!(super::super::zed_provider_config_matches().expect("verify zed"));

    let applied: serde_json::Value =
        serde_json::from_slice(&fs::read(&settings_json).unwrap()).unwrap();
    assert_eq!(applied["theme"], "One Dark");
    assert_eq!(applied["assistant"]["default_model"], "claude-3-5-sonnet");
    assert_eq!(
        applied["anthropic.baseUrl"],
        super::super::HEADROOM_ANTHROPIC_BASE_URL
    );

    let rollback_preview =
        super::super::preview_managed_rollback("zed-ai-routing").expect("preview zed rollback");
    assert_eq!(rollback_preview.record_id, "zed-ai-routing");
    assert_eq!(rollback_preview.marker, "ai-switchboard:zed");
    assert!(rollback_preview.backup_path.is_some());
    assert!(rollback_preview
        .proposed_action
        .contains("Restore the Zed settings"));

    let rollback = super::super::execute_managed_rollback(
        "zed-ai-routing",
        result.backup_path.as_deref().expect("backup"),
        "Restore ai-switchboard:zed for Zed routing",
    )
    .expect("rollback applied zed config");
    assert_eq!(rollback.record_id, "zed-ai-routing");
    let restored: serde_json::Value =
        serde_json::from_slice(&fs::read(&settings_json).unwrap()).unwrap();
    assert_eq!(restored, original);
}
