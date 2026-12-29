use super::super::*;
use super::*;
use serde_json::json;

#[test]
#[serial_test::serial]
fn write_setup_state_publishes_atomically() {
    let _home = TestHome::new();
    let mut state = super::super::ClientSetupState::default();
    state
        .configured_clients
        .insert("claude_code".into(), "2026-01-01T00:00:00+00:00".into());
    super::super::write_setup_state(&state).expect("write");

    let path = super::super::setup_state_path();
    assert!(path.exists(), "setup state file written");

    // The sibling .tmp file must not be left behind after a successful
    // publish — its presence would mean the rename step never happened.
    let tmp = {
        let mut s = path.clone().into_os_string();
        s.push(".tmp");
        std::path::PathBuf::from(s)
    };
    assert!(!tmp.exists(), "tmp file cleaned up by rename, got: {tmp:?}");

    // Round-trip survives.
    let reloaded = super::super::load_setup_state();
    assert!(reloaded.configured_clients.contains_key("claude_code"));
}

#[test]
#[serial_test::serial]
fn load_setup_state_falls_back_to_default_on_corrupt_file() {
    let _home = TestHome::new();
    let path = super::super::setup_state_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Simulate a torn / partial write that would have happened with the
    // pre-fix non-atomic writer. The retry path inside load_setup_state
    // re-reads after a short backoff and, when the file is still bad,
    // logs a warning and returns the default rather than panicking.
    std::fs::write(&path, b"{ not json").unwrap();

    let state = super::super::load_setup_state();
    assert!(state.configured_clients.is_empty());
    assert!(state.remembered_clients.is_empty());
}

#[test]
fn retag_one_codex_db_moves_only_matching_provider() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("state_5.sqlite");
    seed_codex_threads_db(
        &db,
        &[
            ("a", "openai"),
            ("b", "openai"),
            ("c", "headroom"),
            ("d", "anthropic"),
        ],
    );

    let moved = crate::codex_threads::retag_one_codex_db(&db, "openai", "headroom").unwrap();
    assert_eq!(moved, 2);
    assert_eq!(provider_count(&db, "openai"), 0);
    assert_eq!(provider_count(&db, "headroom"), 3);
    // Third-party providers are untouched.
    assert_eq!(provider_count(&db, "anthropic"), 1);

    // Reverse direction round-trips only the headroom rows.
    let back = crate::codex_threads::retag_one_codex_db(&db, "headroom", "openai").unwrap();
    assert_eq!(back, 3);
    assert_eq!(provider_count(&db, "headroom"), 0);
    assert_eq!(provider_count(&db, "openai"), 3);
    assert_eq!(provider_count(&db, "anthropic"), 1);
}

#[test]
fn retag_one_codex_db_noop_without_threads_table() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("state_5.sqlite");
    // Open creates an empty DB with no `threads` table.
    Connection::open(&db).unwrap();
    assert_eq!(
        crate::codex_threads::retag_one_codex_db(&db, "openai", "headroom").unwrap(),
        0
    );
}

#[test]
#[serial_test::serial]
fn retag_codex_thread_providers_silent_when_no_store() {
    let _home = TestHome::new();
    // No ~/.codex stores exist under the temp home: must not panic.
    crate::codex_threads::retag_codex_thread_providers("openai", "headroom");
}

#[test]
#[serial_test::serial]
fn codex_sqlite_store_expected_gates_on_sqlite_dir_not_config() {
    let home = TestHome::new();
    let codex = home.path().join(".codex");
    // CLI-only / pre-sqlite Codex: config + sessions but no sqlite/ store.
    std::fs::create_dir_all(codex.join("sessions")).unwrap();
    std::fs::write(codex.join("config.toml"), "").unwrap();
    assert!(
        !crate::codex_threads::codex_sqlite_store_expected(),
        "config/sessions alone must not trigger the moved-store warning"
    );
    // CLI store renamed loose in codex_home (version no longer parses) ->
    // expected, so the relocation gets flagged.
    std::fs::write(codex.join("state_5x.sqlite"), "").unwrap();
    assert!(crate::codex_threads::codex_sqlite_store_expected());
    std::fs::remove_file(codex.join("state_5x.sqlite")).unwrap();
    // GUI store dir present -> a missing state_<N>.sqlite is worth flagging.
    std::fs::create_dir_all(codex.join("sqlite")).unwrap();
    assert!(crate::codex_threads::codex_sqlite_store_expected());
}

