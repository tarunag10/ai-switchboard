use super::super::*;
use super::*;
use serde_json::json;

#[test]
#[serial_test::serial]
fn planned_connectors_are_detected_but_not_enabled_or_verified() {
    let _home = TestHome::new();
    let detected_clients = vec![
        ClientStatus {
            id: "gemini_cli".into(),
            name: "Gemini CLI".into(),
            installed: true,
            configured: false,
            health: ClientHealth::Attention,
            notes: vec![
                "Gemini binary: /opt/homebrew/bin/gemini".into(),
                "Gemini version: gemini 0.2.1".into(),
                "Gemini config surface: /Users/test/.gemini".into(),
                "Provider routing blocked until stable config surface, backup, verify, rollback, and Off mode cleanup exist.".into(),
            ],
        },
            ClientStatus {
                id: "opencode".into(),
                name: "OpenCode".into(),
                installed: true,
                configured: false,
                health: ClientHealth::Attention,
                notes: vec![
                    "OpenCode binary: /opt/homebrew/bin/opencode".into(),
                    "OpenCode version: opencode 1.0.0".into(),
                    "OpenCode config surface: /Users/test/.config/opencode".into(),
                    "Provider routing blocked until active config path, backup, verify, rollback, and Off mode cleanup exist.".into(),
                ],
            },
            ClientStatus {
                id: "grok_cli".into(),
                name: "Grok / xAI CLI".into(),
                installed: true,
                configured: false,
                health: ClientHealth::Attention,
                notes: vec![
                    "Grok / xAI binary: /opt/homebrew/bin/xai".into(),
                    "Grok / xAI version: xai 0.4.0".into(),
                    "Grok / xAI config surface: /Users/test/.config/xai".into(),
                    "Provider routing blocked until model/account guardrails, backup, verify, rollback, and Off mode cleanup exist.".into(),
                ],
            },
            ClientStatus {
                id: "cursor".into(),
                name: "Cursor".into(),
                installed: true,
                configured: false,
                health: ClientHealth::Attention,
                notes: vec![
                    "Cursor app: /Applications/Cursor.app".into(),
                    "Cursor profile settings: /Users/test/Library/Application Support/Cursor".into(),
                    "Settings routing blocked until profile settings parse, dry-run diff, backup, verify, rollback, and Off mode cleanup exist.".into(),
                ],
            },
            ClientStatus {
                id: "aider".into(),
                name: "Aider".into(),
                installed: true,
                configured: false,
                health: ClientHealth::Attention,
                notes: vec![
                    "Aider binary: /opt/homebrew/bin/aider".into(),
                    "Aider version: aider 0.84.0".into(),
                    "Aider config surface: /Users/test/.aider.conf.yml".into(),
                    "Provider routing blocked until reversible environment wrapper, backup, verify, rollback, and Off mode cleanup exist.".into(),
                ],
            },
            ClientStatus {
                id: "continue".into(),
                name: "Continue".into(),
                installed: true,
                configured: false,
                health: ClientHealth::Attention,
                notes: vec![
                    "Continue command: /opt/homebrew/bin/continue".into(),
                    "Continue config folder: /Users/test/.continue".into(),
                    "Managed sidecar routing-intent setup uses a Switchboard-owned config marker with Doctor verification, rollback, and Off mode cleanup while provider choices remain manual.".into(),
                ],
            },
            ClientStatus {
                id: "goose".into(),
                name: "Goose".into(),
                installed: true,
                configured: false,
                health: ClientHealth::Attention,
                notes: vec![
                    "Goose binary: /opt/homebrew/bin/goose".into(),
                    "Goose version: goose 1.2.0".into(),
                    "Goose config surface: /Users/test/.config/goose".into(),
                    "Provider routing blocked until MCP handoff shape, backup, verify, rollback, and Off mode cleanup exist.".into(),
                ],
            },
            ClientStatus {
                id: "qwen_code".into(),
                name: "Qwen Code".into(),
                installed: true,
                configured: false,
                health: ClientHealth::Attention,
                notes: vec![
                    "Qwen Code binary: /opt/homebrew/bin/qwen-code".into(),
                    "Qwen Code version: qwen-code 0.9.0".into(),
                    "Qwen Code config surface: /Users/test/.qwen".into(),
                    "Managed sidecar routing-intent setup uses a Switchboard-owned config marker with Doctor verification, rollback, and Off mode cleanup while model/account choices remain manual.".into(),
                ],
            },
            ClientStatus {
                id: "amazon_q".into(),
                name: "Amazon Q Developer CLI".into(),
                installed: true,
                configured: false,
                health: ClientHealth::Attention,
                notes: vec![
                    "Amazon Q binary: /opt/homebrew/bin/q".into(),
                    "Amazon Q version: q 1.11.0".into(),
                    "Amazon Q config surface: /Users/test/.aws/amazonq".into(),
                    "Managed sidecar routing-intent setup uses a Switchboard-owned config marker with Doctor verification, rollback, and Off mode cleanup while AWS auth, provider, and workspace choices remain manual.".into(),
                ],
            },
            ClientStatus {
                id: "windsurf".into(),
                name: "Windsurf".into(),
                installed: true,
                configured: false,
                health: ClientHealth::Attention,
                notes: vec![
                    "Windsurf app: /Applications/Windsurf.app".into(),
                    "Windsurf settings: /Users/test/Library/Application Support/Windsurf"
                        .into(),
                    "Managed Windsurf settings routing uses settings parse, dry-run diff, backup, Doctor verification, rollback, and Off mode cleanup.".into(),
                ],
            },
            ClientStatus {
                id: "zed_ai".into(),
                name: "Zed AI".into(),
                installed: true,
                configured: false,
                health: ClientHealth::Attention,
                notes: vec![
                    "Zed app: /Applications/Zed.app".into(),
                    "Zed assistant settings: /Users/test/.config/zed".into(),
                    "Managed Zed settings routing uses lossless settings parse, dry-run diff, backup, Doctor verification, rollback, and Off mode cleanup.".into(),
                ],
            },
        ];

    let connectors = list_client_connectors(&detected_clients).expect("list connectors");
    let planned = connectors
        .iter()
        .filter(|connector| connector.support_status == ClientConnectorSupportStatus::Planned)
        .collect::<Vec<_>>();

    assert_eq!(
        planned
            .iter()
            .map(|connector| connector.client_id.as_str())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["cursor"])
    );

    for connector in planned {
        assert!(!connector.enabled);
        assert!(!connector.verified);
        assert_eq!(connector.last_configured_at, None);
        assert!(!connector.category.is_empty());
        assert!(!connector.detection_sources.is_empty());
        assert!(!connector.detection_evidence.is_empty());
        assert!(!connector.config_locations.is_empty());
        assert_eq!(
            connector.config_creation_steps,
            PLANNED_CONFIG_CREATION_STEPS
                .iter()
                .map(|step| step.to_string())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            connector
                .config_creation_step_details
                .iter()
                .map(|step| step.id.as_str())
                .collect::<Vec<_>>(),
            PLANNED_CONFIG_CREATION_STEP_IDS
        );
        assert!(connector
            .config_creation_step_details
            .iter()
            .all(|step| !step.label.is_empty()
                && step.detail.len() > 30
                && step.required_evidence.len() >= 2
                && step
                    .required_evidence
                    .iter()
                    .all(|evidence| evidence.len() > 30)));
        let dry_run = connector
            .config_creation_step_details
            .iter()
            .find(|step| step.id == "dryRunDiff")
            .expect("gated connector dry-run step");
        let dry_run_copy = format!("{} {}", dry_run.detail, dry_run.required_evidence.join(" "));
        for snippet in [
            "target path",
            "before/after",
            "managed marker boundary",
            "rollback preview",
            "confirmation phrase",
        ] {
            assert!(dry_run_copy.contains(snippet));
        }
        let preview = connector
            .config_dry_run_preview
            .as_ref()
            .expect("gated connector dry-run preview");
        assert!(!preview.target.trim().is_empty());
        assert!(!preview.marker.trim().is_empty());
        assert!(!preview.backup_path.trim().is_empty());
        assert!(!preview.rollback_preview.trim().is_empty());
        assert!(!preview.confirmation_phrase.trim().is_empty());
        assert_eq!(
            preview.marker,
            format!("ai-switchboard:{}", connector.client_id)
        );
        assert!(preview.backup_path.ends_with(".ai-switchboard.bak"));
        assert!(preview.current_state.contains(&connector.name));
        assert!(preview.proposed_state.contains("Preview only"));
        assert!(preview.proposed_state.contains("no files are written"));
        assert!(preview.apply_blocked_reason.contains(&connector.name));
        if connector.client_id == "cursor" {
            assert!(preview
                .apply_blocked_reason
                .contains("does not document a stable on-disk"));
        } else {
            assert!(preview
                .apply_blocked_reason
                .contains("backup, verify, rollback, and Off cleanup"));
        }
        if connector.client_id == "cursor" {
            assert!(preview.rollback_preview.contains("No Cursor native write"));
            assert_eq!(preview.confirmation_phrase, "CURSOR NATIVE SCHEMA GATE");
        } else {
            assert!(preview.rollback_preview.contains("remove only"));
            assert_eq!(
                preview.confirmation_phrase,
                format!("APPLY {} CONFIG", connector.name.to_uppercase())
            );
        }
        assert!(preview.writes.is_empty());
        assert_eq!(connector.automation_path.len(), 7);
        assert_eq!(
            connector
                .automation_path
                .iter()
                .map(|stage| stage.id.as_str())
                .collect::<Vec<_>>(),
            PLANNED_CONFIG_CREATION_STEP_IDS
        );
        assert_eq!(connector.automation_path[0].status, "ready");
        assert_eq!(connector.automation_path[1].status, "ready");
        assert!(connector
            .automation_path
            .iter()
            .skip(2)
            .all(|stage| stage.status == "blocked"));
        assert!(connector.automation_path[1]
            .evidence
            .contains(&preview.confirmation_phrase));
    }

    let gemini = connectors
        .iter()
        .find(|connector| connector.client_id == "gemini_cli")
        .expect("gemini connector");
    assert_eq!(gemini.support_status, ClientConnectorSupportStatus::Managed);
    assert_eq!(gemini.setup_phase, "managed");
    assert!(gemini.config_creation_steps.is_empty());
    assert!(gemini.config_creation_step_details.is_empty());
    let gemini_preview = gemini
        .config_dry_run_preview
        .as_ref()
        .expect("gemini managed dry-run preview");
    assert!(gemini_preview.apply_blocked_reason.contains("read-only"));
    assert!(gemini_preview.writes.is_empty());
    assert!(gemini.automation_path.is_empty());
    assert!(!gemini.enabled);
    assert!(!gemini.verified);

    let opencode = connectors
        .iter()
        .find(|connector| connector.client_id == "opencode")
        .expect("opencode connector");
    assert_eq!(
        opencode.support_status,
        ClientConnectorSupportStatus::Managed
    );
    assert_eq!(opencode.setup_phase, "managed");
    assert!(opencode.config_creation_steps.is_empty());
    assert!(opencode.config_creation_step_details.is_empty());
    let opencode_preview = opencode
        .config_dry_run_preview
        .as_ref()
        .expect("opencode managed dry-run preview");
    assert!(opencode_preview.apply_blocked_reason.contains("read-only"));
    assert!(opencode_preview.writes.is_empty());
    assert!(opencode.automation_path.is_empty());
    assert!(!opencode.enabled);
    assert!(!opencode.verified);

    let managed = connectors
        .iter()
        .filter(|connector| connector.support_status == ClientConnectorSupportStatus::Managed)
        .collect::<Vec<_>>();
    assert!(managed
        .iter()
        .all(|connector| connector.config_creation_steps.is_empty()
            && connector.config_creation_step_details.is_empty()));

    for connector in connectors.iter() {
        let Some(preview) = connector.config_dry_run_preview.as_ref() else {
            continue;
        };
        assert!(
            !preview.target.trim().is_empty(),
            "{} preview target",
            connector.client_id
        );
        assert!(
            !preview.marker.trim().is_empty(),
            "{} preview marker",
            connector.client_id
        );
        assert!(
            !preview.backup_path.trim().is_empty(),
            "{} preview backup",
            connector.client_id
        );
        assert!(
            !preview.current_state.trim().is_empty(),
            "{} preview current state",
            connector.client_id
        );
        assert!(
            !preview.proposed_state.trim().is_empty(),
            "{} preview proposed state",
            connector.client_id
        );
        assert!(
            !preview.apply_blocked_reason.trim().is_empty(),
            "{} preview block reason",
            connector.client_id
        );
        assert!(
            !preview.rollback_preview.trim().is_empty(),
            "{} preview rollback",
            connector.client_id
        );
        assert!(
            !preview.confirmation_phrase.trim().is_empty(),
            "{} preview confirmation",
            connector.client_id
        );
        assert!(
            preview.writes.is_empty(),
            "{} preview must remain read-only",
            connector.client_id
        );
    }

    assert!(connectors.iter().any(|connector| {
        connector.client_id == "gemini_cli"
            && connector.support_status == ClientConnectorSupportStatus::Managed
            && connector.installed
            && connector
                .detection_evidence
                .contains(&"Gemini binary: /opt/homebrew/bin/gemini".to_string())
            && connector
                .detection_evidence
                .contains(&"Gemini version: gemini 0.2.1".to_string())
    }));
    assert!(connectors.iter().any(|connector| {
        connector.client_id == "opencode"
            && connector.support_status == ClientConnectorSupportStatus::Managed
            && connector.installed
            && connector
                .detection_evidence
                .contains(&"OpenCode binary: /opt/homebrew/bin/opencode".to_string())
            && connector
                .detection_evidence
                .contains(&"OpenCode version: opencode 1.0.0".to_string())
    }));
    assert!(connectors.iter().any(|connector| {
        connector.client_id == "grok_cli"
            && connector.support_status == ClientConnectorSupportStatus::Managed
            && connector.installed
            && connector
                .detection_evidence
                .contains(&"Grok / xAI binary: /opt/homebrew/bin/xai".to_string())
            && connector
                .detection_evidence
                .contains(&"Grok / xAI version: xai 0.4.0".to_string())
    }));
    assert!(connectors.iter().any(|connector| {
            connector.client_id == "cursor"
                && connector.support_status == ClientConnectorSupportStatus::Planned
                && connector.installed
                && connector
                    .detection_evidence
                    .contains(&"Cursor app: /Applications/Cursor.app".to_string())
                && connector.detection_evidence.contains(
                    &"Settings routing blocked until profile settings parse, dry-run diff, backup, verify, rollback, and Off mode cleanup exist."
                        .to_string()
                )
        }));
    assert!(connectors.iter().any(|connector| {
        connector.client_id == "aider"
            && connector.support_status == ClientConnectorSupportStatus::Managed
            && connector.installed
            && connector
                .detection_evidence
                .contains(&"Aider binary: /opt/homebrew/bin/aider".to_string())
            && connector
                .detection_evidence
                .contains(&"Aider version: aider 0.84.0".to_string())
    }));
    assert!(connectors.iter().any(|connector| {
            connector.client_id == "continue"
                && connector.support_status == ClientConnectorSupportStatus::Managed
                && connector.installed
                && connector
                    .detection_evidence
                    .contains(&"Continue command: /opt/homebrew/bin/continue".to_string())
                && connector.detection_evidence.contains(
                    &"Managed sidecar routing-intent setup uses a Switchboard-owned config marker with Doctor verification, rollback, and Off mode cleanup while provider choices remain manual."
                        .to_string()
                )
        }));
    assert!(connectors.iter().any(|connector| {
        connector.client_id == "goose"
            && connector.support_status == ClientConnectorSupportStatus::Managed
            && connector.installed
            && connector
                .detection_evidence
                .contains(&"Goose binary: /opt/homebrew/bin/goose".to_string())
            && connector
                .detection_evidence
                .contains(&"Goose version: goose 1.2.0".to_string())
    }));
    assert!(connectors.iter().any(|connector| {
        connector.client_id == "qwen_code"
            && connector.support_status == ClientConnectorSupportStatus::Managed
            && connector.installed
            && connector
                .detection_evidence
                .contains(&"Qwen Code binary: /opt/homebrew/bin/qwen-code".to_string())
            && connector
                .detection_evidence
                .contains(&"Qwen Code version: qwen-code 0.9.0".to_string())
    }));
    assert!(connectors.iter().any(|connector| {
        connector.client_id == "amazon_q"
            && connector.support_status == ClientConnectorSupportStatus::Managed
            && connector.installed
            && connector
                .detection_evidence
                .contains(&"Amazon Q binary: /opt/homebrew/bin/q".to_string())
            && connector
                .detection_evidence
                .contains(&"Amazon Q version: q 1.11.0".to_string())
    }));
    assert!(connectors.iter().any(|connector| {
            connector.client_id == "windsurf"
                && connector.support_status == ClientConnectorSupportStatus::Managed
                && connector.installed
                && connector
                    .detection_evidence
                    .contains(&"Windsurf app: /Applications/Windsurf.app".to_string())
                && connector.detection_evidence.contains(
                    &"Managed Windsurf settings routing uses settings parse, dry-run diff, backup, Doctor verification, rollback, and Off mode cleanup."
                        .to_string()
                )
        }));
    assert!(connectors.iter().any(|connector| {
            connector.client_id == "zed_ai"
                && connector.support_status == ClientConnectorSupportStatus::Managed
                && connector.installed
                && connector
                    .detection_evidence
                    .contains(&"Zed app: /Applications/Zed.app".to_string())
                && connector.detection_evidence.contains(
                    &"Managed Zed settings routing uses lossless settings parse, dry-run diff, backup, Doctor verification, rollback, and Off mode cleanup."
                        .to_string()
                )
        }));
}
