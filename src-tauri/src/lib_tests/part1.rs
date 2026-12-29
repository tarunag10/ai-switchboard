use super::*;

#[test]
fn repo_intelligence_doctor_issue_reports_missing_moved_and_healthy_indexes() {
    let now = Utc
        .with_ymd_and_hms(2026, 6, 28, 12, 0, 0)
        .single()
        .expect("valid time");
    let missing = repo_summary_fixture(
        "/tmp/mac-ai-switchboard-missing-repo-for-doctor".to_string(),
        "2026-06-28T10:00:00Z",
    );
    let missing_issue =
        crate::doctor::repo_intelligence_doctor_issue(&missing, now).expect("missing issue");
    assert_eq!(missing_issue.id, "repo_intelligence_repo_missing");
    assert_eq!(
        missing_issue.repair_action.as_deref(),
        Some("clear_repo_intelligence_index")
    );

    let moved_root = tempfile::tempdir().expect("create moved repo root");
    let moved = repo_summary_fixture(
        moved_root.path().to_string_lossy().to_string(),
        "2026-06-28T10:00:00Z",
    );
    let moved_issue =
        crate::doctor::repo_intelligence_doctor_issue(&moved, now).expect("moved issue");
    assert_eq!(moved_issue.id, "repo_intelligence_repo_moved");
    assert!(moved_issue.body.contains("file map no longer matches"));
    assert_eq!(
        moved_issue.repair_action.as_deref(),
        Some("clear_repo_intelligence_index")
    );

    std::fs::create_dir_all(moved_root.path().join("src")).expect("create src");
    std::fs::write(moved_root.path().join("src/App.tsx"), "export {}\n")
        .expect("write indexed file");
    assert!(
        crate::doctor::repo_intelligence_doctor_issue(&moved, now).is_none(),
        "existing indexed file should keep the saved index healthy"
    );

    let mut missing_metadata = moved.clone();
    missing_metadata.index_metadata = None;
    let missing_metadata_issue =
        crate::doctor::repo_intelligence_doctor_issue(&missing_metadata, now)
            .expect("metadata issue");
    assert_eq!(missing_metadata_issue.id, "repo_intelligence_index_health");
    assert!(missing_metadata_issue.body.contains("metadata_missing"));
    assert!(missing_metadata_issue.body.contains("unavailable"));

    let mut parser_mismatch = moved.clone();
    parser_mismatch
        .index_metadata
        .as_mut()
        .expect("fixture metadata")
        .parser_version = "older-parser-v0".to_string();
    let parser_mismatch_issue =
        crate::doctor::repo_intelligence_doctor_issue(&parser_mismatch, now).expect("parser issue");
    assert_eq!(parser_mismatch_issue.id, "repo_intelligence_index_health");
    assert!(parser_mismatch_issue.body.contains("version_mismatch"));

    let mut indexer_mismatch = moved.clone();
    indexer_mismatch.indexer_version = Some("path-graph-v2".to_string());
    let indexer_mismatch_issue =
        crate::doctor::repo_intelligence_doctor_issue(&indexer_mismatch, now)
            .expect("indexer issue");
    assert_eq!(indexer_mismatch_issue.id, "repo_intelligence_index_health");
    assert!(indexer_mismatch_issue.body.contains("indexer health"));
    assert!(indexer_mismatch_issue.body.contains("version_mismatch"));
}

#[test]
#[serial_test::serial]
fn clear_repo_intelligence_index_repairs_corrupt_saved_summary() {
    let scratch = tempfile::tempdir().expect("scratch");
    let _guard = AppStorageEnvGuard::isolated(scratch.path());
    let path = crate::storage::config_file(
        &crate::storage::app_data_dir(),
        "repo-intelligence-latest.json",
    );
    std::fs::create_dir_all(path.parent().expect("summary parent"))
        .expect("create repo intelligence config dir");
    std::fs::write(&path, b"{not valid json").expect("write corrupt summary");

    let corrupt = crate::repo_intelligence::load_latest_summary()
        .expect_err("corrupt summary should be unreadable");
    assert!(corrupt
        .to_string()
        .contains("parsing repo intelligence summary"));

    crate::switchboard_commands::clear_repo_intelligence_index().expect("clear corrupt repo index");

    assert!(!path.exists());
    assert!(crate::repo_intelligence::load_latest_summary()
        .expect("cleared summary should read as none")
        .is_none());
}

