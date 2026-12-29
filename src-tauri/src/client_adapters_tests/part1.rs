use super::super::*;
use super::*;
use serde_json::json;

#[test]
fn normalize_setup_state_keeps_codex_but_drops_legacy_codex_gui() {
    let state = ClientSetupState {
        configured_clients: BTreeMap::from([
            ("claude_code".into(), "2026-03-27T10:00:00Z".into()),
            ("codex_cli".into(), "2026-03-27T10:01:00Z".into()),
            ("codex_gui".into(), "2026-03-27T10:02:00Z".into()),
        ]),
        remembered_clients: BTreeMap::from([
            ("codex".into(), "2026-03-27T10:03:00Z".into()),
            ("claude_code".into(), "2026-03-27T10:04:00Z".into()),
        ]),
        managed_shell_files: BTreeMap::from([
            ("claude_code".into(), vec!["/Users/test/.zprofile".into()]),
            ("codex_cli".into(), vec!["/Users/test/.zshrc".into()]),
            ("codex_gui".into(), vec!["/Users/test/.zshrc".into()]),
        ]),
        remembered_shell_files: BTreeMap::from([
            ("codex".into(), vec!["/Users/test/.bash_profile".into()]),
            ("claude_code".into(), vec!["/Users/test/.bashrc".into()]),
        ]),
        rtk_disabled: false,
        switchboard_mode: Some(SwitchboardMode::Full),
        savings_mode: None,
    };

    let normalized = normalize_setup_state(state);

    // codex_cli stays configured; only the removed codex_gui id is stripped.
    assert!(normalized.configured_clients.contains_key("claude_code"));
    assert!(normalized.configured_clients.contains_key("codex_cli"));
    assert!(!normalized.configured_clients.contains_key("codex_gui"));

    assert!(normalized.remembered_clients.contains_key("claude_code"));
    assert!(normalized.remembered_clients.contains_key("codex"));
    assert_eq!(normalized.switchboard_mode, Some(SwitchboardMode::Full));

    assert!(normalized.managed_shell_files.contains_key("claude_code"));
    assert!(normalized.managed_shell_files.contains_key("codex_cli"));
    assert!(!normalized.managed_shell_files.contains_key("codex_gui"));

    assert!(normalized
        .remembered_shell_files
        .contains_key("claude_code"));
    assert!(normalized.remembered_shell_files.contains_key("codex"));
}

#[test]
fn planned_connector_registry_tracks_popular_agent_tools() {
    let ids = PLANNED_CLIENT_SPECS
        .iter()
        .map(|spec| spec.id)
        .collect::<BTreeSet<_>>();

    assert_eq!(
        ids,
        BTreeSet::from([
            "aider",
            "amazon_q",
            "continue",
            "cursor",
            "gemini_cli",
            "goose",
            "grok_cli",
            "opencode",
            "qwen_code",
            "windsurf",
            "zed_ai",
        ])
    );
}

#[test]
fn connector_registry_uses_manifest_owned_identity_and_status() {
    let detected_clients = vec![
        ClientStatus {
            id: "claude_code".into(),
            name: "Claude Code".into(),
            installed: true,
            configured: false,
            health: ClientHealth::Healthy,
            notes: vec!["Claude config present".into()],
        },
        ClientStatus {
            id: "gemini_cli".into(),
            name: "Gemini CLI".into(),
            installed: true,
            configured: false,
            health: ClientHealth::Attention,
            notes: vec!["Gemini binary present".into()],
        },
    ];
    let connectors = list_client_connectors(&detected_clients).expect("list connectors");
    let manifests = serde_json::from_str::<Vec<serde_json::Value>>(CONNECTOR_MANIFEST_JSON)
        .expect("valid connector manifest");
    let rust_ids = MANAGED_CLIENT_SPECS
        .iter()
        .map(|spec| spec.id)
        .chain(PLANNED_CLIENT_SPECS.iter().map(|spec| spec.id))
        .collect::<BTreeSet<_>>();

    for manifest in manifests {
        let id = manifest["id"].as_str().expect("manifest id");
        assert!(rust_ids.contains(id), "{id} missing from Rust registry");
        let connector = connectors
            .iter()
            .find(|connector| connector.client_id == id)
            .unwrap_or_else(|| panic!("{id} missing from connector status"));
        assert_eq!(connector.name, manifest["name"].as_str().unwrap());
        assert_eq!(connector.category, manifest["category"].as_str().unwrap());
        let expected_status = match manifest["support_status"].as_str().unwrap() {
            "managed" => ClientConnectorSupportStatus::Managed,
            _ => ClientConnectorSupportStatus::Planned,
        };
        assert_eq!(connector.support_status, expected_status);
    }
}

