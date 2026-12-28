use super::super::*;
use super::*;
use serde_json::json;

#[test]
fn gemini_compatibility_evidence_reports_version_config_and_managed_routing() {
    let report = super::super::PlannedCliCompatibilityReport {
            label: "Gemini",
            binary_path: Some(PathBuf::from("/opt/homebrew/bin/gemini")),
            version: Some("gemini 0.2.1".to_string()),
            config_surfaces: vec![PathBuf::from("/Users/test/.gemini")],
            routing_blocker:
                "Managed shell/base-url routing uses Switchboard-owned shell blocks, sibling rollback backups, Doctor verification, rollback, and Off mode cleanup.",
        };

    let evidence = super::super::planned_cli_compatibility_evidence(&report).join(" ");

    assert!(evidence.contains("Gemini binary: /opt/homebrew/bin/gemini"));
    assert!(evidence.contains("Gemini version: gemini 0.2.1"));
    assert!(evidence.contains("Gemini config surface: /Users/test/.gemini"));
    assert!(evidence.contains("Managed shell/base-url routing"));
    assert!(evidence.contains("sibling rollback backups"));
    assert!(!evidence.contains("sidecar evidence"));
    assert!(evidence.contains("Doctor verification"));
    assert!(evidence.contains("backup"));
    assert!(evidence.contains("rollback"));
    assert!(evidence.contains("Off mode cleanup"));
}

#[test]
// lifecycle-intent: detect
fn opencode_compatibility_evidence_reports_version_config_and_managed_routing() {
    let report = super::super::PlannedCliCompatibilityReport {
            label: "OpenCode",
            binary_path: Some(PathBuf::from("/opt/homebrew/bin/opencode")),
            version: Some("opencode 1.0.0".to_string()),
            config_surfaces: vec![PathBuf::from("/Users/test/.config/opencode")],
            routing_blocker:
                "Managed provider routing uses the active OpenCode config path with backup, Doctor verification, rollback, and Off mode cleanup.",
        };

    let evidence = super::super::planned_cli_compatibility_evidence(&report).join(" ");

    assert!(evidence.contains("OpenCode binary: /opt/homebrew/bin/opencode"));
    assert!(evidence.contains("OpenCode version: opencode 1.0.0"));
    assert!(evidence.contains("OpenCode config surface: /Users/test/.config/opencode"));
    assert!(evidence.contains("Managed provider routing"));
    assert!(evidence.contains("active OpenCode config path"));
    assert!(evidence.contains("Doctor verification"));
    assert!(evidence.contains("backup"));
    assert!(evidence.contains("rollback"));
    assert!(evidence.contains("Off mode cleanup"));
}

#[test]
// lifecycle-intent: detect
fn grok_compatibility_evidence_reports_model_account_blocker() {
    let report = super::super::PlannedCliCompatibilityReport {
            label: "Grok / xAI",
            binary_path: Some(PathBuf::from("/opt/homebrew/bin/xai")),
            version: Some("xai 0.4.0".to_string()),
            config_surfaces: vec![PathBuf::from("/Users/test/.config/xai")],
            routing_blocker:
                "Provider routing blocked until model/account guardrails, backup, verify, rollback, and Off mode cleanup exist.",
        };

    let evidence = super::super::planned_cli_compatibility_evidence(&report).join(" ");

    assert!(evidence.contains("Grok / xAI binary: /opt/homebrew/bin/xai"));
    assert!(evidence.contains("Grok / xAI version: xai 0.4.0"));
    assert!(evidence.contains("Grok / xAI config surface: /Users/test/.config/xai"));
    assert!(evidence.contains("model/account guardrails"));
    assert!(evidence.contains("backup"));
    assert!(evidence.contains("verify"));
    assert!(evidence.contains("rollback"));
    assert!(evidence.contains("Off mode cleanup"));
}

#[test]
// lifecycle-intent: detect
fn aider_compatibility_evidence_reports_environment_wrapper_blocker() {
    let report = super::super::PlannedCliCompatibilityReport {
            label: "Aider",
            binary_path: Some(PathBuf::from("/opt/homebrew/bin/aider")),
            version: Some("aider 0.84.0".to_string()),
            config_surfaces: vec![PathBuf::from("/Users/test/.aider.conf.yml")],
            routing_blocker:
                "Provider routing blocked until reversible environment wrapper, backup, verify, rollback, and Off mode cleanup exist.",
        };

    let evidence = super::super::planned_cli_compatibility_evidence(&report).join(" ");

    assert!(evidence.contains("Aider binary: /opt/homebrew/bin/aider"));
    assert!(evidence.contains("Aider version: aider 0.84.0"));
    assert!(evidence.contains("Aider config surface: /Users/test/.aider.conf.yml"));
    assert!(evidence.contains("reversible environment wrapper"));
    assert!(evidence.contains("backup"));
    assert!(evidence.contains("verify"));
    assert!(evidence.contains("rollback"));
    assert!(evidence.contains("Off mode cleanup"));
}

