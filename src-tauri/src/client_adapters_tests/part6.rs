use super::super::*;
use super::*;
use serde_json::json;

#[test]
#[serial_test::serial]
// lifecycle-intent: rollback
fn gemini_managed_rollback_removes_shell_and_sidecar_blocks() {
    let home = TestHome::new();
    let sidecar = home.path().join(".gemini").join(SWITCHBOARD_ROUTING_FILE);
    fs::create_dir_all(sidecar.parent().unwrap()).expect("create gemini dir");
    fs::write(&sidecar, "# user note\nkeep this\n").expect("seed sidecar");

    super::super::apply_client_setup("gemini_cli").expect("apply gemini setup");

    let preview =
        super::super::preview_managed_rollback("gemini-routing").expect("preview gemini rollback");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.backup_path.is_none());
    assert!(preview.backup_exists);
    assert!(preview.marker_present);
    assert_eq!(
        preview.confirmation_phrase,
        "Restore ai-switchboard:gemini_cli for Gemini CLI routing"
    );

    let result = super::super::execute_managed_rollback(
        "gemini-routing",
        "",
        "Restore ai-switchboard:gemini_cli for Gemini CLI routing",
    )
    .expect("execute gemini rollback");
    assert_eq!(
        result.restored_from,
        "Switchboard-owned Gemini shell and sidecar blocks removed."
    );

    let content = fs::read_to_string(&sidecar).expect("read cleaned sidecar");
    assert_eq!(content, "# user note\nkeep this\n");
    let shell_content = fs::read_to_string(home.path().join(".zprofile")).expect("read shell");
    assert!(!shell_content.contains("GOOGLE_GEMINI_BASE_URL"));
}

