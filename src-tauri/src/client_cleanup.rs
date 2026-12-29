use std::path::Path;
#[cfg(target_os = "macos")]
use std::process::Command;
use std::time::Duration;

use crate::client_footprint::{
    known_keychain_entries, managed_runtime_storage_paths, APP_BUNDLE_ID,
};
use crate::client_paths::home_dir;

/// `remove_dir_all`, retrying on transient `ENOTEMPTY`. A backend/proxy
/// process killed in `stop_headroom` may still flush a log line into the
/// directory tree mid-walk, re-creating an entry so the final `rmdir` fails
/// with "Directory not empty". A short backoff lets the writer finish.
fn remove_dir_all_retry(path: &Path) -> std::io::Result<()> {
    let mut last = Ok(());
    for attempt in 0..5 {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                last = Err(e);
                std::thread::sleep(Duration::from_millis(100 * (attempt + 1)));
            }
        }
    }
    last
}

pub(crate) fn remove_managed_runtime_storage() -> Vec<String> {
    let mut removed = Vec::new();
    for path in managed_runtime_storage_paths() {
        if !path.exists() {
            continue;
        }
        match remove_dir_all_retry(&path) {
            Ok(_) => removed.push(path.display().to_string()),
            Err(err) => log::warn!("cleanup: removing {} failed: {err}", path.display()),
        }
    }
    removed
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn remove_macos_app_state() -> Vec<String> {
    let mut removed = Vec::new();
    removed.extend(remove_macos_preferences());
    removed.extend(remove_macos_caches());
    removed.extend(remove_macos_logs());
    removed.extend(remove_macos_bundle_dirs());
    remove_known_keychain_entries();
    removed
}

#[cfg(all(not(target_os = "macos"), not(test)))]
pub(crate) fn remove_macos_app_state() -> Vec<String> {
    Vec::new()
}

/// Linux login item: the XDG autostart desktop entry written by tauri-plugin-autostart
/// (app name pinned to `ai-switchboard` in lib.rs) plus the legacy product-name file.
#[cfg(target_os = "linux")]
pub(crate) fn remove_linux_launch_agents() -> Vec<String> {
    let mut removed = Vec::new();
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    let autostart_dir = config_home.join("autostart");
    for name in ["ai-switchboard.desktop", "AI Switchboard.desktop"] {
        let path = autostart_dir.join(name);
        if !path.exists() {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(_) => removed.push(path.display().to_string()),
            Err(err) => log::warn!("cleanup: removing {} failed: {err}", path.display()),
        }
    }
    removed
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn remove_linux_launch_agents() -> Vec<String> {
    Vec::new()
}

/// Linux app state: XDG autostart entry, WebKitGTK website data + cache for the
/// app identifier, and the non-macOS log directory. Managed runtime storage
/// (`~/.local/share/Mac AI Switchboard`) is handled by its own rollback row.
#[cfg(target_os = "linux")]
pub(crate) fn remove_linux_app_state() -> Vec<String> {
    let mut removed = Vec::new();
    removed.extend(remove_linux_launch_agents());
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"));
    let cache_home = std::env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".cache"));
    let targets = [
        data_home.join(APP_BUNDLE_ID),
        cache_home.join(APP_BUNDLE_ID),
        data_home.join("headroom"),
    ];
    for path in targets {
        if !path.exists() {
            continue;
        }
        match remove_dir_all_retry(&path) {
            Ok(_) => removed.push(path.display().to_string()),
            Err(err) => log::warn!("cleanup: removing {} failed: {err}", path.display()),
        }
    }
    remove_known_keychain_entries();
    removed
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn remove_linux_app_state() -> Vec<String> {
    Vec::new()
}

/// Remove GUI app state for the OS this build targets (macOS bundle state or
/// Linux XDG state). Does not touch managed runtime storage.
pub(crate) fn remove_platform_app_state() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        remove_linux_app_state()
    }
    #[cfg(not(target_os = "linux"))]
    {
        remove_macos_app_state()
    }
}