#[test]
#[serial_test::serial]
fn dedicated_cleanup_rollback_clears_only_repo_intelligence_summary() {
    let scratch = tempfile::tempdir().expect("scratch");
    let _guard = AppStorageEnvGuard::isolated(scratch.path());
    let repo = tempfile::tempdir().expect("repo");
    let source = repo.path().join("src").join("App.tsx");
    std::fs::create_dir_all(source.parent().expect("source parent")).expect("create source parent");
    std::fs::write(&source, "export const untouched = true;\n").expect("write source");
    let before = std::fs::read_to_string(&source).expect("read source before");
    let summary = repo_summary_fixture(
        repo.path().to_string_lossy().to_string(),
        "2026-06-28T10:00:00Z",
    );
    crate::repo_intelligence::save_latest_summary(&summary).expect("save summary");

    let preview = crate::dedicated_cleanup_rollback::preview_dedicated_cleanup_rollback_inner(
        None,
        "repo-intelligence".to_string(),
    )
    .expect("preview");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert_eq!(
        preview.confirmation_phrase,
        "Clear repo-intelligence-latest.json for Repo Intelligence"
    );
    assert!(preview.marker_present);
    assert!(preview.backup_path.is_none());
    assert!(preview
        .evidence
        .join(" ")
        .contains("User repositories are not modified"));

    let result = crate::dedicated_cleanup_rollback::execute_dedicated_cleanup_rollback_inner(
        None,
        "repo-intelligence".to_string(),
        "Clear repo-intelligence-latest.json for Repo Intelligence".to_string(),
    )
    .expect("execute cleanup");
    assert_eq!(result.record_id, "repo-intelligence");
    assert_eq!(
        result.restored_from,
        "Switchboard-managed Repo Intelligence latest-summary metadata removed."
    );
    assert!(result.safety_backup_path.is_none());
    assert!(result
        .verification
        .join(" ")
        .contains("User repositories were not modified"));
    assert!(!crate::repo_intelligence::latest_summary_path().exists());
    assert_eq!(
        std::fs::read_to_string(&source).expect("read source after"),
        before
    );
}

#[cfg(target_os = "macos")]
#[test]
#[serial_test::serial]
fn dedicated_cleanup_rollback_removes_managed_launch_agents_only() {
    let scratch = tempfile::tempdir().expect("scratch");
    let _guard = AppStorageEnvGuard::isolated(scratch.path());
    let launch_agents = scratch.path().join("Library").join("LaunchAgents");
    std::fs::create_dir_all(&launch_agents).expect("create launch agents");
    let managed = launch_agents.join("com.tarunagarwal.mac-ai-switchboard.plist");
    let legacy = launch_agents.join("Headroom.plist");
    let unrelated = launch_agents.join("com.example.other.plist");
    std::fs::write(&managed, "<plist>managed</plist>\n").expect("write managed");
    std::fs::write(&legacy, "<plist>legacy</plist>\n").expect("write legacy");
    std::fs::write(&unrelated, "<plist>keep</plist>\n").expect("write unrelated");

    let preview = crate::dedicated_cleanup_rollback::preview_dedicated_cleanup_rollback_inner(
        None,
        "login-item".to_string(),
    )
    .expect("preview");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert_eq!(
        preview.confirmation_phrase,
        "Remove com.tarunagarwal.mac-ai-switchboard LaunchAgent for Launch at login"
    );
    assert!(preview.target_path.contains("com.tarunagarwal"));
    assert!(preview.target_path.contains("Headroom.plist"));
    assert!(preview
        .evidence
        .join(" ")
        .contains("~/Library/LaunchAgents"));

    let result = crate::dedicated_cleanup_rollback::execute_dedicated_cleanup_rollback_inner(
        None,
        "login-item".to_string(),
        "Remove com.tarunagarwal.mac-ai-switchboard LaunchAgent for Launch at login".to_string(),
    )
    .expect("execute cleanup");
    assert_eq!(result.record_id, "login-item");
    assert!(result.restored_from.contains("LaunchAgent"));
    assert!(result
        .verification
        .join(" ")
        .contains("No shell, client, repo, Keychain, or runtime storage"));
    assert!(!managed.exists());
    assert!(!legacy.exists());
    assert!(unrelated.exists());
}