#[test]
// lifecycle-intent: detect
fn goose_compatibility_evidence_reports_mcp_handoff_blocker() {
    let report = super::super::PlannedCliCompatibilityReport {
            label: "Goose",
            binary_path: Some(PathBuf::from("/opt/homebrew/bin/goose")),
            version: Some("goose 1.2.0".to_string()),
            config_surfaces: vec![PathBuf::from("/Users/test/.config/goose")],
            routing_blocker:
                "Provider routing blocked until MCP handoff shape, backup, verify, rollback, and Off mode cleanup exist.",
        };

    let evidence = super::super::planned_cli_compatibility_evidence(&report).join(" ");

    assert!(evidence.contains("Goose binary: /opt/homebrew/bin/goose"));
    assert!(evidence.contains("Goose version: goose 1.2.0"));
    assert!(evidence.contains("Goose config surface: /Users/test/.config/goose"));
    assert!(evidence.contains("MCP handoff shape"));
    assert!(evidence.contains("backup"));
    assert!(evidence.contains("verify"));
    assert!(evidence.contains("rollback"));
    assert!(evidence.contains("Off mode cleanup"));
}

#[test]
fn qwen_compatibility_evidence_reports_managed_sidecar_lifecycle() {
    let report = super::super::PlannedCliCompatibilityReport {
            label: "Qwen Code",
            binary_path: Some(PathBuf::from("/opt/homebrew/bin/qwen-code")),
            version: Some("qwen-code 0.9.0".to_string()),
            config_surfaces: vec![PathBuf::from("/Users/test/.qwen")],
            routing_blocker:
                "Managed sidecar routing-intent setup uses a Switchboard-owned config marker with Doctor verification, rollback, and Off mode cleanup while model/account choices remain manual.",
        };

    let evidence = super::super::planned_cli_compatibility_evidence(&report).join(" ");

    assert!(evidence.contains("Qwen Code binary: /opt/homebrew/bin/qwen-code"));
    assert!(evidence.contains("Qwen Code version: qwen-code 0.9.0"));
    assert!(evidence.contains("Qwen Code config surface: /Users/test/.qwen"));
    assert!(evidence.contains("Managed sidecar routing-intent setup"));
    assert!(evidence.contains("Switchboard-owned config marker"));
    assert!(evidence.contains("Doctor verification"));
    assert!(evidence.contains("rollback"));
    assert!(evidence.contains("Off mode cleanup"));
}

#[test]
// lifecycle-intent: detect
fn amazon_q_compatibility_evidence_reports_managed_sidecar_lifecycle() {
    let report = super::super::PlannedCliCompatibilityReport {
            label: "Amazon Q",
            binary_path: Some(PathBuf::from("/opt/homebrew/bin/q")),
            version: Some("q 1.11.0".to_string()),
            config_surfaces: vec![PathBuf::from("/Users/test/.aws/amazonq")],
            routing_blocker:
                "Managed sidecar routing-intent setup uses a Switchboard-owned config marker with Doctor verification, rollback, and Off mode cleanup while AWS auth, provider, and workspace choices remain manual.",
        };

    let evidence = super::super::planned_cli_compatibility_evidence(&report).join(" ");

    assert!(evidence.contains("Amazon Q binary: /opt/homebrew/bin/q"));
    assert!(evidence.contains("Amazon Q version: q 1.11.0"));
    assert!(evidence.contains("Amazon Q config surface: /Users/test/.aws/amazonq"));
    assert!(evidence.contains("Managed sidecar routing-intent setup"));
    assert!(evidence.contains("Switchboard-owned config marker"));
    assert!(evidence.contains("Doctor verification"));
    assert!(evidence.contains("rollback"));
    assert!(evidence.contains("Off mode cleanup"));
}

