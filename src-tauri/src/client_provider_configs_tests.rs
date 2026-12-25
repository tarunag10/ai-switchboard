use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    configure_grok_provider_config, configure_opencode_provider_config,
    configure_windsurf_provider_config, configure_zed_provider_config, grok_marker_end,
    grok_marker_start, grok_next_provider_config, grok_provider_config_matches,
    opencode_provider_config_matches, remove_grok_provider_config, remove_opencode_provider_config,
    remove_windsurf_provider_config, remove_zed_provider_config, short_state_hash,
    windsurf_provider_config_matches, zed_provider_config_matches, HEADROOM_ANTHROPIC_BASE_URL,
    HEADROOM_OPENAI_BASE_URL, OPENCODE_HEADROOM_PROVIDER_ID,
};
use crate::client_paths::{
    grok_config_path, opencode_config_path, windsurf_config_path, zed_config_path,
};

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

    fn write(&self, path: &Path, content: &str) -> PathBuf {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, content).expect("write fixture");
        path.to_path_buf()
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

fn parse_json5(raw: &str) -> Value {
    json5::from_str(raw).expect("parse settings as JSON or JSON5")
}

#[test]
#[serial_test::serial]
fn windsurf_config_apply_match_idempotent_remove_round_trip() {
    let home = HomeGuard::new();
    let path = home.write(
        &windsurf_config_path(),
        r#"{
  // Windsurf settings allow comments.
  "editor.fontSize": 14,
  "anthropic.baseUrl": "https://old.example.com",
}"#,
    );

    let (changed, backups) = configure_windsurf_provider_config().expect("configure windsurf");
    assert_eq!(changed.len(), 1);
    assert_eq!(backups.len(), 1, "existing file backed up before edit");
    assert!(Path::new(&backups[0]).exists());
    assert!(windsurf_provider_config_matches().expect("matches after apply"));

    let after = parse_json5(&fs::read_to_string(&path).expect("read applied"));
    assert_eq!(after["editor.fontSize"], 14);
    assert_eq!(after["anthropic.baseUrl"], HEADROOM_ANTHROPIC_BASE_URL);

    let (changed_again, backups_again) =
        configure_windsurf_provider_config().expect("configure windsurf again");
    assert!(changed_again.is_empty(), "second apply is a no-op");
    assert!(backups_again.is_empty());

    let removed = remove_windsurf_provider_config().expect("remove windsurf");
    assert_eq!(removed.len(), 1);
    assert!(!windsurf_provider_config_matches().expect("matches after remove"));
    let restored = parse_json5(&fs::read_to_string(&path).expect("read removed"));
    assert_eq!(restored["editor.fontSize"], 14);
    assert!(restored.get("anthropic.baseUrl").is_none());
    assert!(restored.get("ai-switchboard:windsurf").is_none());
}

#[test]
#[serial_test::serial]
fn windsurf_remove_preserves_user_base_url_when_value_differs() {
    let home = HomeGuard::new();
    let path = home.write(
        &windsurf_config_path(),
        r#"{"anthropic.baseUrl":"https://user.example.com"}"#,
    );

    configure_windsurf_provider_config().expect("configure windsurf");
    assert!(windsurf_provider_config_matches().expect("matches"));

    // Simulate the user changing the URL after Switchboard applied: removal
    // must not delete the user's new value but should still drop markers.
    let mapped = parse_json5(&fs::read_to_string(&path).expect("read"));
    let mut root = mapped.as_object().cloned().expect("object");
    root.insert(
        "anthropic.baseUrl".to_string(),
        Value::String("https://user.example.com".into()),
    );
    fs::write(
        &path,
        serde_json::to_vec_pretty(&Value::Object(root)).unwrap(),
    )
    .unwrap();

    remove_windsurf_provider_config().expect("remove windsurf");
    let after = parse_json5(&fs::read_to_string(&path).expect("read removed"));
    assert_eq!(after["anthropic.baseUrl"], "https://user.example.com");
    assert!(after.get("ai-switchboard:windsurf").is_none());
}

