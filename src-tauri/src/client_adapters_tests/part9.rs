use super::super::*;
use super::*;
use serde_json::json;

#[test]
#[serial_test::serial]
fn verify_claude_code_passes_when_rtk_deliberately_disabled() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();
    fs::create_dir_all(home.path().join(".claude")).unwrap();
    fs::write(
        home.path().join(".claude").join("settings.json"),
        r#"{"hooks": {}}"#,
    )
    .unwrap();

    super::super::apply_client_setup("claude_code").expect("apply_client_setup succeeds");

    // User turns RTK off: this strips the RTK PATH block + hook but leaves
    // ANTHROPIC_BASE_URL routing intact, and persists the opt-out.
    super::super::set_rtk_enabled(false, home.path(), home.path()).expect("disable RTK");

    let hook_path = home
        .path()
        .join(".claude")
        .join("hooks")
        .join("headroom-rtk-rewrite.sh");
    assert!(!hook_path.exists(), "RTK hook removed when RTK disabled");

    // Routing config is still present, so Claude Code must verify green
    // even though the RTK pieces are gone.
    let verification =
        super::super::verify_client_setup("claude_code").expect("verify_client_setup succeeds");
    assert!(
        verification.verified,
        "claude_code verifies on routing alone when RTK is disabled, failures: {:?}",
        verification.failures
    );
    assert!(
        verification.failures.iter().all(|f| !f.contains("RTK")),
        "no RTK failures reported when RTK is disabled, got: {:?}",
        verification.failures
    );
}

#[test]
#[serial_test::serial]
fn verify_claude_code_passes_when_rtk_not_installed() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();
    fs::create_dir_all(home.path().join(".claude")).unwrap();
    fs::write(
        home.path().join(".claude").join("settings.json"),
        r#"{"hooks": {}}"#,
    )
    .unwrap();

    // Clean install with RTK auto-install removed: routing is configured but
    // the managed RTK binary was never dropped on disk and the user never
    // toggled RTK off (rtk_disabled stays false). Claude Code must still
    // verify green on routing alone.
    super::super::apply_client_setup("claude_code").expect("apply_client_setup succeeds");

    assert!(
        !super::super::default_headroom_rtk_path().exists(),
        "RTK binary must be absent for this test"
    );
    let state = super::super::load_setup_state();
    assert!(
        !state.rtk_disabled,
        "rtk_disabled stays false when untoggled"
    );

    let verification =
        super::super::verify_client_setup("claude_code").expect("verify_client_setup succeeds");
    assert!(
        verification.verified,
        "claude_code verifies on routing alone when RTK isn't installed, failures: {:?}",
        verification.failures
    );
    assert!(
        verification.failures.iter().all(|f| !f.contains("RTK")),
        "no RTK failures reported when RTK isn't installed, got: {:?}",
        verification.failures
    );
}

#[test]
#[serial_test::serial]
fn ensure_rtk_integrations_writes_codex_nudge_and_disable_removes_it() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();
    fs::create_dir_all(home.path().join(".claude")).unwrap();
    fs::write(home.path().join(".claude").join("settings.json"), "{}").unwrap();

    // Mark Codex as a configured client so the AGENTS.md nudge path runs.
    let mut state = super::super::load_setup_state();
    state
        .configured_clients
        .insert("codex_cli".into(), "now".into());
    super::super::write_setup_state(&state).unwrap();

    // Fake managed rtk + python binaries so the binary-present guard passes.
    let bin_dir = home.path().join("managed-bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let rtk = bin_dir.join("rtk");
    fs::write(&rtk, "#!/bin/sh\n").unwrap();
    let python = bin_dir.join("python3");
    fs::write(&python, "#!/bin/sh\n").unwrap();

    super::super::ensure_rtk_integrations(&rtk, &python).expect("ensure_rtk_integrations");

    let agents = home.path().join(".codex").join("AGENTS.md");
    let body = fs::read_to_string(&agents).expect("AGENTS.md written");
    assert!(
        body.contains("Headroom RTK"),
        "nudge heading present: {body}"
    );
    assert!(
        body.contains(&rtk.display().to_string()),
        "nudge references the managed rtk path: {body}"
    );

    // Disabling RTK must remove the managed block.
    super::super::set_rtk_enabled(false, &rtk, &python).expect("disable rtk");
    let after = fs::read_to_string(&agents).unwrap_or_default();
    assert!(
        !after.contains("Headroom RTK"),
        "nudge removed on disable: {after}"
    );
}

