use super::super::*;
use super::*;
use serde_json::json;

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,backup,apply,verify,rollback,off
fn continue_sidecar_lifecycle_applies_repairs_rolls_back_and_disables() {
    let home = TestHome::new();
    let continue_dir = home.path().join(".continue");
    let sidecar = continue_dir.join(SWITCHBOARD_ROUTING_FILE);
    let config = continue_dir.join("config.yaml");
    fs::create_dir_all(&continue_dir).expect("create continue dir");
    fs::write(
        &config,
        "name: User Config\nversion: 1.0.0\nschema: v1\nmodels: []\n",
    )
    .expect("seed continue config");
    fs::write(&sidecar, "# continue user note\nkeep this\n").expect("seed sidecar");

    let result = super::super::apply_client_setup("continue").expect("apply continue setup");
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
    assert!(result.summary.contains("Continue"));

    let config_content = fs::read_to_string(&config).expect("read continue config");
    assert!(config_content.contains("AI Switchboard"));
    assert!(config_content.contains(super::super::HEADROOM_OPENAI_BASE_URL));
    assert!(
        crate::continue_provider_configs::continue_provider_config_matches()
            .expect("verify continue provider")
    );

    let content = fs::read_to_string(&sidecar).expect("read continue sidecar");
    assert!(content.contains("# continue user note\nkeep this"));
    assert!(content.contains("# >>> ai-switchboard:continue >>>"));
    assert!(content.contains(super::super::HEADROOM_OPENAI_BASE_URL));
    assert!(content.contains("Continue routing-intent sidecar"));

    let connectors = list_client_connectors(&[ClientStatus {
        id: "continue".into(),
        name: "Continue".into(),
        installed: true,
        configured: false,
        health: ClientHealth::Attention,
        notes: vec![format!(
            "Continue config folder: {}",
            sidecar.parent().unwrap().display()
        )],
    }])
    .expect("list connectors");
    let continue_connector = connectors
        .iter()
        .find(|connector| connector.client_id == "continue")
        .expect("continue connector");
    assert_eq!(
        continue_connector.support_status,
        ClientConnectorSupportStatus::Managed
    );
    assert!(continue_connector.enabled);
    assert!(continue_connector.verified);
    assert!(continue_connector.config_creation_steps.is_empty());
    assert!(continue_connector.automation_path.is_empty());

    let drifted = content.replace(super::super::HEADROOM_OPENAI_BASE_URL, "http://127.0.0.1:1");
    fs::write(&sidecar, drifted).expect("drift continue sidecar");
    let verification =
        super::super::verify_client_setup("continue").expect("verify drifted continue setup");
    assert!(!verification.verified);
    assert!(verification
        .failures
        .join(" ")
        .contains("Switchboard-managed Continue sidecar was not found"));

    let repaired = super::super::apply_client_setup("continue").expect("repair continue setup");
    assert!(repaired.verification.verified);
    assert!(fs::read_to_string(&sidecar)
        .expect("read repaired continue sidecar")
        .contains(super::super::HEADROOM_OPENAI_BASE_URL));

    let preview = super::super::preview_managed_rollback("continue-routing")
        .expect("preview continue rollback");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.marker_present);
    assert_eq!(
        preview.confirmation_phrase,
        "Restore ai-switchboard:continue for Continue routing"
    );

    let rollback = super::super::execute_managed_rollback(
        "continue-routing",
        "",
        "Restore ai-switchboard:continue for Continue routing",
    )
    .expect("execute continue rollback");
    assert_eq!(
        rollback.restored_from,
        "Switchboard-owned continue sidecar block removed."
    );
    assert_eq!(
        fs::read_to_string(&sidecar).expect("read rolled back continue sidecar"),
        "# continue user note\nkeep this\n"
    );

    super::super::apply_client_setup("continue").expect("reapply continue setup");

    let provider_preview = super::super::preview_managed_config_apply("continue-provider-routing")
        .expect("preview continue provider apply");
    assert_eq!(
        provider_preview.status,
        ManagedRollbackExecutionStatus::Ready
    );
    assert!(provider_preview
        .confirmation_phrase
        .starts_with("Apply ai-switchboard:continue-provider to"));

    let provider_rollback = super::super::preview_managed_rollback("continue-provider-routing")
        .expect("preview continue provider rollback");
    assert_eq!(
        provider_rollback.status,
        ManagedRollbackExecutionStatus::Ready
    );
    assert_eq!(
        provider_rollback.confirmation_phrase,
        "Restore ai-switchboard:continue-provider for Continue provider routing"
    );

    super::super::disable_client_setup("continue").expect("disable continue setup");
    assert_eq!(
        fs::read_to_string(&sidecar).expect("read disabled continue sidecar"),
        "# continue user note\nkeep this\n"
    );
    assert!(
        !crate::continue_provider_configs::continue_provider_config_matches()
            .expect("continue provider removed")
    );
    let verification =
        super::super::verify_client_setup("continue").expect("verify disabled continue setup");
    assert!(!verification.verified);
}

