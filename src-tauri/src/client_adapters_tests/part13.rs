use super::super::*;
use super::*;
use serde_json::json;

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,backup,apply,verify,rollback,off
fn grok_native_endpoint_setup_preserves_config_and_supports_rollback_and_off_cleanup() {
    let home = TestHome::new();
    let config = grok_config_path();
    fs::create_dir_all(config.parent().unwrap()).expect("create Grok config parent");
    let original = "[cli]\nauto_update = false\n\n[models]\ndefault = \"grok-build\"\n\n[model.grok-build]\ncontext_window = 128000\n";
    fs::write(&config, original).expect("seed Grok config");

    let preview =
        super::super::preview_managed_config_apply("grok-routing").expect("native Grok preview");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.target_path.ends_with(".grok/config.toml"));
    assert!(preview.proposed_state.contains("[endpoints]"));
    assert!(preview
        .proposed_state
        .contains(super::super::GROK_HEADROOM_BASE_URL));
    assert!(preview
        .evidence
        .iter()
        .any(|item| item.contains("models_base_url")));

    let applied = super::super::execute_managed_config_apply(
        super::super::GROK_ROLLBACK_RECORD_ID,
        &preview.confirmation_phrase,
    )
    .expect("apply native Grok endpoint");
    assert!(applied.changed);
    assert!(super::super::grok_provider_config_matches().expect("verify native Grok"));
    let configured = fs::read_to_string(&config).expect("read configured Grok");
    assert!(configured.contains("auto_update = false"));
    assert!(configured.contains("default = \"grok-build\""));
    assert!(configured.contains("context_window = 128000"));
    assert!(configured.contains(super::super::GROK_HEADROOM_BASE_URL));
    assert!(!configured.contains("auth.json"));

    let rollback = super::super::preview_managed_rollback(super::super::GROK_ROLLBACK_RECORD_ID)
        .expect("native Grok rollback preview");
    assert_eq!(rollback.status, ManagedRollbackExecutionStatus::Ready);
    let backup = rollback.backup_path.clone().expect("Grok backup path");
    let rollback_result = super::super::execute_managed_rollback(
        super::super::GROK_ROLLBACK_RECORD_ID,
        &backup,
        &rollback.confirmation_phrase,
    )
    .expect("rollback native Grok");
    assert_eq!(
        rollback_result.record_id,
        super::super::GROK_ROLLBACK_RECORD_ID
    );
    assert_eq!(fs::read_to_string(&config).unwrap(), original);

    // Re-apply through the normal connector path to cover sidecar parity,
    // then Off cleanup must remove only Switchboard-owned artifacts.
    super::super::apply_client_setup("grok_cli").expect("apply Grok connector");
    assert!(
        super::super::verify_client_setup("grok_cli")
            .expect("verify Grok connector")
            .verified
    );
    super::super::disable_client_setup("grok_cli").expect("disable Grok connector");
    assert_eq!(fs::read_to_string(&config).unwrap(), original);
    assert!(!super::super::grok_provider_config_matches().unwrap());
    assert!(!planned_switchboard_sidecar_matches("grok_cli").unwrap());

    drop(home);
}

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,backup,rollback
fn goose_native_endpoint_apply_exposes_rollback_center_restore() {
    let home = TestHome::new();
    let config = crate::goose_provider_configs::goose_config_path();
    fs::create_dir_all(config.parent().unwrap()).expect("create Goose config dir");
    let original = "active_provider: openai\nproviders:\n  openai:\n    enabled: true\n    model: gpt-4o\n    configured: true\nkeep: true\n";
    fs::write(&config, original).expect("seed Goose config");

    let preview = super::super::preview_managed_config_apply(
        crate::goose_provider_configs::GOOSE_NATIVE_APPLY_RECORD_ID,
    )
    .expect("native Goose preview");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert_eq!(preview.target_path, config.display().to_string());
    assert!(preview.proposed_state.contains(HEADROOM_OPENAI_BASE_URL));
    assert!(preview.evidence.iter().any(|item| {
        let item = item.to_ascii_lowercase();
        item.contains("allowlisted") && item.contains("endpoint")
    }));

    let applied = super::super::execute_managed_config_apply(
        crate::goose_provider_configs::GOOSE_NATIVE_APPLY_RECORD_ID,
        &preview.confirmation_phrase,
    )
    .expect("apply native Goose endpoint");
    assert!(applied.changed);
    let backup = applied.backup_path.clone().expect("Goose backup path");
    assert!(crate::goose_provider_configs::goose_provider_config_matches().unwrap());
    let configured = fs::read_to_string(&config).expect("read configured Goose");
    assert!(configured.contains("active_provider: openai"));
    assert!(configured.contains("model: gpt-4o"));
    assert!(configured.contains("keep: true"));
    assert!(configured.contains(HEADROOM_OPENAI_BASE_URL));
    assert!(!configured.contains("secrets.yaml"));

    let rollback_preview = super::super::preview_managed_rollback(
        crate::goose_provider_configs::GOOSE_NATIVE_APPLY_RECORD_ID,
    )
    .expect("native Goose rollback preview");
    assert_eq!(
        rollback_preview.status,
        ManagedRollbackExecutionStatus::Ready
    );
    assert!(rollback_preview.marker_present);
    assert!(rollback_preview.backup_exists);
    let rollback = super::super::execute_managed_rollback(
        crate::goose_provider_configs::GOOSE_NATIVE_APPLY_RECORD_ID,
        &backup,
        &rollback_preview.confirmation_phrase,
    )
    .expect("rollback native Goose endpoint");
    assert_eq!(
        rollback.record_id,
        crate::goose_provider_configs::GOOSE_NATIVE_APPLY_RECORD_ID
    );
    assert_eq!(fs::read_to_string(&config).unwrap(), original);
    assert!(!crate::goose_provider_configs::goose_provider_config_matches().unwrap());

    drop(home);
}