#[test]
#[serial_test::serial]
fn retag_codex_threads_to_headroom_pulls_native_threads_back() {
    // Reproduces the app-update restart path: the quit handler left threads
    // tagged `openai`; launch must retag them back to `headroom`.
    let home = TestHome::new();
    let db = home.path().join(".codex").join("state_5.sqlite");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    seed_codex_threads_db(&db, &[("a", "openai"), ("b", "openai"), ("c", "anthropic")]);
    enable_codex_retagging();

    crate::codex_threads::retag_codex_threads_to_headroom();

    assert_eq!(provider_count(&db, "headroom"), 2);
    assert_eq!(provider_count(&db, "openai"), 0);
    // Third-party threads are untouched.
    assert_eq!(provider_count(&db, "anthropic"), 1);
}

#[test]
fn codex_store_version_parses_state_filename() {
    assert_eq!(
        crate::codex_threads::codex_store_version(Path::new("/x/state_5.sqlite")),
        Some(5)
    );
    assert_eq!(
        crate::codex_threads::codex_store_version(Path::new("/x/state_42.sqlite")),
        Some(42)
    );
    assert_eq!(
        crate::codex_threads::codex_store_version(Path::new("/x/config.toml")),
        None
    );
    assert_eq!(
        crate::codex_threads::codex_store_version(Path::new("/x/state_.sqlite")),
        None
    );
    assert_eq!(
        crate::codex_threads::codex_store_version(Path::new("/x/state_x.sqlite")),
        None
    );
    assert_eq!(
        crate::codex_threads::codex_store_version(Path::new("/x/state_5.db")),
        None
    );
}

#[test]
#[serial_test::serial]
fn codex_home_honors_env_else_default() {
    let home = TestHome::new();
    // TestHome clears CODEX_HOME, so we fall back to $HOME/.codex.
    assert_eq!(codex_home(), home.path().join(".codex"));

    let custom = home.path().join("custom-codex");
    std::env::set_var("CODEX_HOME", &custom);
    assert_eq!(codex_home(), custom);

    // An empty value is ignored (treated as unset).
    std::env::set_var("CODEX_HOME", "");
    assert_eq!(codex_home(), home.path().join(".codex"));
}

#[test]
#[serial_test::serial]
fn discover_codex_state_dbs_finds_versioned_stores() {
    let home = TestHome::new();
    let codex = home.path().join(".codex");
    std::fs::create_dir_all(codex.join("sqlite")).unwrap();
    // GUI store under sqlite/, CLI store at the root, on different versions.
    std::fs::File::create(codex.join("sqlite").join("state_6.sqlite")).unwrap();
    std::fs::File::create(codex.join("state_5.sqlite")).unwrap();
    // A non-store file in the same dir must be ignored.
    std::fs::File::create(codex.join("config.toml")).unwrap();

    let versions: BTreeSet<u32> = crate::codex_threads::discover_codex_state_dbs()
        .into_iter()
        .map(|(_, v)| v)
        .collect();
    assert_eq!(versions, BTreeSet::from([5, 6]));
}

#[test]
#[serial_test::serial]
fn retag_handles_unknown_store_version() {
    // Future-proofing: a Codex store-version bump (here state_99) must not
    // write until the schema version is verified.
    let home = TestHome::new();
    let db = home.path().join(".codex").join("state_99.sqlite");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    seed_codex_threads_db(&db, &[("a", "openai"), ("b", "openai"), ("c", "anthropic")]);
    enable_codex_retagging();

    let report = crate::codex_threads::retag_codex_thread_providers("openai", "headroom");

    assert_eq!(report.reports.len(), 1);
    assert_eq!(report.reports[0].rows_changed, 0);
    assert!(report.reports[0]
        .skipped_reason
        .as_deref()
        .unwrap_or_default()
        .contains("unknown Codex store version"));
    assert_eq!(provider_count(&db, "headroom"), 0);
    assert_eq!(provider_count(&db, "openai"), 2);
    assert_eq!(provider_count(&db, "anthropic"), 1);
}

#[test]
#[serial_test::serial]
fn codex_retagging_defaults_to_ask_and_does_not_write() {
    let home = TestHome::new();
    let db = home.path().join(".codex").join("state_5.sqlite");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    seed_codex_threads_db(&db, &[("a", "openai"), ("b", "openai")]);

    let settings = crate::codex_threads::get_codex_thread_retagging_settings();
    assert_eq!(
        settings.codex_thread_retagging,
        CodexThreadRetaggingMode::Ask
    );
    let report = crate::codex_threads::retag_codex_thread_providers("openai", "headroom");

    assert_eq!(report.mode, CodexThreadRetaggingMode::Ask);
    assert!(report.reports.is_empty());
    assert_eq!(provider_count(&db, "openai"), 2);
    assert!(!crate::codex_threads::codex_retagging_settings_path().exists());
}