#[test]
// lifecycle-intent: detect
fn gemini_detection_reports_managed_routing_lifecycle() {
    let mut status = ClientStatus {
        id: "gemini_cli".into(),
        name: "Gemini CLI".into(),
        installed: true,
        configured: false,
        health: ClientHealth::Attention,
        notes: vec!["Detected at /opt/homebrew/bin/gemini".into()],
    };

    super::super::append_gemini_manual_routing_note(&mut status);

    let notes = status.notes.join(" ");
    assert!(notes.contains("Gemini routing is managed"));
    assert!(notes.contains("reversible shell/base-url exports"));
    assert!(notes.contains("Doctor verification"));
    assert!(notes.contains("backup"));
    assert!(notes.contains("rollback"));
    assert!(notes.contains("Off mode cleanup"));
}

#[test]
fn parse_json_object_accepts_json5_but_rejects_non_objects() {
    let parsed = parse_json_object(
        "{ unquoted: 'value', trailing: true, }",
        Path::new("settings.json"),
    )
    .expect("json5 object should parse");
    assert_eq!(
        parsed.get("unquoted").and_then(|value| value.as_str()),
        Some("value")
    );
    assert_eq!(
        parsed.get("trailing").and_then(|value| value.as_bool()),
        Some(true)
    );

    let err = parse_json_object("[]", Path::new("settings.json")).expect_err("arrays are rejected");
    assert!(err
        .to_string()
        .contains("must contain a top-level JSON object"));
}

#[test]
fn setup_aliases_map_to_current_primary_ids() {
    assert_eq!(normalized_setup_id("codex"), "codex_cli");
    assert_eq!(normalized_setup_id("codex_gui"), "codex_cli");
    assert_eq!(normalized_setup_id("vscode"), "claude_code");
    assert_eq!(normalized_setup_id("claude_code"), "claude_code");
}

#[test]
fn shell_double_quote_escapes_shell_sensitive_characters() {
    let escaped = shell_double_quote("path with spaces/$HOME/\"quoted\"`cmd`\\tail");
    assert_eq!(
        escaped,
        "path with spaces/\\$HOME/\\\"quoted\\\"\\`cmd\\`\\\\tail"
    );
}

#[test]
fn shell_targets_include_profile_and_rc_for_supported_shells() {
    let zsh_targets = default_shell_targets_for_family(crate::client_paths::ShellFamily::Zsh);
    let bash_targets = default_shell_targets_for_family(crate::client_paths::ShellFamily::Bash);

    assert!(zsh_targets.iter().any(|path| path.ends_with(".zprofile")));
    assert!(zsh_targets.iter().any(|path| path.ends_with(".zshrc")));
    assert!(bash_targets.iter().any(|path| {
        path.ends_with(".bash_profile")
            || path.ends_with(".bash_login")
            || path.ends_with(".profile")
    }));
    assert!(bash_targets.iter().any(|path| path.ends_with(".bashrc")));
}

#[test]
fn serialize_paths_dedupes_repeated_entries() {
    let serialized = serialize_paths(&[
        PathBuf::from("/Users/test/.zprofile"),
        PathBuf::from("/Users/test/.zprofile"),
        PathBuf::from("/Users/test/.zshrc"),
    ]);

    assert_eq!(
        serialized,
        vec![
            "/Users/test/.zprofile".to_string(),
            "/Users/test/.zshrc".to_string()
        ]
    );
}

#[test]
fn generated_rtk_hook_uses_escaped_paths_and_rewrite_reason() {
    let hook = build_headroom_rtk_hook(
        Path::new("/tmp/head room/bin/rtk"),
        Path::new("/tmp/head room/runtime/$python"),
    );

    assert!(hook.contains("HEADROOM_RTK=\"/tmp/head room/bin/rtk\""));
    assert!(hook.contains("HEADROOM_PYTHON=\"/tmp/head room/runtime/\\$python\""));
    assert!(hook.contains("Headroom RTK auto-rewrite"));
    assert!(hook.contains("\"updatedInput\": updated"));
}

#[test]
fn generated_markitdown_hook_escapes_paths_and_redirects_read() {
    let hook = build_headroom_markitdown_hook(
        Path::new("/tmp/head room/venv/bin/markitdown"),
        Path::new("/tmp/head room/venv/bin/$python"),
    );

    assert!(hook.contains("HEADROOM_MARKITDOWN=\"/tmp/head room/venv/bin/markitdown\""));
    assert!(hook.contains("HEADROOM_PYTHON=\"/tmp/head room/venv/bin/\\$python\""));
    // Scoped to PDF only (Office is handled by the nudge, not the hook),
    // redirects via updatedInput, and fails open.
    assert!(hook.contains("ALLOWED = {\".pdf\"}"));
    assert!(!hook.contains(".docx"));
    assert!(hook.contains("updated[\"file_path\"] = out"));
    assert!(hook.contains("\"updatedInput\": updated"));
    assert!(hook.contains("Headroom MarkItDown conversion"));
    assert!(hook.contains("sys.exit(0)"));
}