#[cfg(target_os = "linux")]
#[test]
#[serial_test::serial]
fn dedicated_cleanup_rollback_removes_xdg_autostart_entry_only() {
    let scratch = tempfile::tempdir().expect("scratch");
    let _guard = AppStorageEnvGuard::isolated(scratch.path());
    let config_home = scratch.path().join(".config");
    let prev_config = std::env::var_os("XDG_CONFIG_HOME");
    std::env::set_var("XDG_CONFIG_HOME", &config_home);
    let autostart = config_home.join("autostart");
    std::fs::create_dir_all(&autostart).expect("create autostart dir");
    let managed = autostart.join("ai-switchboard.desktop");
    let legacy = autostart.join("AI Switchboard.desktop");
    let unrelated = autostart.join("com.example.other.desktop");
    std::fs::write(
        &managed,
        "[Desktop Entry]\nExec=/usr/bin/ai-switchboard --autostart\n",
    )
    .expect("write managed");
    std::fs::write(&legacy, "[Desktop Entry]\nExec=/usr/bin/ai-switchboard\n")
        .expect("write legacy");
    std::fs::write(&unrelated, "[Desktop Entry]\n").expect("write unrelated");

    let preview = crate::dedicated_cleanup_rollback::preview_dedicated_cleanup_rollback_inner(
        None,
        "login-item".to_string(),
    )
    .expect("preview");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert!(preview.target_path.contains("ai-switchboard.desktop"));
    assert!(preview.evidence.join(" ").contains("autostart"));

    let result = crate::dedicated_cleanup_rollback::execute_dedicated_cleanup_rollback_inner(
        None,
        "login-item".to_string(),
        preview.confirmation_phrase,
    )
    .expect("execute cleanup");
    assert!(!managed.exists());
    assert!(!legacy.exists());
    assert!(unrelated.exists());

    match prev_config {
        Some(value) => std::env::set_var("XDG_CONFIG_HOME", value),
        None => std::env::remove_var("XDG_CONFIG_HOME"),
    }
    let _ = result;
}

#[cfg(target_os = "linux")]
#[test]
#[serial_test::serial]
fn dedicated_cleanup_rollback_removes_linux_app_state_only() {
    let scratch = tempfile::tempdir().expect("scratch");
    let _guard = AppStorageEnvGuard::isolated(scratch.path());
    let config_home = scratch.path().join(".config");
    let cache_home = scratch.path().join(".cache");
    let prev_config = std::env::var_os("XDG_CONFIG_HOME");
    let prev_cache = std::env::var_os("XDG_CACHE_HOME");
    std::env::set_var("XDG_CONFIG_HOME", &config_home);
    std::env::set_var("XDG_CACHE_HOME", &cache_home);

    let app_dir = crate::storage::app_data_dir();
    std::fs::create_dir_all(&app_dir).expect("create app storage");
    std::fs::write(app_dir.join("runtime.json"), "{}").expect("write app storage");
    let autostart = config_home.join("autostart/ai-switchboard.desktop");
    let webkit = scratch
        .path()
        .join("com.tarunagarwal.mac-ai-switchboard/data");
    let cache = cache_home.join("com.tarunagarwal.mac-ai-switchboard/cache");
    let logs = scratch.path().join("headroom/mac-ai-switchboard.log");
    for path in [&autostart, &webkit, &cache, &logs] {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, "state").expect("write state");
    }

    let preview = crate::dedicated_cleanup_rollback::preview_dedicated_cleanup_rollback_inner(
        None,
        "app-state".to_string(),
    )
    .expect("preview");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert_eq!(
        preview.confirmation_phrase,
        "Delete com.tarunagarwal.mac-ai-switchboard app state"
    );

    let result = crate::dedicated_cleanup_rollback::execute_dedicated_cleanup_rollback_inner(
        None,
        "app-state".to_string(),
        preview.confirmation_phrase,
    )
    .expect("execute cleanup");
    assert!(!autostart.exists());
    assert!(!webkit.exists());
    assert!(!cache.exists());
    assert!(!scratch.path().join("headroom").exists());
    assert!(
        app_dir.exists(),
        "managed runtime storage stays for its own row"
    );
    assert!(result
        .verification
        .join(" ")
        .contains("App-state cleanup completed"));

    match prev_config {
        Some(value) => std::env::set_var("XDG_CONFIG_HOME", value),
        None => std::env::remove_var("XDG_CONFIG_HOME"),
    }
    match prev_cache {
        Some(value) => std::env::set_var("XDG_CACHE_HOME", value),
        None => std::env::remove_var("XDG_CACHE_HOME"),
    }
}