#[test]
#[serial_test::serial]
fn enabled_codex_retagging_creates_backup_and_can_restore() {
    let home = TestHome::new();
    let db = home.path().join(".codex").join("state_5.sqlite");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    seed_codex_threads_db(&db, &[("a", "openai"), ("b", "openai"), ("c", "anthropic")]);
    enable_codex_retagging();

    let report = crate::codex_threads::retag_codex_thread_providers("openai", "headroom");

    assert_eq!(report.mode, CodexThreadRetaggingMode::Enabled);
    assert_eq!(report.reports.len(), 1);
    let backup = report.reports[0].backup_path.as_ref().expect("backup path");
    assert!(Path::new(backup).exists());
    assert_eq!(report.reports[0].rows_changed, 2);
    assert_eq!(provider_count(&db, "headroom"), 2);

    let restored = crate::codex_threads::restore_codex_thread_db_backup(backup).unwrap();
    assert_eq!(restored.restored_path, db.display().to_string());
    assert_eq!(provider_count(&db, "openai"), 2);
    assert_eq!(provider_count(&db, "headroom"), 0);
    assert_eq!(provider_count(&db, "anthropic"), 1);
}

#[test]
#[serial_test::serial]
fn managed_footprint_report_is_redacted_and_lists_core_surfaces() {
    let home = TestHome::new();
    std::fs::create_dir_all(home.path().join(".codex")).unwrap();
    std::fs::write(
        home.path().join(".codex").join("config.toml"),
        "secret = true",
    )
    .unwrap();

    let report = client_footprint::get_managed_footprint();
    let ids = report
        .items
        .iter()
        .map(|item| item.id.as_str())
        .collect::<BTreeSet<_>>();

    assert!(ids.contains("app-storage"));
    assert!(ids.contains("legacy-storage"));
    assert!(ids.contains("codex-config"));
    assert!(ids.contains("claude-settings"));
    assert!(ids.contains("launch-agent"));
    assert!(ids.contains("keychain-mac-ai-switchboard"));
    assert!(ids.contains("gemini_cli-sidecar"));

    let serialized = serde_json::to_string(&report).unwrap();
    assert!(!serialized.contains("secret = true"));
    assert!(!serialized.contains("sk-"));
    assert!(serialized.contains("Keychain service: mac-ai-switchboard"));
    assert!(serialized.contains("*.headroom-backup-*"));
    assert!(!serialized.contains("*.headroom.bak"));
}

#[test]
#[serial_test::serial]
fn managed_footprint_marks_existing_paths_without_reading_values() {
    let home = TestHome::new();
    let sidecar = home.path().join(".gemini").join(SWITCHBOARD_ROUTING_FILE);
    std::fs::create_dir_all(sidecar.parent().unwrap()).unwrap();
    std::fs::write(&sidecar, "token = sk-test").unwrap();

    let report = client_footprint::get_managed_footprint();
    let gemini = report
        .items
        .iter()
        .find(|item| item.id == "gemini_cli-sidecar")
        .expect("gemini footprint");

    assert!(gemini.exists);
    assert!(gemini.managed);
    assert!(gemini.reversible);
    assert!(!serde_json::to_string(&report).unwrap().contains("sk-test"));
}

#[test]
#[serial_test::serial]
fn uninstall_dry_run_lists_current_cleanup_targets() {
    let home = TestHome::new();
    let current_storage = home
        .path()
        .join("Library")
        .join("Application Support")
        .join(crate::storage::APP_STORAGE_DIR_NAME);
    std::fs::create_dir_all(&current_storage).unwrap();

    let report = client_footprint::uninstall_dry_run_report();
    let serialized = serde_json::to_string(&report).unwrap();

    assert!(serialized.contains(crate::storage::APP_STORAGE_DIR_NAME));
    assert!(serialized.contains(client_footprint::APP_BUNDLE_ID));
    assert!(serialized.contains("keychain://com.tarunagarwal.mac-ai-switchboard.account"));
    assert!(serialized.contains("User repositories and source files are never deleted."));
    assert!(!serialized.contains("session-token="));

    let app_storage = report
        .targets
        .iter()
        .find(|target| target.id == "app-support-current")
        .expect("current app storage target");
    assert!(app_storage.exists);
    assert!(app_storage.managed);
    assert!(app_storage.requires_confirmation);
}

#[test]
fn zed_config_path_returns_user_home_config_json() {
    let path = zed_config_path();
    assert!(path.to_string_lossy().contains(".config"));
    assert!(path.to_string_lossy().contains("zed"));
    assert!(path.to_string_lossy().ends_with("settings.json"));
}

#[test]
fn zed_config_backup_pattern_matches_timestamped_backups() {
    let pattern = super::super::zed_config_backup_pattern();
    assert!(pattern.contains("settings.json"));
    assert!(pattern.contains("headroom-backup-"));
}