#[test]
fn disabling_markitdown_marker_leaves_rtk_hook_intact() {
    let root = unique_temp_dir("headroom-strip-markitdown");
    fs::create_dir_all(&root).expect("create root");
    let settings = root.join("settings.json");
    fs::write(
            &settings,
            serde_json::to_string_pretty(&json!({
                "hooks": {
                    "PreToolUse": [
                        { "matcher": "Bash", "hooks": [{ "type": "command", "command": "/h/headroom-rtk-rewrite.sh" }] },
                        { "matcher": "Read", "hooks": [{ "type": "command", "command": "/h/headroom-markitdown-read.sh" }] }
                    ]
                }
            }))
            .unwrap(),
        )
        .expect("write settings");

    let changed =
        remove_pre_tool_use_markers(&settings, &["headroom-markitdown-read.sh"]).expect("strip");
    assert!(changed);

    let after: serde_json::Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    let entries = after["hooks"]["PreToolUse"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entry_contains_hook(&entries[0], "headroom-rtk-rewrite.sh"));
}

#[test]
fn markitdown_office_nudge_points_at_the_shim_and_skips_pdf() {
    let nudge = build_markitdown_office_nudge(Path::new("/h/bin/markitdown"));
    assert!(nudge.contains("/h/bin/markitdown <path>"));
    assert!(nudge.contains(".docx"));
    assert!(nudge.contains("PDFs are handled automatically"));
}

#[test]
fn markitdown_codex_nudge_covers_pdf_and_office() {
    let nudge = build_markitdown_codex_nudge(Path::new("/h/bin/markitdown"));
    assert!(nudge.contains("/h/bin/markitdown <path>"));
    // Codex has no hook, so PDF is covered by the CLI nudge too.
    assert!(nudge.contains(".pdf"));
    assert!(nudge.contains(".docx"));
}

#[test]
fn hook_detection_finds_nested_hook_commands() {
    let hook_path = "/Users/test/.claude/hooks/headroom-rtk-rewrite.sh";
    let content = json!({
        "hooks": {
            "PreToolUse": [
                {
                    "matcher": "bash",
                    "hooks": [
                        { "type": "command", "command": hook_path }
                    ]
                }
            ]
        }
    });

    assert!(claude_hook_present_in_value(&content, hook_path));
    assert!(entry_contains_hook(
        &content["hooks"]["PreToolUse"][0],
        "headroom-rtk-rewrite.sh"
    ));
    assert!(!entry_contains_hook(
        &json!({ "hooks": [] }),
        "headroom-rtk-rewrite.sh"
    ));
}

#[test]
fn nvm_binary_candidates_include_installed_versions() {
    let home = unique_temp_dir("headroom-nvm-detect");
    let version_bin = home
        .join(".nvm")
        .join("versions")
        .join("node")
        .join("v22.17.1")
        .join("bin");
    fs::create_dir_all(&version_bin).expect("create nvm bin");
    fs::write(version_bin.join("claude"), "").expect("write fake claude binary");

    let candidates = nvm_binary_candidates(&home, &["claude"]);

    assert!(candidates
        .iter()
        .any(|candidate| candidate == &version_bin.join("claude")));

    let _ = fs::remove_dir_all(home);
}

#[test]
fn path_lookup_scans_supplied_entries() {
    let home = unique_temp_dir("headroom-path-detect");
    let bin_dir = home.join("custom-bin");
    fs::create_dir_all(&bin_dir).expect("create custom bin");
    fs::write(bin_dir.join("claude"), "").expect("write fake claude binary");

    let detected = find_on_path_entries(vec![bin_dir.clone()], &["claude"]);

    assert_eq!(detected, Some(bin_dir.join("claude")));

    let _ = fs::remove_dir_all(home);
}

#[test]
fn claude_user_state_detection_accepts_settings_or_projects() {
    let home = unique_temp_dir("headroom-claude-home");
    let claude_root = home.join(".claude");
    fs::create_dir_all(&claude_root).expect("create claude root");
    assert!(!claude_code_user_state_exists(&home));

    fs::write(claude_root.join("settings.json"), "{}").expect("write settings");
    assert!(claude_code_user_state_exists(&home));

    let _ = fs::remove_dir_all(home);
}