/// Remove sibling backup files that `backup_if_exists` (or its predecessor
/// "nommer") created next to `target`. Filenames look like
/// `<basename>.headroom-backup-<timestamp>` and `<basename>.nommer-backup-<timestamp>`.
/// Returns the paths removed.
pub(crate) fn sweep_managed_backups(target: &Path) -> Vec<String> {
    let mut removed = Vec::new();
    let Some(parent) = target.parent() else {
        return removed;
    };
    let Some(file_name) = target.file_name().and_then(|n| n.to_str()) else {
        return removed;
    };
    let headroom_prefix = format!("{}.headroom-backup-", file_name);
    let nommer_prefix = format!("{}.nommer-backup-", file_name);

    let Ok(entries) = std::fs::read_dir(parent) else {
        return removed;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !name.starts_with(&headroom_prefix) && !name.starts_with(&nommer_prefix) {
            continue;
        }
        let path = entry.path();
        match std::fs::remove_file(&path) {
            Ok(_) => removed.push(path.display().to_string()),
            Err(err) => log::warn!("cleanup: removing {} failed: {err}", path.display()),
        }
    }
    removed
}

#[cfg(target_os = "macos")]
pub(crate) fn remove_macos_launch_agents() -> Vec<String> {
    let mut removed = Vec::new();
    let launch_agents_dir = home_dir().join("Library").join("LaunchAgents");

    // Bundle-id-style plist (tauri-plugin-autostart default) and the
    // "Headroom.plist" name some older local builds shipped. Either can exist.
    let candidates = [
        format!("{APP_BUNDLE_ID}.plist"),
        "Headroom.plist".to_string(),
    ];

    for name in candidates {
        let path = launch_agents_dir.join(name);
        if !path.exists() {
            continue;
        }
        // Best-effort unload before deletion so launchd forgets the job.
        let _ = Command::new("launchctl")
            .args(["unload", "-w"])
            .arg(&path)
            .output();
        match std::fs::remove_file(&path) {
            Ok(_) => removed.push(path.display().to_string()),
            Err(err) => log::warn!("cleanup: removing {} failed: {err}", path.display()),
        }
    }

    removed
}

#[cfg(any(target_os = "macos", test))]
fn remove_macos_preferences() -> Vec<String> {
    let mut removed = Vec::new();
    let prefs_dir = home_dir().join("Library").join("Preferences");
    let Ok(entries) = std::fs::read_dir(&prefs_dir) else {
        return removed;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !name.starts_with(APP_BUNDLE_ID) {
            continue;
        }
        let path = entry.path();
        let result = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match result {
            Ok(_) => removed.push(path.display().to_string()),
            Err(err) => log::warn!("cleanup: removing {} failed: {err}", path.display()),
        }
    }
    removed
}

#[cfg(any(target_os = "macos", test))]
fn remove_macos_caches() -> Vec<String> {
    let mut removed = Vec::new();
    let caches_base = home_dir().join("Library").join("Caches");
    for bundle_id in [APP_BUNDLE_ID] {
        let caches_dir = caches_base.join(bundle_id);
        if caches_dir.exists() {
            match std::fs::remove_dir_all(&caches_dir) {
                Ok(_) => removed.push(caches_dir.display().to_string()),
                Err(err) => log::warn!("cleanup: removing {} failed: {err}", caches_dir.display()),
            }
        }
    }
    removed
}

#[cfg(any(target_os = "macos", test))]
fn remove_macos_logs() -> Vec<String> {
    let mut removed = Vec::new();
    let logs_base = home_dir().join("Library").join("Logs");
    for log_dir in [
        crate::storage::APP_STORAGE_DIR_NAME,
        crate::storage::PREVIOUS_STORAGE_DIR_NAME,
        crate::storage::LEGACY_STORAGE_DIR_NAME,
    ] {
        let logs_dir = logs_base.join(log_dir);
        if logs_dir.exists() {
            match std::fs::remove_dir_all(&logs_dir) {
                Ok(_) => removed.push(logs_dir.display().to_string()),
                Err(err) => log::warn!("cleanup: removing {} failed: {err}", logs_dir.display()),
            }
        }
    }
    removed
}

/// Sweep the per-bundle-id directories macOS creates for a GUI app outside the
/// Caches/Preferences locations already handled above: the WKWebView data
/// store, HTTP cookie/storage caches, and saved window state.
#[cfg(any(target_os = "macos", test))]
fn remove_macos_bundle_dirs() -> Vec<String> {
    let mut removed = Vec::new();
    let lib = home_dir().join("Library");
    for bundle_id in [APP_BUNDLE_ID] {
        let targets = [
            lib.join("WebKit").join(bundle_id),
            lib.join("HTTPStorages").join(bundle_id),
            lib.join("HTTPStorages")
                .join(format!("{bundle_id}.binarycookies")),
            lib.join("Saved Application State")
                .join(format!("{bundle_id}.savedState")),
        ];
        for path in targets {
            if !path.exists() {
                continue;
            }
            let result = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
            match result {
                Ok(_) => removed.push(path.display().to_string()),
                Err(err) => log::warn!("cleanup: removing {} failed: {err}", path.display()),
            }
        }
    }
    removed
}

