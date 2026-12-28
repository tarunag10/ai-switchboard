use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    claude_hook_present_in_value, configure_claude_settings_env, configure_vscode_settings,
    ensure_claude_settings_hook, entry_contains_hook, remove_claude_settings_env,
    remove_pre_tool_use_markers, remove_vscode_connector_keys, strip_headroom_hook_from_settings,
};
use crate::client_provider_configs::HEADROOM_ANTHROPIC_BASE_URL;

const HEADROOM_PROXY_URL: &str = "http://127.0.0.1:6767";

struct HomeGuard {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    prev_home: Option<OsString>,
    prev_xdg: Option<OsString>,
}

impl HomeGuard {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("temp home");
        let home = tmp.path().to_path_buf();
        let prev_home = std::env::var_os("HOME");
        let prev_xdg = std::env::var_os("XDG_DATA_HOME");
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_DATA_HOME", home.join(".local").join("share"));
        HomeGuard {
            _tmp: tmp,
            home,
            prev_home,
            prev_xdg,
        }
    }

    fn path(&self) -> &Path {
        &self.home
    }

    fn settings_path(&self) -> PathBuf {
        self.home.join(".claude").join("settings.json")
    }

    fn write(&self, relative: &str, content: &str) -> PathBuf {
        let path = self.home.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&path, content).expect("write fixture");
        path
    }

    fn read_settings(&self) -> Value {
        let raw = fs::read_to_string(self.settings_path()).expect("read claude settings");
        serde_json::from_str(&raw).expect("parse claude settings")
    }
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        for (key, value) in [
            ("HOME", self.prev_home.take()),
            ("XDG_DATA_HOME", self.prev_xdg.take()),
        ] {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn vscode_settings_rel() -> &'static str {
    if cfg!(target_os = "linux") {
        ".config/Code/User/settings.json"
    } else {
        "Library/Application Support/Code/User/settings.json"
    }
}

#[test]
#[serial_test::serial]
fn configure_env_is_idempotent_and_preserves_unrelated_settings() {
    let home = HomeGuard::new();
    home.write(
        ".claude/settings.json",
        r#"{
  "model": "claude-sonnet-4-6",
  "env": { "KEEP_ME": "1" },
  "permissions": { "allow": ["Bash"] }
}"#,
    );

    let (changed, backups) =
        configure_claude_settings_env("ANTHROPIC_BASE_URL", HEADROOM_ANTHROPIC_BASE_URL)
            .expect("configure env");
    assert_eq!(changed.len(), 1);
    assert_eq!(backups.len(), 1);
    assert!(Path::new(&backups[0]).exists());

    let settings = home.read_settings();
    assert_eq!(settings["model"], "claude-sonnet-4-6");
    assert_eq!(settings["env"]["KEEP_ME"], "1");
    assert_eq!(
        settings["env"]["ANTHROPIC_BASE_URL"],
        HEADROOM_ANTHROPIC_BASE_URL
    );
    assert_eq!(settings["permissions"]["allow"][0], "Bash");

    let (changed_again, backups_again) =
        configure_claude_settings_env("ANTHROPIC_BASE_URL", HEADROOM_ANTHROPIC_BASE_URL)
            .expect("configure env again");
    assert!(changed_again.is_empty());
    assert!(backups_again.is_empty());
}

#[test]
#[serial_test::serial]
fn remove_env_only_removes_matching_value_and_prunes_empty_env() {
    let home = HomeGuard::new();
    home.write(
        ".claude/settings.json",
        &format!(
            r#"{{"env":{{"ANTHROPIC_BASE_URL":"{HEADROOM_ANTHROPIC_BASE_URL}","KEEP":"1"}}}}"#
        ),
    );

    // Non-matching expected value leaves the file untouched.
    remove_claude_settings_env("ANTHROPIC_BASE_URL", "http://127.0.0.1:1111")
        .expect("remove non-matching");

    let unchanged = home.read_settings();
    assert_eq!(
        unchanged["env"]["ANTHROPIC_BASE_URL"],
        HEADROOM_ANTHROPIC_BASE_URL
    );
    assert_eq!(unchanged["env"]["KEEP"], "1");

    remove_claude_settings_env("ANTHROPIC_BASE_URL", HEADROOM_ANTHROPIC_BASE_URL)
        .expect("remove matching");
    let removed = home.read_settings();
    assert_eq!(removed["env"]["KEEP"], "1");
    assert!(removed["env"].get("ANTHROPIC_BASE_URL").is_none());

    // Last env key: the env object itself is dropped.
    remove_claude_settings_env("KEEP", "1").expect("remove last env key");
    let pruned = home.read_settings();
    assert!(pruned.get("env").is_none());
}

