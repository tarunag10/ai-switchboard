use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::{
    claude_code_user_state_exists, common_cli_candidate_paths, detect_grok_cli_client,
    detect_opencode_client, detect_planned_client, detect_windsurf_client, detect_zed_ai_client,
    discover_editor_settings_files, find_on_path_entries, nvm_binary_candidates,
    planned_cli_compatibility_evidence, planned_cli_compatibility_report, read_cli_version,
    PlannedCliCompatibilityReport,
};

struct HomeGuard {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    prev_home: Option<OsString>,
    prev_xdg: Option<OsString>,
    prev_path: Option<OsString>,
}

impl HomeGuard {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("temp home");
        let home = tmp.path().to_path_buf();
        let empty_bin = home.join("bin");
        fs::create_dir_all(&empty_bin).expect("create empty bin");
        let prev_home = std::env::var_os("HOME");
        let prev_xdg = std::env::var_os("XDG_DATA_HOME");
        let prev_path = std::env::var_os("PATH");
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_DATA_HOME", home.join(".local").join("share"));
        std::env::set_var("PATH", &empty_bin);
        HomeGuard {
            _tmp: tmp,
            home,
            prev_home,
            prev_xdg,
            prev_path,
        }
    }

    fn path(&self) -> &Path {
        &self.home
    }

    fn write(&self, relative: &str, content: &str) -> PathBuf {
        let path = self.home.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&path, content).expect("write fixture");
        path
    }
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        for (key, value) in [
            ("HOME", self.prev_home.take()),
            ("XDG_DATA_HOME", self.prev_xdg.take()),
            ("PATH", self.prev_path.take()),
        ] {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

#[cfg(unix)]
fn write_executable(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(dir).expect("create bin dir");
    let path = dir.join(name);
    fs::write(&path, body).expect("write script");
    let mut permissions = fs::metadata(&path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("chmod script");
    path
}

#[cfg(unix)]
#[test]
fn read_cli_version_returns_first_stdout_line() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let ok = write_executable(
        tmp.path(),
        "ok-version",
        "#!/bin/sh\necho 'grok 1.2.3'\necho 'extra line'\n",
    );
    assert_eq!(read_cli_version(&ok).as_deref(), Some("grok 1.2.3"));

    let failing = write_executable(tmp.path(), "fail-version", "#!/bin/sh\nexit 3\n");
    assert_eq!(read_cli_version(&failing), None);

    let empty = write_executable(tmp.path(), "empty-version", "#!/bin/sh\nexit 0\n");
    assert_eq!(read_cli_version(&empty), None);

    let stderr_only = write_executable(
        tmp.path(),
        "stderr-version",
        "#!/bin/sh\necho 'oops' >&2\nexit 0\n",
    );
    assert_eq!(read_cli_version(&stderr_only), None);

    assert_eq!(read_cli_version(&tmp.path().join("missing")), None);
}

#[test]
fn planned_cli_compatibility_report_collects_existing_config_surfaces_and_evidence() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let existing = tmp.path().join("existing.json");
    fs::write(&existing, "{}").expect("write config");
    let missing = tmp.path().join("missing.json");
    let candidates = [existing.clone(), missing];

    let report =
        planned_cli_compatibility_report("Example", None, &candidates, "Routing remains manual.");
    assert_eq!(report.label, "Example");
    assert_eq!(report.version, None);
    assert_eq!(report.binary_path, None);
    assert_eq!(report.config_surfaces, vec![existing.clone()]);

    let evidence = planned_cli_compatibility_evidence(&report);
    assert!(evidence
        .iter()
        .any(|line| line.contains("Example version: unavailable from --version.")));
    assert!(evidence
        .iter()
        .any(|line| line.contains(&existing.display().to_string())));
    assert!(evidence
        .iter()
        .any(|line| line == "Routing remains manual."));

    let empty_report = PlannedCliCompatibilityReport {
        label: "Example",
        binary_path: Some(tmp.path().join("missing-binary")),
        version: Some("2.0".into()),
        config_surfaces: Vec::new(),
        routing_blocker: "Routing remains manual.",
    };
    let evidence = planned_cli_compatibility_evidence(&empty_report);
    assert!(evidence
        .iter()
        .any(|line| line.contains("Example version: 2.0")));
    assert!(evidence
        .iter()
        .any(|line| line.contains("Example config surface: none detected yet.")));
}