#[test]
// lifecycle-intent: detect,preview
fn cursor_connector_has_fixture_home_dry_run_preview() {
    let detected_clients = Vec::new();
    let connectors =
        super::super::list_client_connectors(&detected_clients).expect("list connectors");
    let cursor = connectors
        .iter()
        .find(|connector| connector.client_id == "cursor")
        .expect("cursor connector");

    assert_eq!(cursor.support_status, ClientConnectorSupportStatus::Planned);
    assert_eq!(cursor.automation_gates.len(), 7);
    assert!(cursor
        .config_creation_step_details
        .iter()
        .any(|step| step.detail.contains("state.vscdb")));
    assert!(cursor
        .config_locations
        .iter()
        .any(|location| location.contains("Cursor/User/settings.json")));
    assert!(cursor
        .config_locations
        .iter()
        .any(|location| location.contains("Cursor/User/profiles/*/settings.json")));
    assert!(!cursor
        .config_locations
        .iter()
        .any(|location| location.contains("globalStorage")));

    let preview = cursor
        .config_dry_run_preview
        .as_ref()
        .expect("cursor dry-run preview");
    assert!(preview.target.contains("Cursor/User/settings.json"));
    assert!(preview.marker.contains("cursor"));
    assert!(preview.rollback_preview.contains("Switchboard-owned"));
    assert!(preview
        .apply_blocked_reason
        .contains("does not document a stable on-disk"));
    assert_eq!(preview.confirmation_phrase, "CURSOR NATIVE SCHEMA GATE");
}