#[test]
#[serial_test::serial]
fn apply_claude_code_is_byte_idempotent() {
    // Regression: a second apply used to add blank-line padding between
    // managed blocks, so byte-exact idempotency now holds and is
    // asserted here.
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();
    seed_installed_rtk();

    super::super::apply_client_setup("claude_code").expect("first apply");
    let zshrc_after_first = fs::read_to_string(home.path().join(".zshrc")).unwrap();
    let zshenv_after_first = fs::read_to_string(home.path().join(".zshenv")).unwrap();
    let settings_after_first =
        fs::read_to_string(home.path().join(".claude").join("settings.json")).unwrap();
    let hook_after_first = fs::read_to_string(
        home.path()
            .join(".claude")
            .join("hooks")
            .join("headroom-rtk-rewrite.sh"),
    )
    .unwrap();

    super::super::apply_client_setup("claude_code").expect("second apply");
    let zshrc_after_second = fs::read_to_string(home.path().join(".zshrc")).unwrap();
    let zshenv_after_second = fs::read_to_string(home.path().join(".zshenv")).unwrap();
    let settings_after_second =
        fs::read_to_string(home.path().join(".claude").join("settings.json")).unwrap();
    let hook_after_second = fs::read_to_string(
        home.path()
            .join(".claude")
            .join("hooks")
            .join("headroom-rtk-rewrite.sh"),
    )
    .unwrap();

    assert_eq!(zshrc_after_first, zshrc_after_second, "zshrc byte-stable");
    assert_eq!(
        zshenv_after_first, zshenv_after_second,
        "zshenv byte-stable"
    );
    assert_eq!(
        settings_after_first, settings_after_second,
        "settings.json byte-stable"
    );
    assert_eq!(
        hook_after_first, hook_after_second,
        "hook script byte-stable"
    );

    // Sanity: each managed block still appears exactly once.
    let combined = format!("{zshrc_after_second}\n{zshenv_after_second}");
    assert_eq!(
        combined
            .matches("# >>> ai-switchboard:claude_code >>>")
            .count(),
        1
    );
    assert_eq!(
        combined
            .matches("# >>> ai-switchboard:managed_rtk >>>")
            .count(),
        1
    );
}