#[test]
#[serial_test::serial]
// lifecycle-intent: apply,verify,off
fn goose_native_provider_and_mcp_bridge_lifecycle_preserves_user_state() {
    let home = TestHome::new();
    let config = home
        .path()
        .join("Library")
        .join("Application Support")
        .join("Block")
        .join("goose")
        .join("config.yaml");
    fs::create_dir_all(config.parent().unwrap()).expect("create goose config dir");
    fs::write(
            &config,
            "active_provider: openai\nproviders:\n  openai:\n    enabled: true\n    model: gpt-4o\n    configured: true\nkeep: true\n",
        )
        .expect("seed goose config");

    let sidecar = planned_sidecar_routing_path("goose").expect("goose sidecar path");
    fs::create_dir_all(sidecar.parent().unwrap()).expect("create goose dir");
    fs::write(&sidecar, "# goose user note\nkeep this\n").expect("seed sidecar");

    let result = super::super::apply_client_setup("goose").expect("apply goose setup");
    assert!(result.applied);
    assert!(!result.already_configured);
    assert!(result.changed_files.contains(&config.display().to_string()));
    assert!(result
        .changed_files
        .contains(&sidecar.display().to_string()));
    assert_eq!(result.backup_files.len(), 2);
    assert!(result.verification.verified);
    assert!(result.summary.contains("Repo Memory MCP bridge"));
    assert!(result
        .summary
        .contains("credentials and account state remain manual"));
    assert!(result
        .next_steps
        .iter()
        .any(|step| step.contains("allowlisted provider endpoint fields")));

    let content = fs::read_to_string(&sidecar).expect("read goose sidecar");
    assert!(content.contains("# goose user note\nkeep this"));
    assert!(content.contains("# >>> ai-switchboard:goose >>>"));
    assert!(content.contains(super::super::HEADROOM_OPENAI_BASE_URL));
    assert!(content.contains("Repo Memory MCP bridge marker"));
    assert!(content.contains("allowlisted native endpoint routing"));
    assert!(content.contains(
        "account state, secrets, provider credentials, and model selection remain manual"
    ));

    let config_content = fs::read_to_string(&config).expect("read configured goose config");
    assert!(config_content.contains("active_provider: openai"));
    assert!(config_content.contains("model: gpt-4o"));
    assert!(config_content.contains("keep: true"));
    assert!(config_content.contains(super::super::HEADROOM_OPENAI_BASE_URL));
    assert!(config_content.contains("OPENAI_BASE_PATH: v1/chat/completions"));

    let preview =
        super::super::preview_managed_rollback("goose-routing").expect("preview goose rollback");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.marker_present);
    assert_eq!(
        preview.confirmation_phrase,
        "Restore ai-switchboard:goose for Goose MCP bridge"
    );

    let rollback = super::super::execute_managed_rollback(
        "goose-routing",
        "",
        "Restore ai-switchboard:goose for Goose MCP bridge",
    )
    .expect("execute goose rollback");
    assert_eq!(
        rollback.restored_from,
        "Switchboard-owned goose sidecar block removed."
    );
    assert_eq!(
        fs::read_to_string(&sidecar).expect("read rolled back goose sidecar"),
        "# goose user note\nkeep this\n"
    );

    super::super::apply_client_setup("goose").expect("reapply goose setup");
    super::super::disable_client_setup("goose").expect("disable goose setup");
    assert_eq!(
        fs::read_to_string(&sidecar).expect("read disabled goose sidecar"),
        "# goose user note\nkeep this\n"
    );
    let disabled_config = fs::read_to_string(&config).expect("read disabled goose config");
    assert!(disabled_config.contains("active_provider: openai"));
    assert!(disabled_config.contains("model: gpt-4o"));
    assert!(disabled_config.contains("keep: true"));
    assert!(!disabled_config.contains(super::super::HEADROOM_OPENAI_BASE_URL));
    let verification =
        super::super::verify_client_setup("goose").expect("verify disabled goose setup");
    assert!(!verification.verified);
}