#[test]
#[serial_test::serial]
fn zed_config_apply_match_remove_round_trip() {
    let home = HomeGuard::new();
    let path = home.write(
        &zed_config_path(),
        r#"{
  // Zed settings comments
  "theme": "One Dark",
}"#,
    );

    let (changed, backups) = configure_zed_provider_config().expect("configure zed");
    assert_eq!(changed.len(), 1);
    assert_eq!(backups.len(), 1);
    assert!(zed_provider_config_matches().expect("matches after apply"));

    let after = parse_json5(&fs::read_to_string(&path).expect("read applied"));
    assert_eq!(after["theme"], "One Dark");
    assert_eq!(after["anthropic.baseUrl"], HEADROOM_ANTHROPIC_BASE_URL);

    let (changed_again, _) = configure_zed_provider_config().expect("configure zed again");
    assert!(changed_again.is_empty());

    remove_zed_provider_config().expect("remove zed");
    assert!(!zed_provider_config_matches().expect("matches after remove"));
    let restored = parse_json5(&fs::read_to_string(&path).expect("read removed"));
    assert_eq!(restored["theme"], "One Dark");
    assert!(restored.get("anthropic.baseUrl").is_none());
}

#[test]
#[serial_test::serial]
fn opencode_config_apply_match_idempotent_remove_round_trip() {
    let home = HomeGuard::new();
    let path = home.write(
        &opencode_config_path(),
        r#"{
  // Existing OpenCode settings use JSON5.
  "theme": "opencode",
  "provider": {
    "openai": { "name": "User OpenAI", "options": { "baseURL": "https://api.openai.com/v1" } }
  },
}"#,
    );

    let (changed, backups) = configure_opencode_provider_config().expect("configure opencode");
    assert_eq!(changed.len(), 1);
    assert_eq!(backups.len(), 1);
    assert!(opencode_provider_config_matches().expect("matches after apply"));

    let after = parse_json5(&fs::read_to_string(&path).expect("read applied"));
    assert_eq!(after["theme"], "opencode");
    assert_eq!(after["provider"]["openai"]["name"], "User OpenAI");
    assert_eq!(
        after["provider"][OPENCODE_HEADROOM_PROVIDER_ID]["options"]["baseURL"],
        HEADROOM_OPENAI_BASE_URL
    );

    let (changed_again, backups_again) =
        configure_opencode_provider_config().expect("configure opencode again");
    assert!(changed_again.is_empty());
    assert!(backups_again.is_empty());

    remove_opencode_provider_config().expect("remove opencode");
    assert!(!opencode_provider_config_matches().expect("matches after remove"));
    let restored = parse_json5(&fs::read_to_string(&path).expect("read removed"));
    assert_eq!(restored["provider"]["openai"]["name"], "User OpenAI");
    assert!(restored["provider"]
        .get(OPENCODE_HEADROOM_PROVIDER_ID)
        .is_none());
}

#[test]
#[serial_test::serial]
fn opencode_remove_preserves_user_modified_headroom_provider() {
    let home = HomeGuard::new();
    let path = home.write(
        &opencode_config_path(),
        &format!(
            r#"{{"provider":{{"{OPENCODE_HEADROOM_PROVIDER_ID}":{{"name":"User Headroom"}}}}}}"#
        ),
    );

    assert!(!opencode_provider_config_matches().expect("not matching"));
    remove_opencode_provider_config().expect("remove no-op");
    let after = parse_json5(&fs::read_to_string(&path).expect("read"));
    assert_eq!(
        after["provider"][OPENCODE_HEADROOM_PROVIDER_ID]["name"],
        "User Headroom"
    );
}