#[test]
#[serial_test::serial]
fn configure_env_creates_settings_file_when_missing() {
    let home = HomeGuard::new();

    let (changed, backups) =
        configure_claude_settings_env("ANTHROPIC_BASE_URL", HEADROOM_ANTHROPIC_BASE_URL)
            .expect("configure env");
    assert_eq!(changed.len(), 1);
    assert!(backups.is_empty(), "no backup when no prior file existed");

    let settings = home.read_settings();
    assert_eq!(
        settings["env"]["ANTHROPIC_BASE_URL"],
        HEADROOM_ANTHROPIC_BASE_URL
    );
}

#[test]
#[serial_test::serial]
fn configure_vscode_settings_writes_claude_env_and_cleans_legacy_keys() {
    let home = HomeGuard::new();
    let legacy_path = home.write(
        vscode_settings_rel(),
        &format!(
            r#"{{
  "openai.baseUrl": "{HEADROOM_PROXY_URL}",
  "anthropic.baseUrl": "{HEADROOM_PROXY_URL}",
  "editor.fontSize": 14,
  "vendor.baseUrl": "{HEADROOM_PROXY_URL}"
}}"#
        ),
    );

    let (changed, backups) = configure_vscode_settings().expect("configure vscode");
    assert!(changed.iter().any(|path| path.ends_with("settings.json")));
    assert_eq!(changed.len(), 2, "claude settings + legacy vscode settings");
    assert_eq!(
        backups.len(),
        1,
        "only the pre-existing legacy settings is backed up"
    );

    let settings = home.read_settings();
    assert_eq!(
        settings["env"]["ANTHROPIC_BASE_URL"],
        HEADROOM_ANTHROPIC_BASE_URL
    );

    let legacy: Value =
        serde_json::from_str(&fs::read_to_string(&legacy_path).expect("read legacy"))
            .expect("parse legacy");
    assert!(legacy.get("openai.baseUrl").is_none());
    assert!(legacy.get("anthropic.baseUrl").is_none());
    assert_eq!(legacy["editor.fontSize"], 14);
    assert_eq!(legacy["vendor.baseUrl"], HEADROOM_PROXY_URL);
}

#[test]
#[serial_test::serial]
fn remove_vscode_connector_keys_restores_env_and_keeps_other_settings() {
    let home = HomeGuard::new();
    home.write(".claude/settings.json", r#"{"model":"claude-sonnet-4-6"}"#);
    let legacy_path = home.write(
        vscode_settings_rel(),
        &format!(r#"{{"openai.baseUrl":"{HEADROOM_PROXY_URL}","editor.fontSize":14}}"#),
    );

    configure_vscode_settings().expect("configure vscode");
    assert_eq!(
        home.read_settings()["env"]["ANTHROPIC_BASE_URL"],
        HEADROOM_ANTHROPIC_BASE_URL
    );

    remove_vscode_connector_keys().expect("remove vscode connector keys");
    let settings = home.read_settings();
    assert_eq!(settings["model"], "claude-sonnet-4-6");
    assert!(settings.get("env").is_none(), "env removed once empty");

    let legacy: Value =
        serde_json::from_str(&fs::read_to_string(&legacy_path).expect("read legacy"))
            .expect("parse legacy");
    assert!(legacy.get("openai.baseUrl").is_none());
    assert_eq!(legacy["editor.fontSize"], 14);
}

#[test]
#[serial_test::serial]
fn ensure_settings_hook_adds_once_and_replaces_marker_entry() {
    let home = HomeGuard::new();
    home.write(
        ".claude/settings.json",
        r#"{
  "hooks": {
    "PreToolUse": [
      { "matcher": "Edit", "hooks": [ { "type": "command", "command": "/user/unrelated.sh" } ] },
      { "matcher": "Bash", "hooks": [ { "type": "command", "command": "/old/headroom-rtk-rewrite.sh" } ] }
    ]
  }
}"#,
    );

    let new_hook = Path::new("/new/headroom-rtk-rewrite.sh");
    let (changed, backups) =
        ensure_claude_settings_hook(new_hook, "Bash", "headroom-rtk-rewrite.sh")
            .expect("ensure hook replaces marker");
    assert_eq!(changed.len(), 1);
    assert_eq!(backups.len(), 1);
    assert!(Path::new(&backups[0]).exists());

    let settings = home.read_settings();
    let entries = settings["hooks"]["PreToolUse"]
        .as_array()
        .expect("PreToolUse array");
    // Unrelated entry remains; the old marker entry was replaced rather than
    // duplicated (ensure only dedupes when command already matches).
    assert_eq!(entries.len(), 2);
    let commands: Vec<&str> = entries
        .iter()
        .flat_map(|entry| entry["hooks"].as_array().expect("hooks"))
        .filter_map(|hook| hook["command"].as_str())
        .collect();
    assert_eq!(commands.len(), 2);
    assert!(commands.contains(&"/user/unrelated.sh"));
    assert!(commands.contains(&"/new/headroom-rtk-rewrite.sh"));
    assert!(!commands.contains(&"/old/headroom-rtk-rewrite.sh"));
}

#[test]
#[serial_test::serial]
fn ensure_settings_hook_writes_new_hook_and_is_idempotent() {
    let home = HomeGuard::new();
    let hook = home
        .path()
        .join(".claude")
        .join("hooks")
        .join("headroom-rtk-rewrite.sh");

    let (changed, backups) = ensure_claude_settings_hook(&hook, "Bash", "headroom-rtk-rewrite.sh")
        .expect("ensure hook first");
    assert_eq!(changed.len(), 1);
    assert!(backups.is_empty());

    let hook_str = hook.to_str().expect("utf8 hook path");
    let settings = home.read_settings();
    assert!(claude_hook_present_in_value(&settings, hook_str));
    let entries = settings["hooks"]["PreToolUse"]
        .as_array()
        .expect("PreToolUse array");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["matcher"], "Bash");
    assert_eq!(entries[0]["hooks"][0]["command"], hook_str);

    let (changed_again, backups_again) =
        ensure_claude_settings_hook(&hook, "Bash", "headroom-rtk-rewrite.sh")
            .expect("ensure hook second");
    assert!(changed_again.is_empty());
    assert!(backups_again.is_empty());
}