#[test]
#[serial_test::serial]
fn goose_and_grok_sidecar_apply_requires_exact_current_confirmation_and_preserves_user_content() {
    let home = TestHome::new();
    for (record_id, client_id, owner) in [
        (
            super::super::GOOSE_SIDECAR_APPLY_RECORD_ID,
            "goose",
            super::super::GOOSE_SIDECAR_OWNER,
        ),
        (
            super::super::GROK_SIDECAR_APPLY_RECORD_ID,
            "grok_cli",
            super::super::GROK_SIDECAR_OWNER,
        ),
    ] {
        let sidecar = planned_sidecar_routing_path(client_id).expect("sidecar path");
        fs::create_dir_all(sidecar.parent().unwrap()).expect("create sidecar parent");
        fs::write(&sidecar, format!("# {client_id} user note\nkeep this\n"))
            .expect("seed user content");

        let preview = super::super::preview_managed_config_apply(record_id).expect("preview");
        assert!(preview.current_state.contains("keep this"));
        assert!(preview
            .proposed_state
            .contains(&format!("ai-switchboard:{client_id}")));
        assert!(preview
            .evidence
            .iter()
            .any(|item| item.contains("not allowlisted")));

        fs::write(&sidecar, "changed outside Switchboard\n").expect("create stale preview");
        assert!(super::super::execute_managed_config_apply(
            record_id,
            &preview.confirmation_phrase
        )
        .is_err());
        assert_eq!(
            fs::read_to_string(&sidecar).unwrap(),
            "changed outside Switchboard\n"
        );

        let preview = super::super::preview_managed_config_apply(record_id).expect("fresh preview");
        let applied =
            super::super::execute_managed_config_apply(record_id, &preview.confirmation_phrase)
                .expect("apply sidecar");
        assert_eq!(applied.owner, owner);
        assert!(super::super::planned_switchboard_sidecar_matches(client_id).unwrap());
        assert!(applied
            .verification
            .iter()
            .any(|item| item.contains("credentials")));

        super::super::disable_client_setup(client_id).expect("off cleanup");
        let cleaned = fs::read_to_string(&sidecar).expect("read cleanup");
        assert!(cleaned.contains("changed outside Switchboard"));
        assert!(!super::super::planned_switchboard_sidecar_matches(client_id).unwrap());
    }
    assert!(!home
        .path()
        .join(".config")
        .join("xai")
        .join("auth.json")
        .exists());
}

#[test]
#[serial_test::serial]
fn promoted_editor_rollback_records_use_native_targets_not_sidecars() {
    let _home = TestHome::new();

    assert!(super::super::sidecar_rollback_target("windsurf-routing").is_none());
    assert!(super::super::sidecar_rollback_target("zed-ai-routing").is_none());

    let windsurf = super::super::preview_managed_rollback("windsurf-routing")
        .expect("preview windsurf rollback");
    assert_eq!(windsurf.record_id, "windsurf-routing");
    assert_eq!(windsurf.marker, "ai-switchboard:windsurf");
    let windsurf_suffix = if cfg!(target_os = "linux") {
        ".config/Windsurf/User/settings.json"
    } else {
        "Library/Application Support/Windsurf/User/settings.json"
    };
    assert!(windsurf.target_path.ends_with(windsurf_suffix));
    assert!(windsurf
        .proposed_action
        .contains("Restore the Windsurf settings"));

    let zed =
        super::super::preview_managed_rollback("zed-ai-routing").expect("preview zed rollback");
    assert_eq!(zed.record_id, "zed-ai-routing");
    assert_eq!(zed.marker, "ai-switchboard:zed");
    assert!(zed.target_path.ends_with(".config/zed/settings.json"));
    assert!(zed.proposed_action.contains("Restore the Zed settings"));
}

#[test]
#[serial_test::serial]
fn managed_rollback_undo_all_executes_ready_native_rows_only() {
    let home = TestHome::new();
    let gemini_sidecar = home.path().join(".gemini").join(SWITCHBOARD_ROUTING_FILE);
    fs::create_dir_all(gemini_sidecar.parent().unwrap()).expect("create gemini dir");
    fs::write(&gemini_sidecar, "# gemini user note\nkeep this\n").expect("seed gemini");
    let cursor_sidecar = test_cursor_root(home.path()).join(SWITCHBOARD_ROUTING_FILE);
    fs::create_dir_all(cursor_sidecar.parent().unwrap()).expect("create cursor dir");
    fs::write(&cursor_sidecar, "# cursor user note\nkeep this\n").expect("seed cursor");

    super::super::apply_client_setup("gemini_cli").expect("apply gemini setup");
    super::super::configure_planned_switchboard_sidecar("cursor").expect("seed cursor sidecar");

    let preview = super::super::preview_managed_rollback_undo_all();
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    let ready_ids = preview
        .ready
        .iter()
        .map(|row| row.record_id.as_str())
        .collect::<Vec<_>>();
    assert!(ready_ids.contains(&"gemini-routing"));
    assert!(ready_ids.contains(&"cursor-routing"));
    assert!(
        !preview.blocked.is_empty(),
        "unused native rows should remain blocked"
    );

    let result = super::super::execute_managed_rollback_undo_all(
        "Undo all ready Switchboard native rollback rows",
    )
    .expect("execute undo-all");
    let executed_ids = result
        .executed
        .iter()
        .map(|row| row.record_id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(executed_ids, vec!["gemini-routing", "cursor-routing"]);
    let cursor_result = result
        .executed
        .iter()
        .find(|row| row.record_id == "cursor-routing")
        .expect("cursor rollback result");
    assert!(cursor_result.safety_backup_path.is_some());
    assert_eq!(
        fs::read_to_string(&gemini_sidecar).expect("read cleaned gemini"),
        "# gemini user note\nkeep this\n"
    );
    assert_eq!(
        fs::read_to_string(&cursor_sidecar).expect("read cleaned cursor"),
        "# cursor user note\nkeep this\n"
    );
}