#[test]
#[serial_test::serial]
fn opencode_rejects_non_object_provider() {
    let home = HomeGuard::new();
    home.write(&opencode_config_path(), r#"{"provider": "not-an-object"}"#);

    let error = configure_opencode_provider_config().expect_err("non-object provider");
    assert!(error.to_string().contains("provider key must be an object"));
}

#[test]
#[serial_test::serial]
fn grok_config_apply_match_idempotent_remove_round_trip() {
    let _home = HomeGuard::new();
    let path = grok_config_path();

    configure_grok_provider_config().expect("configure grok");
    assert!(grok_provider_config_matches().expect("matches after apply"));
    let applied = fs::read_to_string(&path).expect("read applied");
    assert!(applied.contains("[endpoints]"));
    assert!(applied.contains("models_base_url = \"http://127.0.0.1:6767/v1\""));
    assert!(applied.contains(&grok_marker_start()));
    assert!(applied.contains(&grok_marker_end()));

    let (changed, backups) = configure_grok_provider_config().expect("configure grok again");
    assert!(changed.is_empty(), "second apply is a no-op");
    assert!(backups.is_empty());

    let removed = remove_grok_provider_config().expect("remove grok");
    assert_eq!(removed.len(), 1);
    assert!(!grok_provider_config_matches().expect("matches after remove"));
    let restored = fs::read_to_string(&path).expect("read removed");
    assert!(!restored.contains("models_base_url"));
    assert!(!restored.contains("[endpoints]"));
}

#[test]
#[serial_test::serial]
fn grok_config_preserves_existing_user_content() {
    let home = HomeGuard::new();
    let user_config = "[model]\nname = \"grok-4\"\n";
    let path = home.write(&grok_config_path(), user_config);

    configure_grok_provider_config().expect("configure grok");
    let applied = fs::read_to_string(&path).expect("read applied");
    assert!(applied.contains("[model]"));
    assert!(applied.contains("name = \"grok-4\""));
    assert!(grok_provider_config_matches().expect("matches"));

    remove_grok_provider_config().expect("remove grok");
    let restored = fs::read_to_string(&path).expect("read removed");
    assert!(restored.contains("[model]"));
    assert!(restored.contains("name = \"grok-4\""));
    assert!(!restored.contains("[endpoints]"));
}

#[test]
#[serial_test::serial]
fn grok_config_merges_into_existing_endpoints_table_without_touching_other_keys() {
    let home = HomeGuard::new();
    let path = home.write(
        &grok_config_path(),
        "[endpoints]\ntimeout_ms = 5000\n\n[ui]\ntheme = \"dark\"\n",
    );

    configure_grok_provider_config().expect("configure grok");
    assert!(grok_provider_config_matches().expect("matches"));
    let applied = fs::read_to_string(&path).expect("read applied");
    assert!(applied.contains("timeout_ms = 5000"));
    assert!(applied.contains("[ui]"));
    assert!(applied.contains("theme = \"dark\""));

    remove_grok_provider_config().expect("remove grok");
    let restored = fs::read_to_string(&path).expect("read removed");
    assert!(restored.contains("timeout_ms = 5000"));
    assert!(restored.contains("theme = \"dark\""));
    assert!(!restored.contains("models_base_url"));
}

#[test]
#[serial_test::serial]
fn grok_config_refuses_conflicting_unmanaged_endpoint() {
    let home = HomeGuard::new();
    home.write(
        &grok_config_path(),
        "[endpoints]\nmodels_base_url = \"https://api.x.ai/v1\"\n",
    );

    let error = grok_next_provider_config().expect_err("conflicting endpoint");
    assert!(error.to_string().contains("refusing to overwrite"));

    // Even the same URL without markers is considered unmanaged.
    home.write(
        &grok_config_path(),
        &format!("[endpoints]\nmodels_base_url = \"{HEADROOM_OPENAI_BASE_URL}\"\n"),
    );
    let error = grok_next_provider_config().expect_err("unmarked endpoint");
    assert!(error
        .to_string()
        .contains("add the Switchboard marker manually"));
}

#[test]
#[serial_test::serial]
fn grok_config_refuses_drifted_or_incomplete_markers() {
    let home = HomeGuard::new();
    home.write(
        &grok_config_path(),
        &format!(
            "[endpoints]\n{}\nmodels_base_url = \"https://drifted.example.com\"\n{}\n",
            grok_marker_start(),
            grok_marker_end()
        ),
    );
    let error = grok_next_provider_config().expect_err("drifted marker");
    assert!(error
        .to_string()
        .contains("drifted Switchboard Grok endpoint marker"));

    // Cleanup of an incomplete marker pair must refuse instead of guessing.
    home.write(&grok_config_path(), &format!("{}\n", grok_marker_start()));
    let error = remove_grok_provider_config().expect_err("incomplete marker");
    assert!(error
        .to_string()
        .contains("incomplete Switchboard Grok marker"));
}

#[test]
fn state_hash_confirmation_phrase_is_short_deterministic() {
    let short = short_state_hash("some current state");
    assert_eq!(short.len(), 12);
    assert_eq!(short, short_state_hash("some current state"));
    assert_ne!(short, short_state_hash("different state"));
}