#[test]
fn grok_connector_exposes_documented_native_endpoint_and_credential_boundary() {
    let detected_clients = Vec::new();
    let connectors =
        super::super::list_client_connectors(&detected_clients).expect("list connectors");
    let grok = connectors
        .iter()
        .find(|connector| connector.client_id == "grok_cli")
        .expect("grok connector");

    assert_eq!(grok.support_status, ClientConnectorSupportStatus::Managed);
    assert!(!grok.enabled);
    assert!(grok
        .config_locations
        .iter()
        .any(|location| location.contains(".config/xai")));
    assert!(grok
        .config_locations
        .iter()
        .any(|location| location.contains(".grok/config.toml")));
    assert!(grok
        .automation_gates
        .iter()
        .any(|gate| gate.contains("models_base_url")));
    assert!(grok
        .automation_gates
        .iter()
        .any(|gate| gate.contains("XAI_API_KEY")));
    let grok_preview = grok
        .config_dry_run_preview
        .as_ref()
        .expect("grok managed dry-run preview");
    assert!(grok_preview.apply_blocked_reason.contains("read-only"));
    assert!(grok_preview.writes.is_empty());
    assert!(grok.config_creation_step_details.is_empty());
}

#[test]
// lifecycle-intent: detect
fn continue_connector_exposes_managed_native_and_sidecar_paths() {
    let detected_clients = Vec::new();
    let connectors =
        super::super::list_client_connectors(&detected_clients).expect("list connectors");
    let continue_connector = connectors
        .iter()
        .find(|connector| connector.client_id == "continue")
        .expect("continue connector");

    assert_eq!(
        continue_connector.support_status,
        ClientConnectorSupportStatus::Managed
    );
    assert!(!continue_connector.enabled);
    assert!(!continue_connector.verified);
    assert!(continue_connector
        .config_locations
        .iter()
        .any(|location| location.contains(".continue")));
    assert!(continue_connector.config_creation_step_details.is_empty());
    let continue_preview = continue_connector
        .config_dry_run_preview
        .as_ref()
        .expect("continue managed dry-run preview");
    assert!(continue_preview.apply_blocked_reason.contains("read-only"));
    assert!(continue_preview.writes.is_empty());
    assert!(continue_connector.automation_path.is_empty());
}

#[test]
// lifecycle-intent: detect
fn qwen_connector_exposes_managed_sidecar_without_provider_writes() {
    let _home = TestHome::new();
    let detected_clients = Vec::new();
    let connectors =
        super::super::list_client_connectors(&detected_clients).expect("list connectors");
    let qwen = connectors
        .iter()
        .find(|connector| connector.client_id == "qwen_code")
        .expect("qwen connector");

    assert_eq!(qwen.support_status, ClientConnectorSupportStatus::Managed);
    assert!(!qwen.enabled);
    assert!(!qwen.verified);
    assert!(qwen
        .config_locations
        .iter()
        .any(|location| location.contains(".qwen")));
    assert!(qwen
        .config_locations
        .iter()
        .any(|location| location.contains(".config/qwen")));
    assert!(qwen.config_creation_step_details.is_empty());

    let qwen_preview = qwen
        .config_dry_run_preview
        .as_ref()
        .expect("qwen managed dry-run preview");
    assert!(qwen_preview.apply_blocked_reason.contains("read-only"));
    assert!(qwen_preview.writes.is_empty());
}