#[test]
#[serial_test::serial]
// lifecycle-intent: rollback,off
fn disable_then_clear_claude_code_removes_traces() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();
    seed_installed_rtk();

    super::super::apply_client_setup("claude_code").expect("apply");
    let hook_path = home
        .path()
        .join(".claude")
        .join("hooks")
        .join("headroom-rtk-rewrite.sh");
    assert!(hook_path.exists(), "hook present after apply");

    super::super::disable_client_setup("claude_code").expect("disable");

    // Hook script removed.
    assert!(!hook_path.exists(), "hook removed after disable");

    // Shell blocks removed.
    let zshrc = fs::read_to_string(home.path().join(".zshrc")).unwrap();
    let zshenv = fs::read_to_string(home.path().join(".zshenv")).unwrap();
    let combined = format!("{zshrc}\n{zshenv}");
    assert!(
        !combined.contains("ANTHROPIC_BASE_URL=http://127.0.0.1:6767"),
        "ANTHROPIC_BASE_URL export removed, got:\n{combined}"
    );

    // settings.json no longer points env at the proxy and no longer carries
    // the Headroom hook entry.
    let settings = read_settings_json(&home.path().join(".claude").join("settings.json"));
    assert!(
        settings["env"]["ANTHROPIC_BASE_URL"].is_null(),
        "ANTHROPIC_BASE_URL stripped from settings.json env, got: {settings}"
    );
    let still_has_headroom_hook =
        claude_hook_present_in_value(&settings, "headroom-rtk-rewrite.sh");
    assert!(
        !still_has_headroom_hook,
        "Headroom hook entry stripped from settings.json, got: {settings}"
    );

    // clear_client_setups runs disable across all clients without error,
    // and the setup state file is left without a `claude_code` entry.
    super::super::clear_client_setups().expect("clear");
    let post = super::super::load_setup_state();
    assert!(
        post.configured_clients.get("claude_code").is_none(),
        "claude_code dropped from configured_clients, got: {:?}",
        post.configured_clients
    );
}

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,apply,verify,off
fn apply_then_verify_then_disable_codex_round_trip() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();

    let result = super::super::apply_client_setup("codex").expect("apply_client_setup succeeds");
    assert!(result.applied);
    assert_eq!(result.client_id, "codex");

    // Managed provider block lands in ~/.codex/config.toml.
    let config_toml = home.path().join(".codex").join("config.toml");
    let toml = fs::read_to_string(&config_toml).expect("codex config.toml written");
    assert!(
        toml.contains("# >>> ai-switchboard:codex_cli >>>"),
        "managed marker present, got:\n{toml}"
    );
    assert!(
        toml.contains("model_provider = \"headroom\""),
        "model_provider set, got:\n{toml}"
    );
    assert!(
        toml.contains("base_url = \"http://127.0.0.1:6767/v1\""),
        "provider base_url points at proxy, got:\n{toml}"
    );
    // No ~/.codex/auth.json in this test ⇒ not ChatGPT-OAuth ⇒ the flag is
    // omitted (it would force an OpenAI OAuth login for API-key users, #406).
    assert!(
        !toml.contains("requires_openai_auth"),
        "requires_openai_auth must NOT be written without ChatGPT auth, got:\n{toml}"
    );

    // OPENAI_BASE_URL exported from a managed shell block.
    let zshrc = fs::read_to_string(home.path().join(".zshrc")).unwrap();
    let zshenv = fs::read_to_string(home.path().join(".zshenv")).unwrap();
    let combined = format!("{zshrc}\n{zshenv}");
    assert!(
        combined.contains("OPENAI_BASE_URL=http://127.0.0.1:6767/v1"),
        "OPENAI_BASE_URL exported from a managed shell block, got:\n{combined}"
    );

    // verify_client_setup reports the configured checks and passes.
    let verification =
        super::super::verify_client_setup("codex").expect("verify_client_setup succeeds");
    assert_eq!(verification.client_id, "codex");
    assert!(
        verification.failures.is_empty(),
        "no verification failures, got: {:?}",
        verification.failures
    );
    assert!(
        verification
            .checks
            .iter()
            .any(|c| c.contains("config.toml")),
        "verification reports the toml check, got: {:?}",
        verification.checks
    );

    // Disable strips both the toml block and the shell export.
    super::super::disable_client_setup("codex").expect("disable_client_setup succeeds");
    let toml_after = fs::read_to_string(&config_toml).unwrap_or_default();
    assert!(
        !toml_after.contains("# >>> ai-switchboard:codex_cli >>>"),
        "managed block removed on disable, got:\n{toml_after}"
    );
    let combined_after = format!(
        "{}\n{}",
        fs::read_to_string(home.path().join(".zshrc")).unwrap(),
        fs::read_to_string(home.path().join(".zshenv")).unwrap(),
    );
    assert!(
        !combined_after.contains("OPENAI_BASE_URL=http://127.0.0.1:6767/v1"),
        "shell export removed on disable, got:\n{combined_after}"
    );
}

#[test]
#[serial_test::serial]
fn verify_codex_accepts_config_provider_without_shell_export() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();
    super::super::apply_client_setup("codex").expect("apply_client_setup succeeds");
    for shell_profile in [
        ".zshrc",
        ".zshenv",
        ".zprofile",
        ".bashrc",
        ".bash_profile",
        ".profile",
    ] {
        fs::write(home.path().join(shell_profile), "# user shell profile\n").unwrap();
    }

    let verification =
        super::super::verify_client_setup("codex").expect("verify_client_setup succeeds");
    assert!(
        verification.failures.is_empty(),
        "config-provider-only routing should pass, got: {:?}",
        verification.failures
    );
    assert!(
        verification
            .checks
            .iter()
            .any(|check| check.contains("config.toml provider routing is active")),
        "verification should report config-only routing evidence, got: {:?}",
        verification.checks
    );
}

#[test]
#[serial_test::serial]
fn apply_codex_is_byte_idempotent() {
    let home = TestHome::new();
    fs::write(home.path().join(".zshrc"), "# user zshrc\n").unwrap();
    fs::write(home.path().join(".zshenv"), "# user zshenv\n").unwrap();

    super::super::apply_client_setup("codex").expect("first apply");
    let config_toml = home.path().join(".codex").join("config.toml");
    let toml_first = fs::read_to_string(&config_toml).unwrap();
    let zshenv_first = fs::read_to_string(home.path().join(".zshenv")).unwrap();

    super::super::apply_client_setup("codex").expect("second apply");
    let toml_second = fs::read_to_string(&config_toml).unwrap();
    let zshenv_second = fs::read_to_string(home.path().join(".zshenv")).unwrap();

    assert_eq!(toml_first, toml_second, "config.toml byte-stable");
    assert_eq!(zshenv_first, zshenv_second, "zshenv byte-stable");
    assert_eq!(
        toml_second
            .matches("# >>> ai-switchboard:codex_cli >>>")
            .count(),
        1,
        "managed block appears exactly once"
    );
}
