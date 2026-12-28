use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::verify_client_setup;
use crate::client_codex_setup::configure_codex_provider_block;
use crate::client_provider_configs::{
    configure_grok_provider_config, configure_opencode_provider_config,
    configure_windsurf_provider_config, configure_zed_provider_config, remove_grok_provider_config,
    remove_windsurf_provider_config, remove_zed_provider_config, HEADROOM_ANTHROPIC_BASE_URL,
};
use crate::client_setup_sidecar::configure_planned_switchboard_sidecar;

const WRONG_ANTHROPIC_URL: &str = "http://127.0.0.1:9999";

/// Points HOME / XDG_DATA_HOME / SHELL / CODEX_HOME at a fresh tempdir and
/// restores them on drop. Tests are `#[serial_test::serial]` because these env
/// vars are process-wide.
struct HomeGuard {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    prev_home: Option<OsString>,
    prev_xdg: Option<OsString>,
    prev_continue: Option<OsString>,
    prev_shell: Option<OsString>,
    prev_codex: Option<OsString>,
}

impl HomeGuard {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("temp home");
        let home = tmp.path().to_path_buf();
        let prev_home = std::env::var_os("HOME");
        let prev_xdg = std::env::var_os("XDG_DATA_HOME");
        let prev_continue = std::env::var_os("CONTINUE_PATH_ROOT");
        let prev_shell = std::env::var_os("SHELL");
        let prev_codex = std::env::var_os("CODEX_HOME");
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_DATA_HOME", home.join(".local").join("share"));
        std::env::set_var("CONTINUE_PATH_ROOT", home.join(".continue"));
        std::env::set_var("SHELL", "/bin/zsh");
        std::env::remove_var("CODEX_HOME");
        HomeGuard {
            _tmp: tmp,
            home,
            prev_home,
            prev_xdg,
            prev_continue,
            prev_shell,
            prev_codex,
        }
    }

    fn path(&self) -> &Path {
        &self.home
    }

    fn write(&self, relative: &str, content: &str) {
        let path = self.home.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, content).expect("write fixture");
    }
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        for (key, value) in [
            ("HOME", self.prev_home.take()),
            ("XDG_DATA_HOME", self.prev_xdg.take()),
            ("CONTINUE_PATH_ROOT", self.prev_continue.take()),
            ("SHELL", self.prev_shell.take()),
            ("CODEX_HOME", self.prev_codex.take()),
        ] {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

#[test]
#[serial_test::serial]
fn verify_claude_code_missing_config_reports_failure() {
    let _home = HomeGuard::new();

    let verification = verify_client_setup("claude_code").expect("verify claude_code");
    assert_eq!(verification.client_id, "claude_code");
    assert!(!verification.verified);
    assert!(!verification.failures.is_empty());
    assert!(verification
        .failures
        .iter()
        .any(|message| message.contains("ANTHROPIC_BASE_URL was not found")));
}

#[test]
#[serial_test::serial]
fn verify_claude_code_accepts_settings_env() {
    let home = HomeGuard::new();
    home.write(
        ".claude/settings.json",
        &format!(r#"{{"env":{{"ANTHROPIC_BASE_URL":"{HEADROOM_ANTHROPIC_BASE_URL}"}}}}"#),
    );

    let verification = verify_client_setup("claude_code").expect("verify claude_code");
    assert!(
        verification.verified,
        "failures: {:?}",
        verification.failures
    );
    assert!(verification
        .checks
        .iter()
        .any(|message| message.contains("~/.claude/settings.json env.ANTHROPIC_BASE_URL")));
}

#[test]
#[serial_test::serial]
fn verify_claude_code_wrong_base_url_fails() {
    let home = HomeGuard::new();
    home.write(
        ".claude/settings.json",
        &format!(r#"{{"env":{{"ANTHROPIC_BASE_URL":"{WRONG_ANTHROPIC_URL}"}}}}"#),
    );

    let verification = verify_client_setup("claude_code").expect("verify claude_code");
    assert!(!verification.verified);
    assert!(verification
        .failures
        .iter()
        .any(|message| message.contains("ANTHROPIC_BASE_URL was not found")));
}

#[test]
#[serial_test::serial]
fn verify_vscode_delegates_to_claude_code() {
    let home = HomeGuard::new();
    home.write(
        ".claude/settings.json",
        &format!(r#"{{"env":{{"ANTHROPIC_BASE_URL":"{HEADROOM_ANTHROPIC_BASE_URL}"}}}}"#),
    );

    let verification = verify_client_setup("vscode").expect("verify vscode");
    assert_eq!(verification.client_id, "vscode");
    assert!(
        verification.verified,
        "failures: {:?}",
        verification.failures
    );
}

#[test]
#[serial_test::serial]
fn verify_codex_after_provider_block_configured() {
    let _home = HomeGuard::new();
    configure_codex_provider_block().expect("configure codex provider block");

    let verification = verify_client_setup("codex").expect("verify codex");
    assert!(
        verification.verified,
        "failures: {:?}",
        verification.failures
    );
    assert!(verification
        .checks
        .iter()
        .any(|message| message.contains("provider block in ~/.codex/config.toml")));

    // `codex_cli` is an alias for the same verification branch.
    let alias = verify_client_setup("codex_cli").expect("verify codex_cli");
    assert_eq!(alias.client_id, "codex_cli");
    assert!(alias.verified, "failures: {:?}", alias.failures);
}

#[test]
#[serial_test::serial]
fn verify_codex_missing_config_reports_both_failures() {
    let home = HomeGuard::new();
    home.write(
        ".codex/config.toml",
        "model_provider = \"openai\"\nopenai_base_url = \"https://api.openai.com/v1\"\n",
    );

    let verification = verify_client_setup("codex").expect("verify codex");
    assert!(!verification.verified);
    assert!(verification
        .failures
        .iter()
        .any(|message| message.contains("provider block was not found")));
    assert!(verification
        .failures
        .iter()
        .any(|message| message.contains("OPENAI_BASE_URL export was not found")));
}

#[test]
#[serial_test::serial]
fn verify_windsurf_round_trips_configure_and_remove() {
    let _home = HomeGuard::new();

    let before = verify_client_setup("windsurf").expect("verify windsurf before");
    assert!(!before.verified);
    assert!(before
        .failures
        .iter()
        .any(|message| message.contains("Windsurf managed routing config was not found")));

    configure_windsurf_provider_config().expect("configure windsurf");
    let after = verify_client_setup("windsurf").expect("verify windsurf after");
    assert!(after.verified, "failures: {:?}", after.failures);
    assert!(after
        .checks
        .iter()
        .any(|message| message.contains("Found Windsurf managed routing config")));

    remove_windsurf_provider_config().expect("remove windsurf");
    let removed = verify_client_setup("windsurf").expect("verify windsurf removed");
    assert!(!removed.verified);
}

#[test]
#[serial_test::serial]
fn verify_zed_round_trips_configure_and_remove() {
    let _home = HomeGuard::new();

    let before = verify_client_setup("zed_ai").expect("verify zed before");
    assert!(!before.verified);

    configure_zed_provider_config().expect("configure zed");
    let after = verify_client_setup("zed_ai").expect("verify zed after");
    assert!(after.verified, "failures: {:?}", after.failures);
    assert!(after
        .checks
        .iter()
        .any(|message| message.contains("Found Zed managed routing config")));

    remove_zed_provider_config().expect("remove zed");
    let removed = verify_client_setup("zed_ai").expect("verify zed removed");
    assert!(!removed.verified);
}

#[test]
#[serial_test::serial]
fn verify_opencode_requires_provider_and_sidecar() {
    let _home = HomeGuard::new();

    let before = verify_client_setup("opencode").expect("verify opencode before");
    assert!(!before.verified);
    assert!(before
        .failures
        .iter()
        .any(|message| message.contains("OpenCode provider headroom was not found")));
    assert!(before
        .failures
        .iter()
        .any(|message| message.contains("sidecar was not found")));

    configure_opencode_provider_config().expect("configure opencode provider");
    let provider_only = verify_client_setup("opencode").expect("verify provider only");
    assert!(!provider_only.verified, "sidecar is still missing");
    assert!(provider_only
        .checks
        .iter()
        .any(|message| message.contains("Found OpenCode provider headroom")));

    configure_planned_switchboard_sidecar("opencode").expect("configure opencode sidecar");
    let after = verify_client_setup("opencode").expect("verify opencode after");
    assert!(after.verified, "failures: {:?}", after.failures);
}

#[test]
#[serial_test::serial]
fn verify_grok_requires_endpoint_and_sidecar() {
    let _home = HomeGuard::new();

    let before = verify_client_setup("grok_cli").expect("verify grok before");
    assert!(!before.verified);
    assert!(before
        .failures
        .iter()
        .any(|message| message.contains("Grok endpoint routing was not found")));

    configure_grok_provider_config().expect("configure grok endpoint");
    configure_planned_switchboard_sidecar("grok_cli").expect("configure grok sidecar");
    let after = verify_client_setup("grok_cli").expect("verify grok after");
    assert!(after.verified, "failures: {:?}", after.failures);
    assert!(after
        .checks
        .iter()
        .any(|message| message.contains("Found Grok / xAI native endpoint routing")));

    remove_grok_provider_config().expect("remove grok endpoint");
    let removed = verify_client_setup("grok_cli").expect("verify grok removed");
    assert!(!removed.verified);
}

#[test]
fn verify_unknown_client_returns_error() {
    let error = verify_client_setup("definitely_unknown_client").expect_err("unknown client");
    assert!(error
        .to_string()
        .contains("Verification is not supported yet"));
}