#[test]
#[serial_test::serial]
fn sidecar_managed_rollback_removes_existing_cursor_sidecar_block_only() {
    let home = TestHome::new();
    let sidecar = test_cursor_root(home.path()).join(SWITCHBOARD_ROUTING_FILE);
    fs::create_dir_all(sidecar.parent().unwrap()).expect("create cursor dir");
    fs::write(&sidecar, "# cursor user note\nkeep this\n").expect("seed sidecar");

    super::super::configure_planned_switchboard_sidecar("cursor").expect("seed cursor sidecar");

    let preview =
        super::super::preview_managed_rollback("cursor-routing").expect("preview cursor rollback");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.backup_path.is_none());
    assert!(preview.backup_exists);
    assert!(preview.marker_present);
    assert_eq!(
        preview.confirmation_phrase,
        "Restore ai-switchboard:cursor for Cursor routing"
    );
    assert!(preview.proposed_action.contains("Cursor sidecar block"));
    assert!(preview
        .evidence
        .join(" ")
        .contains("Current sidecar must still contain"));

    let result = super::super::execute_managed_rollback(
        "cursor-routing",
        "",
        "Restore ai-switchboard:cursor for Cursor routing",
    )
    .expect("execute cursor rollback");
    assert_eq!(
        result.restored_from,
        "Switchboard-owned cursor sidecar block removed."
    );
    let safety_backup = result
        .safety_backup_path
        .as_ref()
        .expect("sidecar rollback reports safety backup");
    assert!(
        safety_backup.contains(".headroom-backup-"),
        "unexpected safety backup path: {safety_backup}"
    );
    assert!(std::path::Path::new(safety_backup).exists());
    assert!(result
        .verification
        .join(" ")
        .contains("fresh sidecar safety backup"));
    assert!(result
        .verification
        .join(" ")
        .contains("Relaunch-survival evidence"));

    let content = fs::read_to_string(&sidecar).expect("read cleaned sidecar");
    assert_eq!(content, "# cursor user note\nkeep this\n");
    assert!(!super::super::planned_switchboard_sidecar_matches("cursor")
        .expect("check cleaned cursor sidecar"));
}

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,backup,apply,verify,rollback,off
fn amazon_q_sidecar_lifecycle_applies_repairs_rolls_back_and_disables() {
    let home = TestHome::new();
    let sidecar = home
        .path()
        .join(".aws")
        .join("amazonq")
        .join(SWITCHBOARD_ROUTING_FILE);
    fs::create_dir_all(sidecar.parent().unwrap()).expect("create amazon q dir");
    fs::write(&sidecar, "# amazon q user note\nkeep this\n").expect("seed sidecar");

    let result = super::super::apply_client_setup("amazon_q").expect("apply amazon q setup");
    assert!(result.applied);
    assert!(!result.already_configured);
    assert_eq!(result.changed_files, vec![sidecar.display().to_string()]);
    assert_eq!(result.backup_files.len(), 1);
    assert!(result.verification.verified);
    assert!(result.summary.contains("Amazon Q Developer CLI"));

    let content = fs::read_to_string(&sidecar).expect("read amazon q sidecar");
    assert!(content.contains("# amazon q user note\nkeep this"));
    assert!(content.contains("# >>> ai-switchboard:amazon_q >>>"));
    assert!(content.contains(super::super::HEADROOM_OPENAI_BASE_URL));
    assert!(content.contains("Amazon Q Developer CLI routing-intent sidecar"));

    let connectors = list_client_connectors(&[ClientStatus {
        id: "amazon_q".into(),
        name: "Amazon Q Developer CLI".into(),
        installed: true,
        configured: false,
        health: ClientHealth::Attention,
        notes: vec![format!(
            "Amazon Q config surface: {}",
            sidecar.parent().unwrap().display()
        )],
    }])
    .expect("list connectors");
    let amazon_q = connectors
        .iter()
        .find(|connector| connector.client_id == "amazon_q")
        .expect("amazon q connector");
    assert_eq!(
        amazon_q.support_status,
        ClientConnectorSupportStatus::Managed
    );
    assert!(amazon_q.enabled);
    assert!(amazon_q.verified);
    assert!(amazon_q.config_creation_steps.is_empty());
    assert!(amazon_q.automation_path.is_empty());

    let drifted = content.replace(super::super::HEADROOM_OPENAI_BASE_URL, "http://127.0.0.1:1");
    fs::write(&sidecar, drifted).expect("drift amazon q sidecar");
    let verification =
        super::super::verify_client_setup("amazon_q").expect("verify drifted amazon q setup");
    assert!(!verification.verified);
    assert!(verification
        .failures
        .join(" ")
        .contains("Switchboard-managed Amazon Q Developer CLI sidecar was not found"));

    let repaired = super::super::apply_client_setup("amazon_q").expect("repair amazon q setup");
    assert!(repaired.verification.verified);
    assert!(fs::read_to_string(&sidecar)
        .expect("read repaired amazon q sidecar")
        .contains(super::super::HEADROOM_OPENAI_BASE_URL));

    let preview = super::super::preview_managed_rollback("amazon-q-routing")
        .expect("preview amazon q rollback");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.marker_present);
    assert_eq!(
        preview.confirmation_phrase,
        "Restore ai-switchboard:amazon_q for Amazon Q Developer CLI routing"
    );

    let rollback = super::super::execute_managed_rollback(
        "amazon-q-routing",
        "",
        "Restore ai-switchboard:amazon_q for Amazon Q Developer CLI routing",
    )
    .expect("execute amazon q rollback");
    assert_eq!(
        rollback.restored_from,
        "Switchboard-owned amazon_q sidecar block removed."
    );
    assert_eq!(
        fs::read_to_string(&sidecar).expect("read rolled back amazon q sidecar"),
        "# amazon q user note\nkeep this\n"
    );

    super::super::apply_client_setup("amazon_q").expect("reapply amazon q setup");
    super::super::disable_client_setup("amazon_q").expect("disable amazon q setup");
    assert_eq!(
        fs::read_to_string(&sidecar).expect("read disabled amazon q sidecar"),
        "# amazon q user note\nkeep this\n"
    );
    let verification =
        super::super::verify_client_setup("amazon_q").expect("verify disabled amazon q setup");
    assert!(!verification.verified);
}

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,backup,apply,verify,rollback,off
fn aider_sidecar_lifecycle_applies_repairs_rolls_back_and_disables() {
    let home = TestHome::new();
    let config = home.path().join(".aider.conf.yml");
    let sidecar = home
        .path()
        .join(".config")
        .join("aider")
        .join(SWITCHBOARD_ROUTING_FILE);
    fs::create_dir_all(sidecar.parent().unwrap()).expect("create aider dir");
    fs::write(&config, "model: gpt-4o\n# user aider settings\n").expect("seed aider config");
    fs::write(&sidecar, "# aider user note\nkeep this\n").expect("seed sidecar");

    let prev_aider = std::env::var_os("AIDER_CONFIG_PATH");
    std::env::set_var("AIDER_CONFIG_PATH", &config);

    let result = super::super::apply_client_setup("aider").expect("apply aider setup");
    assert!(result.applied);
    assert!(!result.already_configured);
    assert_eq!(result.changed_files.len(), 2);
    assert!(result
        .changed_files
        .iter()
        .any(|path| path == &config.display().to_string()));
    assert!(result
        .changed_files
        .iter()
        .any(|path| path == &sidecar.display().to_string()));
    assert_eq!(result.backup_files.len(), 2);
    assert!(result.verification.verified);
    assert!(result.summary.contains("Aider"));

    let config_content = fs::read_to_string(&config).expect("read aider config");
    assert!(config_content.contains(crate::aider_provider_configs::AIDER_OPENAI_API_BASE_KEY));
    assert!(config_content.contains(super::super::HEADROOM_OPENAI_BASE_URL));
    assert!(
        crate::aider_provider_configs::aider_provider_config_matches()
            .expect("verify aider provider")
    );

    let content = fs::read_to_string(&sidecar).expect("read aider sidecar");
    assert!(content.contains("# aider user note\nkeep this"));
    assert!(content.contains("# >>> ai-switchboard:aider >>>"));
    assert!(content.contains(super::super::HEADROOM_OPENAI_BASE_URL));
    assert!(content.contains("Aider routing-intent sidecar"));

    let connectors = list_client_connectors(&[ClientStatus {
        id: "aider".into(),
        name: "Aider".into(),
        installed: true,
        configured: false,
        health: ClientHealth::Attention,
        notes: vec![format!(
            "Aider config surface: {}",
            sidecar.parent().unwrap().display()
        )],
    }])
    .expect("list connectors");
    let aider = connectors
        .iter()
        .find(|connector| connector.client_id == "aider")
        .expect("aider connector");
    assert_eq!(aider.support_status, ClientConnectorSupportStatus::Managed);
    assert!(aider.enabled);
    assert!(aider.verified);
    assert!(aider.config_creation_steps.is_empty());
    assert!(aider.automation_path.is_empty());

    let drifted = content.replace(super::super::HEADROOM_OPENAI_BASE_URL, "http://127.0.0.1:1");
    fs::write(&sidecar, drifted).expect("drift aider sidecar");
    let verification =
        super::super::verify_client_setup("aider").expect("verify drifted aider setup");
    assert!(!verification.verified);
    assert!(verification
        .failures
        .join(" ")
        .contains("Switchboard-managed Aider sidecar was not found"));

    let repaired = super::super::apply_client_setup("aider").expect("repair aider setup");
    assert!(repaired.verification.verified);
    assert!(fs::read_to_string(&sidecar)
        .expect("read repaired aider sidecar")
        .contains(super::super::HEADROOM_OPENAI_BASE_URL));

    let preview =
        super::super::preview_managed_rollback("aider-routing").expect("preview aider rollback");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.marker_present);
    assert_eq!(
        preview.confirmation_phrase,
        "Restore ai-switchboard:aider for Aider routing"
    );

    let rollback = super::super::execute_managed_rollback(
        "aider-routing",
        "",
        "Restore ai-switchboard:aider for Aider routing",
    )
    .expect("execute aider rollback");
    assert_eq!(
        rollback.restored_from,
        "Switchboard-owned aider sidecar block removed."
    );
    assert_eq!(
        fs::read_to_string(&sidecar).expect("read rolled back aider sidecar"),
        "# aider user note\nkeep this\n"
    );

    let provider_preview = super::super::preview_managed_config_apply("aider-provider-routing")
        .expect("preview aider provider apply");
    assert_eq!(
        provider_preview.status,
        ManagedRollbackExecutionStatus::Ready
    );
    assert!(provider_preview
        .confirmation_phrase
        .starts_with("Apply ai-switchboard:aider-provider to"));

    let provider_rollback = super::super::preview_managed_rollback("aider-provider-routing")
        .expect("preview aider provider rollback");
    assert_eq!(
        provider_rollback.status,
        ManagedRollbackExecutionStatus::Ready
    );
    assert_eq!(
        provider_rollback.confirmation_phrase,
        "Restore ai-switchboard:aider-provider for Aider provider routing"
    );

    super::super::apply_client_setup("aider").expect("reapply aider setup");
    super::super::disable_client_setup("aider").expect("disable aider setup");
    assert_eq!(
        fs::read_to_string(&sidecar).expect("read disabled aider sidecar"),
        "# aider user note\nkeep this\n"
    );
    assert!(
        !crate::aider_provider_configs::aider_provider_config_matches()
            .expect("aider provider removed")
    );
    let verification =
        super::super::verify_client_setup("aider").expect("verify disabled aider setup");
    assert!(!verification.verified);

    match prev_aider {
        Some(value) => std::env::set_var("AIDER_CONFIG_PATH", value),
        None => std::env::remove_var("AIDER_CONFIG_PATH"),
    }
}