#[test]
#[serial_test::serial]
fn strip_headroom_hook_prunes_empty_containers() {
    let home = HomeGuard::new();
    let settings_path = home.write(
        ".claude/settings.json",
        r#"{
  "hooks": {
    "PreToolUse": [
      { "matcher": "Bash", "hooks": [ { "type": "command", "command": "/bin/headroom-rtk-rewrite.sh" } ] },
      { "matcher": "Read", "hooks": [ { "type": "command", "command": "/bin/headroom-markitdown-read.sh" } ] }
    ]
  }
}"#,
    );

    assert!(strip_headroom_hook_from_settings(&settings_path).expect("strip hooks"));
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&settings_path).expect("read settings"))
            .expect("parse settings");
    assert!(
        settings.get("hooks").is_none(),
        "empty hooks container pruned"
    );

    // Second strip on the same file is a no-op.
    assert!(!strip_headroom_hook_from_settings(&settings_path).expect("strip again"));
    // Missing file is a no-op.
    assert!(
        !strip_headroom_hook_from_settings(&home.path().join("missing.json")).expect("missing")
    );

    // Removing one marker preserves unrelated entries and the PreToolUse array.
    let mixed = home.write(
        ".claude/mixed/settings.json",
        r#"{
  "hooks": {
    "PreToolUse": [
      { "matcher": "Bash", "hooks": [ { "type": "command", "command": "/bin/headroom-rtk-rewrite.sh" } ] },
      { "matcher": "Edit", "hooks": [ { "type": "command", "command": "/user/other.sh" } ] }
    ]
  }
}"#,
    );
    assert!(remove_pre_tool_use_markers(&mixed, &["headroom-rtk-rewrite.sh"]).expect("remove one"));
    let settings: Value = serde_json::from_str(&fs::read_to_string(&mixed).expect("read mixed"))
        .expect("parse mixed");
    let entries = settings["hooks"]["PreToolUse"]
        .as_array()
        .expect("PreToolUse retained");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["hooks"][0]["command"], "/user/other.sh");
}

#[test]
fn hook_value_helpers_detect_matching_entries() {
    let value: Value = serde_json::from_str(
        r#"{
  "hooks": {
    "PreToolUse": [
      { "matcher": "Bash", "hooks": [ { "type": "command", "command": "/bin/headroom-rtk-rewrite.sh" } ] }
    ]
  }
}"#,
    )
    .expect("parse fixture");

    assert!(claude_hook_present_in_value(
        &value,
        "/bin/headroom-rtk-rewrite.sh"
    ));
    assert!(!claude_hook_present_in_value(&value, "/bin/other.sh"));
    let entry = &value["hooks"]["PreToolUse"][0];
    assert!(entry_contains_hook(entry, "headroom-rtk-rewrite.sh"));
    assert!(!entry_contains_hook(entry, "headroom-markitdown-read.sh"));
    assert!(!entry_contains_hook(&serde_json::json!({}), "headroom"));
    assert!(!claude_hook_present_in_value(&serde_json::json!({}), "x"));
}