#[test]
#[serial_test::serial]
fn detect_windsurf_client_reads_profile_settings_under_temp_home() {
    let home = HomeGuard::new();
    let windsurf_rel = if cfg!(target_os = "linux") {
        ".config/Windsurf"
    } else {
        "Library/Application Support/Windsurf"
    };
    let settings = home.write(
        &format!("{windsurf_rel}/User/settings.json"),
        r#"{"anthropic.baseUrl":"http://127.0.0.1:6767"}"#,
    );

    let status = detect_windsurf_client();
    assert_eq!(status.id, "windsurf");
    assert!(status.installed, "notes: {:?}", status.notes);
    assert!(matches!(
        status.health,
        crate::models::ClientHealth::Attention
    ));
    assert!(status
        .notes
        .iter()
        .any(|note| note.contains(&home.path().join(windsurf_rel).display().to_string())));
    assert!(status
        .notes
        .iter()
        .any(|note| note.contains(&settings.display().to_string())));
    assert!(status
        .notes
        .iter()
        .any(|note| note.contains("Managed Windsurf settings routing")));
}

#[test]
#[serial_test::serial]
fn detect_zed_ai_client_detects_config_directory() {
    let home = HomeGuard::new();
    home.write(".config/zed/settings.json", "{}");

    let status = detect_zed_ai_client();
    assert_eq!(status.id, "zed_ai");
    assert!(status.installed, "notes: {:?}", status.notes);
    assert!(status
        .notes
        .iter()
        .any(|note| note.contains("Zed assistant settings:")));
    assert!(status
        .notes
        .iter()
        .any(|note| note.contains("Managed Zed settings routing")));
}

#[test]
#[serial_test::serial]
fn detect_opencode_client_detects_config_and_reports_surface() {
    let home = HomeGuard::new();
    home.write(".config/opencode/opencode.json", "{}");
    let config_dir = home.path().join(".config").join("opencode");

    let status = detect_opencode_client();
    assert_eq!(status.id, "opencode");
    assert!(status.installed, "notes: {:?}", status.notes);
    assert!(status
        .notes
        .iter()
        .any(|note| note.contains(&config_dir.display().to_string())));
    assert!(status
        .notes
        .iter()
        .any(|note| note.contains("OpenCode config surface:")));
}

#[test]
#[serial_test::serial]
fn detect_grok_cli_client_detects_config_and_reports_surface() {
    let home = HomeGuard::new();
    let xai_dir = home.path().join(".config").join("xai");
    fs::create_dir_all(&xai_dir).expect("create xai dir");

    let status = detect_grok_cli_client();
    assert_eq!(status.id, "grok_cli");
    assert!(status.installed, "notes: {:?}", status.notes);
    assert!(status
        .notes
        .iter()
        .any(|note| note.contains(&xai_dir.display().to_string())));
    assert!(status
        .notes
        .iter()
        .any(|note| note.contains("Grok / xAI config surface:")));
}

#[test]
#[serial_test::serial]
fn detect_planned_client_falls_back_to_state_data_path() {
    let home = HomeGuard::new();
    let state = home.write(".example/state.json", "{}");

    let detected = detect_planned_client(
        "example",
        "Example",
        &["example-binary"],
        std::slice::from_ref(&state),
        "Managed sidecar only.",
    );
    assert!(detected.installed);
    assert!(detected
        .notes
        .iter()
        .any(|note| note.contains(&format!("Detected data at {}.", state.display()))));
    assert!(detected
        .notes
        .iter()
        .any(|note| note == "Managed sidecar only."));

    let missing = home.path().join(".example").join("missing.json");
    let not_detected = detect_planned_client(
        "example",
        "Example",
        &["example-binary"],
        &[missing],
        "Managed sidecar only.",
    );
    assert!(!not_detected.installed);
    assert_eq!(not_detected.notes, vec!["Not detected on machine yet."]);
    assert!(matches!(
        not_detected.health,
        crate::models::ClientHealth::NotDetected
    ));
}