#[test]
// lifecycle-intent: preview,backup,apply,verify,rollback,off
fn qwen_connector_applies_and_disables_switchboard_owned_sidecar_only() {
    let _home = TestHome::new();
    let routing_path = planned_sidecar_routing_path("qwen_code").expect("qwen sidecar path");
    std::fs::create_dir_all(routing_path.parent().expect("qwen sidecar parent"))
        .expect("create qwen config directory");
    std::fs::write(&routing_path, "# user-owned qwen note\nkeep this\n")
        .expect("seed qwen sidecar");

    let result = super::super::apply_client_setup("qwen_code").expect("apply qwen sidecar");
    assert!(result.applied);
    assert!(!result.already_configured);
    assert_eq!(result.client_id, "qwen_code");
    assert_eq!(result.backup_files.len(), 1);
    assert!(result
        .changed_files
        .iter()
        .any(|path| path.contains("ai-switchboard-routing.md")));

    let body = std::fs::read_to_string(&routing_path).expect("read qwen sidecar");
    assert!(body.contains("# user-owned qwen note\nkeep this"));
    assert!(body.contains("ai-switchboard:qwen_code"));
    assert!(body.contains("reversible Qwen Code routing-intent sidecar"));
    assert!(
        super::super::verify_client_setup("qwen_code")
            .expect("verify qwen sidecar")
            .verified
    );

    let rollback =
        super::super::preview_managed_rollback("qwen-code-routing").expect("preview qwen rollback");
    assert_eq!(rollback.status, ManagedRollbackExecutionStatus::Ready);
    assert!(rollback.marker_present);
    let rollback_result = super::super::execute_managed_rollback(
        "qwen-code-routing",
        "",
        "Restore ai-switchboard:qwen_code for Qwen Code routing",
    )
    .expect("execute qwen rollback");
    assert_eq!(rollback_result.record_id, "qwen-code-routing");
    assert_eq!(
        std::fs::read_to_string(&routing_path).expect("read rolled back qwen sidecar"),
        "# user-owned qwen note\nkeep this\n"
    );

    super::super::apply_client_setup("qwen_code").expect("reapply qwen sidecar");
    super::super::disable_client_setup("qwen_code").expect("disable qwen sidecar");
    assert!(
        !super::super::verify_client_setup("qwen_code")
            .expect("verify removed qwen sidecar")
            .verified
    );
    assert!(routing_path.exists());
    let cleaned = std::fs::read_to_string(&routing_path).expect("read cleaned qwen sidecar");
    assert!(cleaned.contains("# user-owned qwen note\nkeep this"));
    assert!(!cleaned.contains("ai-switchboard:qwen_code"));
    let drifted = cleaned.replace(
        "# user-owned qwen note",
        "# user-owned qwen note\nhttp://127.0.0.1:1",
    );
    std::fs::write(&routing_path, drifted).expect("drift qwen sidecar");
    assert!(
        !super::super::verify_client_setup("qwen_code")
            .expect("verify drifted qwen sidecar")
            .verified
    );
    assert!(
        super::super::apply_client_setup("qwen_code")
            .expect("repair qwen sidecar")
            .verification
            .verified
    );
    super::super::disable_client_setup("qwen_code").expect("disable repaired qwen sidecar");
    let repaired_cleaned =
        std::fs::read_to_string(&routing_path).expect("read repaired qwen sidecar");
    super::super::disable_client_setup("qwen_code").expect("repeat disable qwen sidecar");
    assert_eq!(
        std::fs::read_to_string(&routing_path).expect("read repeated qwen off"),
        repaired_cleaned
    );
}

#[test]
fn qwen_verification_fails_closed_for_missing_and_malformed_sidecars() {
    let _home = TestHome::new();
    let routing_path = planned_sidecar_routing_path("qwen_code").expect("qwen sidecar path");
    std::fs::create_dir_all(routing_path.parent().expect("qwen sidecar parent"))
        .expect("create qwen config directory");
    std::fs::write(&routing_path, "# user-owned qwen note\nkeep this\n")
        .expect("seed qwen sidecar");

    super::super::apply_client_setup("qwen_code").expect("apply qwen sidecar");
    std::fs::remove_file(&routing_path).expect("remove qwen sidecar");
    assert!(
        !super::super::verify_client_setup("qwen_code")
            .expect("verify missing qwen sidecar")
            .verified
    );

    std::fs::write(
        &routing_path,
        "# user-owned qwen note\n# >>> ai-switchboard:qwen_code >>>\npartial marker\n",
    )
    .expect("write malformed qwen sidecar");
    assert!(
        !super::super::verify_client_setup("qwen_code")
            .expect("verify malformed qwen sidecar")
            .verified
    );
    assert!(
        super::super::apply_client_setup("qwen_code")
            .expect("repair malformed qwen sidecar")
            .verification
            .verified
    );
}