#[test]
#[serial_test::serial]
fn dedicated_cleanup_rollback_removes_ponytail_receipt_only() {
    let scratch = tempfile::tempdir().expect("scratch");
    let _guard = AppStorageEnvGuard::isolated(scratch.path());
    let state = AppState::new_in(scratch.path().join("state")).expect("app state");
    let tools_dir = state
        .tool_manager
        .managed_python()
        .ancestors()
        .nth(4)
        .expect("managed python under headroom root")
        .join("tools");
    std::fs::create_dir_all(&tools_dir).expect("create tools");
    let ponytail_receipt = tools_dir.join("ponytail.json");
    let unrelated = tools_dir.join("markitdown.json");
    std::fs::write(&ponytail_receipt, br#"{"version":"latest","enabled":true}"#)
        .expect("write ponytail receipt");
    std::fs::write(&unrelated, br#"{"version":"keep"}"#).expect("write unrelated receipt");

    let preview = crate::dedicated_cleanup_rollback::preview_dedicated_cleanup_rollback_inner(
        Some(&state),
        "plugins-backups".to_string(),
    )
    .expect("preview");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert_eq!(
        preview.confirmation_phrase,
        "Remove headroom:addon for Add-ons"
    );
    assert!(preview
        .evidence
        .join(" ")
        .contains("no-op without the app receipt"));

    let result = crate::dedicated_cleanup_rollback::execute_dedicated_cleanup_rollback_inner(
        Some(&state),
        "plugins-backups".to_string(),
        "Remove headroom:addon for Add-ons".to_string(),
    )
    .expect("execute cleanup");
    assert_eq!(result.record_id, "plugins-backups");
    assert!(result.restored_from.contains("Ponytail"));
    assert!(!ponytail_receipt.exists());
    assert!(unrelated.exists());
    assert!(result
        .verification
        .join(" ")
        .contains("No add-on backup files were swept"));
}

#[test]
#[serial_test::serial]
fn dedicated_cleanup_rollback_removes_managed_runtime_storage_only() {
    let scratch = tempfile::tempdir().expect("scratch");
    let _guard = AppStorageEnvGuard::isolated(scratch.path());
    let app_dir = crate::storage::app_data_dir();
    let legacy_dir = app_dir
        .parent()
        .expect("app data parent")
        .join(crate::storage::LEGACY_STORAGE_DIR_NAME);
    let dot_headroom = scratch.path().join(".headroom");
    let preferences = scratch
        .path()
        .join("Library")
        .join("Preferences")
        .join("com.tarunagarwal.mac-ai-switchboard.plist");
    std::fs::create_dir_all(&app_dir).expect("create app storage");
    std::fs::write(app_dir.join("runtime.json"), "{}").expect("write app storage");
    std::fs::create_dir_all(&legacy_dir).expect("create legacy storage");
    std::fs::write(legacy_dir.join("legacy.json"), "{}").expect("write legacy storage");
    std::fs::create_dir_all(&dot_headroom).expect("create dot runtime");
    std::fs::write(dot_headroom.join("receipt.json"), "{}").expect("write dot runtime");
    std::fs::create_dir_all(preferences.parent().expect("prefs parent")).expect("create prefs");
    std::fs::write(&preferences, "prefs").expect("write prefs");

    let preview = crate::dedicated_cleanup_rollback::preview_dedicated_cleanup_rollback_inner(
        None,
        "managed-storage".to_string(),
    )
    .expect("preview");
    assert_eq!(preview.status, ManagedRollbackExecutionStatus::Ready);
    assert_eq!(
        preview.confirmation_phrase,
        "Delete managed storage for AI Switchboard runtime"
    );

    let result = crate::dedicated_cleanup_rollback::execute_dedicated_cleanup_rollback_inner(
        None,
        "managed-storage".to_string(),
        preview.confirmation_phrase,
    )
    .expect("execute cleanup");

    assert!(!app_dir.exists());
    assert!(!legacy_dir.exists());
    assert!(!dot_headroom.exists());
    assert!(preferences.exists());
    assert!(result
        .verification
        .join(" ")
        .contains("App support storage"));
}