/// Delete every keychain entry Mac AI Switchboard is known to write. Accounts
/// are captured alongside services because macOS keychain queries require both.
pub(crate) fn remove_known_keychain_entries() {
    for (service, account) in known_keychain_entries() {
        if let Err(err) = crate::keychain::delete_secret(service, account) {
            log::warn!("cleanup: deleting keychain {service}/{account} failed: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    #[test]
    fn sweep_managed_backups_removes_headroom_and_nommer_siblings_only() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("settings.json");
        fs::write(&target, "{}").unwrap();

        let headroom_backup = tmp
            .path()
            .join("settings.json.headroom-backup-20260101000000");
        let nommer_backup = tmp
            .path()
            .join("settings.json.nommer-backup-20250101000000");
        let unrelated = tmp.path().join("settings.json.bak");
        let other_target_backup = tmp
            .path()
            .join("config.toml.headroom-backup-20260101000000");
        fs::write(&headroom_backup, "old").unwrap();
        fs::write(&nommer_backup, "older").unwrap();
        fs::write(&unrelated, "user-owned").unwrap();
        fs::write(&other_target_backup, "different file's backup").unwrap();

        let removed = super::sweep_managed_backups(&target);

        assert_eq!(removed.len(), 2, "removed: {removed:?}");
        assert!(!headroom_backup.exists(), "headroom backup should be gone");
        assert!(!nommer_backup.exists(), "nommer backup should be gone");
        assert!(unrelated.exists(), "unrelated .bak should survive");
        assert!(
            other_target_backup.exists(),
            "another file's backup should survive"
        );
        assert!(target.exists(), "target file itself should survive");
    }

    #[test]
    fn sweep_managed_backups_is_quiet_when_parent_missing() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let missing = tmp.path().join("does-not-exist").join("settings.json");
        let removed = super::sweep_managed_backups(&missing);
        assert!(removed.is_empty());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_cleanup_tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    struct XdgHome {
        _tmp: tempfile::TempDir,
        prev: Vec<(&'static str, Option<OsString>)>,
    }

    impl XdgHome {
        fn new() -> Self {
            let tmp = tempfile::tempdir().expect("temp home");
            let home: PathBuf = tmp.path().to_path_buf();
            let vars = ["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"];
            let prev = vars
                .iter()
                .map(|key| (*key, std::env::var_os(key)))
                .collect();
            std::env::set_var("HOME", &home);
            std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
            std::env::set_var("XDG_DATA_HOME", home.join(".local").join("share"));
            std::env::set_var("XDG_CACHE_HOME", home.join(".cache"));
            Self { _tmp: tmp, prev }
        }
    }

    impl Drop for XdgHome {
        fn drop(&mut self) {
            for (key, value) in self.prev.drain(..) {
                match value {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    #[test]
    #[serial_test::serial]
    fn linux_app_state_cleanup_removes_autostart_webkit_data_cache_and_logs() {
        let home = XdgHome::new();
        let root = PathBuf::from(std::env::var_os("HOME").unwrap());
        let autostart = root.join(".config/autostart/ai-switchboard.desktop");
        let webkit = root.join(".local/share/com.tarunagarwal.mac-ai-switchboard");
        let cache = root.join(".cache/com.tarunagarwal.mac-ai-switchboard");
        let logs = root.join(".local/share/headroom/mac-ai-switchboard.log");
        let managed = root.join(".local/share/Mac AI Switchboard/runtime.json");
        for file in [
            &autostart,
            &webkit.join("data"),
            &cache.join("cache"),
            &logs,
            &managed,
        ] {
            std::fs::create_dir_all(file.parent().unwrap()).expect("mkdir");
            std::fs::write(file, b"x").expect("write");
        }

        let removed = super::remove_linux_app_state();

        assert!(!autostart.exists(), "XDG autostart entry removed");
        assert!(!webkit.exists(), "WebKitGTK data removed");
        assert!(!cache.exists(), "WebKitGTK cache removed");
        assert!(
            !root.join(".local/share/headroom").exists(),
            "log dir removed"
        );
        assert!(
            managed.exists(),
            "managed runtime storage stays for its own rollback row"
        );
        assert!(removed
            .iter()
            .any(|path| path.ends_with("ai-switchboard.desktop")));
        let _ = home;
    }
}