#[test]
fn find_on_path_entries_uses_given_directories() {
    let tmp = tempfile::tempdir().expect("temp dir");
    fs::write(tmp.path().join("windsurf"), "bin").expect("write binary");

    let found = find_on_path_entries([tmp.path().to_path_buf()], &["windsurf"])
        .expect("find windsurf on temp PATH");
    assert_eq!(found, tmp.path().join("windsurf"));
    assert!(find_on_path_entries([tmp.path().to_path_buf()], &["missing"]).is_none());
}

#[test]
#[serial_test::serial]
fn common_cli_candidate_paths_includes_home_local_bin() {
    let home = HomeGuard::new();
    let bin_dir = home.path().join(".local").join("bin");
    fs::create_dir_all(&bin_dir).expect("create bin dir");

    let candidates = common_cli_candidate_paths(&["opencode"]);
    assert!(candidates
        .iter()
        .any(|path| path == &bin_dir.join("opencode")));
}

#[test]
fn nvm_binary_candidates_scans_version_bins_newest_first() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let v20 = tmp.path().join(".nvm/versions/node/v20.0.0/bin");
    let v22 = tmp.path().join(".nvm/versions/node/v22.0.0/bin");
    fs::create_dir_all(&v20).expect("create v20");
    fs::create_dir_all(&v22).expect("create v22");

    let candidates = nvm_binary_candidates(tmp.path(), &["claude"]);
    let names: Vec<String> = candidates
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    let v22_path = v22.join("claude").display().to_string();
    let v20_path = v20.join("claude").display().to_string();
    let v22_index = names
        .iter()
        .position(|name| name == &v22_path)
        .expect("v22");
    let v20_index = names
        .iter()
        .position(|name| name == &v20_path)
        .expect("v20");
    assert!(v22_index < v20_index, "newest version comes first");
    // Also includes ~/.nvm/current/bin candidates before version bins.
    assert!(names[0].contains(".nvm/current/bin"));
}

#[test]
fn claude_code_user_state_detection_checks_known_markers() {
    let tmp = tempfile::tempdir().expect("temp dir");
    assert!(!claude_code_user_state_exists(tmp.path()));

    for marker in ["settings.json", "projects", "sessions", "statsig"] {
        let home = tempfile::tempdir().expect("temp home");
        fs::create_dir_all(home.path().join(".claude")).expect("create .claude");
        let path = home.path().join(".claude").join(marker);
        if marker == "settings.json" {
            fs::write(path, "{}").expect("write settings");
        } else {
            fs::create_dir_all(path).expect("create marker dir");
        }
        assert!(
            claude_code_user_state_exists(home.path()),
            "marker {marker} should count as Claude Code state"
        );
    }
}

#[test]
fn discover_editor_settings_files_finds_supported_locations_only() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let root = tmp.path().join("Windsurf");
    for relative in [
        "User/settings.json",
        "User/settings.jsonc",
        "settings.json",
        "settings.jsonc",
        "profiles/User/settings.json",
        "profiles/User/settings.jsonc",
        "User/profiles/work/settings.json",
        "User/profiles/work/settings.jsonc",
    ] {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).expect("create parent");
        fs::write(path, "{}").expect("write settings");
    }
    // Unsupported files must be ignored.
    fs::write(root.join("User/general.json"), "{}").expect("write unrelated");

    let found = discover_editor_settings_files(std::slice::from_ref(&root));
    assert_eq!(found.len(), 8, "found: {found:?}");
    assert!(found
        .iter()
        .all(|path| path.ends_with("settings.json") || path.ends_with("settings.jsonc")));
    assert!(found.contains(&root.join("User/settings.json")));
    assert!(found.contains(&root.join("User/profiles/work/settings.jsonc")));
}