#[test]
fn manifest_managed_connectors_have_implemented_setup_paths() {
    let manifests = serde_json::from_str::<Vec<serde_json::Value>>(CONNECTOR_MANIFEST_JSON)
        .expect("valid connector manifest");
    let managed_ids = manifests
        .iter()
        .filter(|manifest| manifest["support_status"].as_str() == Some("managed"))
        .map(|manifest| manifest["id"].as_str().expect("manifest id"))
        .collect::<BTreeSet<_>>();

    assert_eq!(
        managed_ids,
        BTreeSet::from([
            "aider",
            "continue",
            "claude_code",
            "codex",
            "gemini_cli",
            "goose",
            "grok_cli",
            "opencode",
            "qwen_code",
            "amazon_q",
            "windsurf",
            "zed_ai",
        ])
    );

    for id in managed_ids {
        if id == "goose" {
            continue;
        }
        let native_managed = MANAGED_CLIENT_SPECS.iter().any(|spec| spec.id == id);
        let promoted_planned = planned_connector_has_implemented_setup(id);
        assert!(
            native_managed || promoted_planned,
            "{id} is manifest-managed but has no apply/verify/repair setup path"
        );
    }
}

#[test]
// lifecycle-intent: detect
fn planned_connector_registry_includes_backend_detection_metadata() {
    for spec in PLANNED_CLIENT_SPECS {
        assert!(matches!(spec.category, "cli" | "editor" | "agent"));
        assert!(matches!(
            spec.setup_phase,
            "detect" | "guide" | "adapt" | "managed" | "managed mcp"
        ));
        assert!(
            !spec.detection_sources.is_empty(),
            "{} should have detection sources",
            spec.id
        );
        assert!(
            !spec.config_locations.is_empty(),
            "{} should have config locations",
            spec.id
        );
        if planned_connector_has_implemented_setup(spec.id) {
            assert!(
                spec.setup_hint.contains("Managed")
                    || (spec.id == "goose" && spec.setup_hint.contains("Managed MCP")),
                "{} should describe its managed setup lifecycle",
                spec.id
            );
        } else {
            assert!(
                spec.setup_hint.contains("Manual guide")
                    || spec.setup_hint.contains("Detection only"),
                "{} should stay manual until reversible adapters exist",
                spec.id
            );
        }
    }
    let gemini = PLANNED_CLIENT_SPECS
        .iter()
        .find(|spec| spec.id == "gemini_cli")
        .expect("Gemini spec");
    let gemini_copy = format!(
        "{} {}",
        gemini.setup_hint,
        gemini.automation_gates.join(" ")
    );
    assert!(gemini_copy.contains("sibling rollback backups"));
    assert!(!gemini_copy.contains("sidecar evidence"));
}

#[test]
fn editor_settings_discovery_finds_user_settings_without_writing() {
    let root = unique_temp_dir("editor-settings-discovery");
    let cursor_root = root.join("Cursor");
    let windsurf_root = root.join("Windsurf");
    fs::create_dir_all(cursor_root.join("User")).expect("create cursor user");
    fs::create_dir_all(windsurf_root.join("profiles").join("User"))
        .expect("create windsurf profile");
    let cursor_settings = cursor_root.join("User").join("settings.json");
    let windsurf_settings = windsurf_root
        .join("profiles")
        .join("User")
        .join("settings.jsonc");
    fs::write(&cursor_settings, "{}").expect("write cursor settings");
    fs::write(&windsurf_settings, "{}").expect("write windsurf settings");

    let discovered =
        super::super::discover_editor_settings_files(&[cursor_root.clone(), windsurf_root.clone()]);

    assert!(discovered.contains(&cursor_settings));
    assert!(discovered.contains(&windsurf_settings));
    let _ = fs::remove_dir_all(root);
}
