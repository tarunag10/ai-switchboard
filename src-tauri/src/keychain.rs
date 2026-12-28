// Debug builds store secrets in plain files under the app data dir so that the
// keychain is never touched and macOS never shows an access prompt during development.
// Release builds use the macOS Data Protection Keychain (requires the keychain-access-groups
// entitlement present in Entitlements.plist).

// ── Debug: file-based store ──────────────────────────────────────────────────

#[cfg(debug_assertions)]
mod platform {
    use std::path::PathBuf;

    fn secret_path(service: &str, account: &str) -> PathBuf {
        crate::storage::app_data_dir()
            .join("config")
            .join("dev-secrets")
            .join(service)
            .join(account)
    }

    pub fn read_secret(service: &str, account: &str) -> Result<Option<String>, String> {
        let path = secret_path(service, account);
        if !path.exists() {
            return Ok(None);
        }
        std::fs::read_to_string(&path)
            .map(Some)
            .map_err(|err| format!("Failed to read dev secret {}: {err}", path.display()))
    }

    pub fn write_secret(service: &str, account: &str, secret: &str) -> Result<(), String> {
        let path = secret_path(service, account);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("Failed to create dev-secrets dir: {err}"))?;
        }
        std::fs::write(&path, secret)
            .map_err(|err| format!("Failed to write dev secret {}: {err}", path.display()))
    }

    pub fn delete_secret(service: &str, account: &str) -> Result<(), String> {
        let path = secret_path(service, account);
        if path.exists() {
            std::fs::remove_file(&path)
                .map_err(|err| format!("Failed to delete dev secret {}: {err}", path.display()))?;
        }
        Ok(())
    }
}

// ── Release / macOS: Data Protection Keychain ────────────────────────────────

#[cfg(all(not(debug_assertions), target_os = "macos"))]
mod platform {
    use std::ffi::c_void;
    use std::os::raw::c_long;

    type OSStatus = i32;
    type CFTypeRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFDataRef = *const c_void;
    type CFDictionaryRef = *const c_void;
    type CFIndex = c_long;

    const ERR_SEC_ITEM_NOT_FOUND: OSStatus = -25300;
    const ERR_SEC_DUPLICATE_ITEM: OSStatus = -25299;
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x08000100;

    #[repr(C)]
    struct CFDictionaryCallBacks([u8; 0]);

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFBooleanTrue: CFTypeRef;
        static kCFTypeDictionaryKeyCallBacks: CFDictionaryCallBacks;
        static kCFTypeDictionaryValueCallBacks: CFDictionaryCallBacks;
        fn CFRelease(cf: CFTypeRef);
        fn CFStringCreateWithBytes(
            alloc: *const c_void,
            bytes: *const u8,
            num_bytes: CFIndex,
            encoding: u32,
            is_external: u8,
        ) -> CFStringRef;
        fn CFDataCreate(alloc: *const c_void, bytes: *const u8, length: CFIndex) -> CFDataRef;
        fn CFDataGetBytePtr(data: CFDataRef) -> *const u8;
        fn CFDataGetLength(data: CFDataRef) -> CFIndex;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const CFTypeRef,
            values: *const CFTypeRef,
            num_values: CFIndex,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> CFDictionaryRef;
    }

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecClass: CFStringRef;
        static kSecClassGenericPassword: CFStringRef;
        static kSecAttrService: CFStringRef;
        static kSecAttrAccount: CFStringRef;
        static kSecValueData: CFStringRef;
        static kSecReturnData: CFStringRef;
        static kSecMatchLimit: CFStringRef;
        static kSecMatchLimitOne: CFStringRef;
        fn SecItemAdd(attributes: CFDictionaryRef, result: *mut CFTypeRef) -> OSStatus;
        fn SecItemCopyMatching(query: CFDictionaryRef, result: *mut CFTypeRef) -> OSStatus;
        fn SecItemUpdate(query: CFDictionaryRef, attrs_to_update: CFDictionaryRef) -> OSStatus;
        fn SecItemDelete(query: CFDictionaryRef) -> OSStatus;
    }

    unsafe fn cf_string(s: &str) -> CFStringRef {
        CFStringCreateWithBytes(
            std::ptr::null(),
            s.as_ptr(),
            s.len() as CFIndex,
            K_CF_STRING_ENCODING_UTF8,
            0,
        )
    }

    unsafe fn callbacks_key() -> *const c_void {
        &kCFTypeDictionaryKeyCallBacks as *const CFDictionaryCallBacks as *const c_void
    }

    unsafe fn callbacks_val() -> *const c_void {
        &kCFTypeDictionaryValueCallBacks as *const CFDictionaryCallBacks as *const c_void
    }

    // Base lookup dict for the standard macOS keychain; caller must CFRelease.
    unsafe fn base_query(service: &str, account: &str) -> CFDictionaryRef {
        let svc = cf_string(service);
        let acc = cf_string(account);
        let keys: [CFTypeRef; 3] = [kSecClass, kSecAttrService, kSecAttrAccount];
        let values: [CFTypeRef; 3] = [kSecClassGenericPassword, svc, acc];
        let dict = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            3,
            callbacks_key(),
            callbacks_val(),
        );
        CFRelease(svc);
        CFRelease(acc);
        dict
    }

    pub fn read_secret(service: &str, account: &str) -> Result<Option<String>, String> {
        unsafe {
            let svc = cf_string(service);
            let acc = cf_string(account);
            let keys: [CFTypeRef; 5] = [
                kSecClass,
                kSecAttrService,
                kSecAttrAccount,
                kSecReturnData,
                kSecMatchLimit,
            ];
            let values: [CFTypeRef; 5] = [
                kSecClassGenericPassword,
                svc,
                acc,
                kCFBooleanTrue,
                kSecMatchLimitOne,
            ];
            let query = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                5,
                callbacks_key(),
                callbacks_val(),
            );
            CFRelease(svc);
            CFRelease(acc);

            let mut result: CFTypeRef = std::ptr::null();
            let status = SecItemCopyMatching(query, &mut result);
            CFRelease(query);

            if status == ERR_SEC_ITEM_NOT_FOUND {
                return Ok(None);
            }
            check_status(status, "read keychain secret")?;

            let data: CFDataRef = result;
            let len = CFDataGetLength(data) as usize;
            let ptr = CFDataGetBytePtr(data);
            let bytes = std::slice::from_raw_parts(ptr, len).to_vec();
            CFRelease(result);

            String::from_utf8(bytes)
                .map(Some)
                .map_err(|err| format!("Keychain secret for {account} was not valid UTF-8: {err}"))
        }
    }

    pub fn write_secret(service: &str, account: &str, secret: &str) -> Result<(), String> {
        unsafe {
            let query = base_query(service, account);
            let data = CFDataCreate(std::ptr::null(), secret.as_ptr(), secret.len() as CFIndex);
            let attr_keys: [CFTypeRef; 1] = [kSecValueData];
            let attr_vals: [CFTypeRef; 1] = [data];
            let attrs = CFDictionaryCreate(
                std::ptr::null(),
                attr_keys.as_ptr(),
                attr_vals.as_ptr(),
                1,
                callbacks_key(),
                callbacks_val(),
            );
            let status = SecItemUpdate(query, attrs);
            CFRelease(attrs);
            CFRelease(data);
            CFRelease(query);

            if status != ERR_SEC_ITEM_NOT_FOUND {
                return check_status(status, "update keychain secret");
            }

            let svc = cf_string(service);
            let acc = cf_string(account);
            let data = CFDataCreate(std::ptr::null(), secret.as_ptr(), secret.len() as CFIndex);
            let keys: [CFTypeRef; 4] = [kSecClass, kSecAttrService, kSecAttrAccount, kSecValueData];
            let values: [CFTypeRef; 4] = [kSecClassGenericPassword, svc, acc, data];
            let add_dict = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                4,
                callbacks_key(),
                callbacks_val(),
            );
            let add_status = SecItemAdd(add_dict, std::ptr::null_mut());
            CFRelease(add_dict);
            CFRelease(data);
            CFRelease(svc);
            CFRelease(acc);
            if add_status == ERR_SEC_DUPLICATE_ITEM {
                // Update missed it (inaccessible/ghost item, e.g. created by a
                // prior app signature) but Add sees the primary-key collision.
                // Drop the stale item and re-add once. ponytail: single retry --
                // a duplicate can't recur after a successful delete.
                let _ = delete_secret(service, account);
                return write_secret(service, account, secret);
            }
            check_status(add_status, "write keychain secret")
        }
    }

    pub fn delete_secret(service: &str, account: &str) -> Result<(), String> {
        unsafe {
            let query = base_query(service, account);
            let status = SecItemDelete(query);
            CFRelease(query);
            if status == ERR_SEC_ITEM_NOT_FOUND {
                return Ok(());
            }
            check_status(status, "delete keychain secret")
        }
    }

    fn check_status(status: OSStatus, action: &str) -> Result<(), String> {
        if status == 0 {
            Ok(())
        } else {
            Err(format!(
                "{action} failed with macOS Security status {status}."
            ))
        }
    }
}

// ── Release / Linux: Secret Service (libsecret) with 0600 file fallback ─────

/// Linux file-backed secret store used when the Secret Service (`secret-tool`)
/// is unavailable (headless sessions, no D-Bus session bus, minimal desktop).
/// Files live under `<app_data_dir>/config/secrets-linux/<service>/<account>`
/// with owner-only permissions (0700 dirs, 0600 files).
#[cfg(any(
    all(test, target_os = "linux"),
    all(not(debug_assertions), target_os = "linux")
))]
mod linux_file_store {
    use std::fs::{DirBuilder, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    use std::path::PathBuf;

    fn sanitize(segment: &str) -> String {
        segment
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }

    fn secret_path(service: &str, account: &str) -> PathBuf {
        crate::storage::app_data_dir()
            .join("config")
            .join("secrets-linux")
            .join(sanitize(service))
            .join(sanitize(account))
    }

    pub fn read_secret(service: &str, account: &str) -> Result<Option<String>, String> {
        let path = secret_path(service, account);
        if !path.exists() {
            return Ok(None);
        }
        std::fs::read_to_string(&path)
            .map(Some)
            .map_err(|err| format!("Failed to read secret {}: {err}", path.display()))
    }

    pub fn write_secret(service: &str, account: &str, secret: &str) -> Result<(), String> {
        let path = secret_path(service, account);
        let parent = path
            .parent()
            .ok_or_else(|| "secret path has no parent directory".to_string())?;
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .map_err(|err| format!("Failed to create secrets dir {}: {err}", parent.display()))?;
        let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .map_err(|err| format!("Failed to write secret {}: {err}", path.display()))?;
        file.write_all(secret.as_bytes())
            .map_err(|err| format!("Failed to write secret {}: {err}", path.display()))?;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        Ok(())
    }

    pub fn delete_secret(service: &str, account: &str) -> Result<(), String> {
        let path = secret_path(service, account);
        if path.exists() {
            std::fs::remove_file(&path)
                .map_err(|err| format!("Failed to delete secret {}: {err}", path.display()))?;
        }
        Ok(())
    }
}

#[cfg(all(not(debug_assertions), target_os = "linux"))]
mod platform {
    use super::linux_file_store;
    use std::io::Write;
    use std::process::{Command, Stdio};

    const SECRET_TOOL_APPLICATION: &str = "ai-switchboard";
    const SECRET_TOOL_LABEL: &str = "AI Switchboard";

    fn secret_tool_available() -> bool {
        let has_bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
            || std::env::var_os("XDG_RUNTIME_DIR").is_some();
        if !has_bus {
            return false;
        }
        // libsecret's `secret-tool` has no `--version` flag (it prints usage and
        // exits non-zero), so probe by spawning it at all: a successful spawn
        // means the binary exists on PATH.
        Command::new("secret-tool")
            .arg("--help")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    }

    fn lookup_with_secret_tool(service: &str, account: &str) -> Option<String> {
        let output = Command::new("secret-tool")
            .args([
                "lookup",
                "application",
                SECRET_TOOL_APPLICATION,
                "service",
                service,
                "account",
                account,
            ])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Some(
            String::from_utf8_lossy(&output.stdout)
                .trim_end_matches(['\r', '\n'])
                .to_string(),
        )
    }

    fn store_with_secret_tool(service: &str, account: &str, secret: &str) -> Result<(), String> {
        let mut child = Command::new("secret-tool")
            .args([
                "store",
                &format!("--label={SECRET_TOOL_LABEL}"),
                "application",
                SECRET_TOOL_APPLICATION,
                "service",
                service,
                "account",
                account,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("Failed to spawn secret-tool: {err}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(secret.as_bytes())
                .map_err(|err| format!("Failed to send secret to secret-tool: {err}"))?;
        }
        let status = child
            .wait()
            .map_err(|err| format!("secret-tool store failed: {err}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("secret-tool store exited with {status}"))
        }
    }

    pub fn read_secret(service: &str, account: &str) -> Result<Option<String>, String> {
        if secret_tool_available() {
            if let Some(value) = lookup_with_secret_tool(service, account) {
                return Ok(Some(value));
            }
        }
        linux_file_store::read_secret(service, account)
    }

    pub fn write_secret(service: &str, account: &str, secret: &str) -> Result<(), String> {
        if secret_tool_available() && store_with_secret_tool(service, account, secret).is_ok() {
            // Drop any stale plaintext copy left by a previous file-fallback write.
            let _ = linux_file_store::delete_secret(service, account);
            return Ok(());
        }
        log::debug!(
            "Secret Service unavailable; storing {service}/{account} in the 0600 Linux secret file store"
        );
        linux_file_store::write_secret(service, account, secret)
    }

    pub fn delete_secret(service: &str, account: &str) -> Result<(), String> {
        if secret_tool_available() {
            let _ = Command::new("secret-tool")
                .args([
                    "clear",
                    "application",
                    SECRET_TOOL_APPLICATION,
                    "service",
                    service,
                    "account",
                    account,
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        linux_file_store::delete_secret(service, account)
    }
}

// ── Release / non-macOS, non-Linux: stub ─────────────────────────────────────

#[cfg(all(
    not(debug_assertions),
    not(target_os = "macos"),
    not(target_os = "linux")
))]
mod platform {
    pub fn read_secret(_service: &str, _account: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    pub fn write_secret(_service: &str, _account: &str, _secret: &str) -> Result<(), String> {
        Err("Secure key storage is currently only implemented for macOS and Linux builds.".into())
    }

    pub fn delete_secret(_service: &str, _account: &str) -> Result<(), String> {
        Ok(())
    }
}

// ── Public interface ──────────────────────────────────────────────────────────

pub fn read_secret(service: &str, account: &str) -> Result<Option<String>, String> {
    platform::read_secret(service, account)
}

pub fn write_secret(service: &str, account: &str, secret: &str) -> Result<(), String> {
    platform::write_secret(service, account, secret)
}

pub fn delete_secret(service: &str, account: &str) -> Result<(), String> {
    platform::delete_secret(service, account)
}

pub fn read_migrated_secret(
    service: &str,
    legacy_service: &str,
    account: &str,
) -> Result<Option<String>, String> {
    if let Some(value) = read_secret(service, account)? {
        return Ok(Some(value));
    }
    let Some(value) = read_secret(legacy_service, account)? else {
        return Ok(None);
    };
    write_secret(service, account, &value)?;
    let _ = delete_secret(legacy_service, account);
    Ok(Some(value))
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    /// Snapshot HOME / XDG_DATA_HOME, point them at a fresh tempdir, and
    /// restore on drop. Mirrors the helper in client_adapters' tests so debug
    /// keychain reads/writes don't bleed into the developer's real profile.
    struct TestHome {
        _tmp: tempfile::TempDir,
        prev_home: Option<OsString>,
        prev_xdg: Option<OsString>,
    }

    impl TestHome {
        fn new() -> Self {
            let tmp = tempfile::tempdir().expect("create temp home");
            let home: PathBuf = tmp.path().to_path_buf();
            let prev_home = std::env::var_os("HOME");
            let prev_xdg = std::env::var_os("XDG_DATA_HOME");
            std::env::set_var("HOME", &home);
            std::env::set_var("XDG_DATA_HOME", home.join(".local").join("share"));
            crate::storage::ensure_data_dirs(&crate::storage::app_data_dir())
                .expect("ensure_data_dirs in test home");
            TestHome {
                _tmp: tmp,
                prev_home,
                prev_xdg,
            }
        }
    }

    impl Drop for TestHome {
        fn drop(&mut self) {
            match self.prev_home.take() {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
            match self.prev_xdg.take() {
                Some(v) => std::env::set_var("XDG_DATA_HOME", v),
                None => std::env::remove_var("XDG_DATA_HOME"),
            }
        }
    }

    #[test]
    #[serial_test::serial]
    fn write_then_read_round_trips_value() {
        let _home = TestHome::new();
        super::write_secret("test-svc", "acct-a", "s3cret").expect("write");
        let value = super::read_secret("test-svc", "acct-a").expect("read");
        assert_eq!(value.as_deref(), Some("s3cret"));
    }

    #[test]
    #[serial_test::serial]
    fn read_returns_none_when_missing() {
        let _home = TestHome::new();
        let value = super::read_secret("test-svc", "never-written").expect("read");
        assert!(value.is_none());
    }

    #[test]
    #[serial_test::serial]
    fn delete_removes_secret() {
        let _home = TestHome::new();
        super::write_secret("test-svc", "acct-b", "to-be-deleted").expect("write");
        super::delete_secret("test-svc", "acct-b").expect("delete");
        let value = super::read_secret("test-svc", "acct-b").expect("read after delete");
        assert!(value.is_none(), "deleted secret should be gone");
    }

    #[test]
    #[serial_test::serial]
    fn delete_is_idempotent_when_secret_missing() {
        let _home = TestHome::new();
        super::delete_secret("test-svc", "never-existed").expect("delete on missing");
    }

    #[test]
    #[serial_test::serial]
    fn overwrite_replaces_existing_secret() {
        let _home = TestHome::new();
        super::write_secret("test-svc", "acct-c", "first").expect("first write");
        super::write_secret("test-svc", "acct-c", "second").expect("second write");
        let value = super::read_secret("test-svc", "acct-c").expect("read");
        assert_eq!(value.as_deref(), Some("second"));
    }

    #[test]
    #[serial_test::serial]
    fn read_migrated_secret_moves_legacy_value() {
        let _home = TestHome::new();
        super::write_secret("legacy-svc", "acct-d", "legacy").expect("legacy write");

        let value =
            super::read_migrated_secret("new-svc", "legacy-svc", "acct-d").expect("migrate");

        assert_eq!(value.as_deref(), Some("legacy"));
        assert_eq!(
            super::read_secret("new-svc", "acct-d")
                .expect("new read")
                .as_deref(),
            Some("legacy")
        );
        assert!(super::read_secret("legacy-svc", "acct-d")
            .expect("legacy read")
            .is_none());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_file_store_tests {
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    struct TestHome {
        _tmp: tempfile::TempDir,
        prev_home: Option<OsString>,
        prev_xdg: Option<OsString>,
    }

    impl TestHome {
        fn new() -> Self {
            let tmp = tempfile::tempdir().expect("create temp home");
            let home: PathBuf = tmp.path().to_path_buf();
            let prev_home = std::env::var_os("HOME");
            let prev_xdg = std::env::var_os("XDG_DATA_HOME");
            std::env::set_var("HOME", &home);
            std::env::set_var("XDG_DATA_HOME", home.join(".local").join("share"));
            TestHome {
                _tmp: tmp,
                prev_home,
                prev_xdg,
            }
        }
    }

    impl Drop for TestHome {
        fn drop(&mut self) {
            match self.prev_home.take() {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
            match self.prev_xdg.take() {
                Some(v) => std::env::set_var("XDG_DATA_HOME", v),
                None => std::env::remove_var("XDG_DATA_HOME"),
            }
        }
    }

    #[test]
    #[serial_test::serial]
    fn file_store_round_trips_and_uses_owner_only_permissions() {
        let _home = TestHome::new();
        super::linux_file_store::write_secret("svc/a", "acct", "s3cret").expect("write");
        let path = crate::storage::app_data_dir()
            .join("config")
            .join("secrets-linux")
            .join("svc_a")
            .join("acct");
        assert!(
            path.exists(),
            "secret file should exist at {}",
            path.display()
        );
        let mode = std::fs::metadata(&path).expect("stat").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "secret file must be owner read/write only");
        let parent_mode = std::fs::metadata(path.parent().unwrap())
            .expect("stat dir")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(parent_mode, 0o700, "secret dir must be owner-only");
        assert_eq!(
            super::linux_file_store::read_secret("svc/a", "acct")
                .expect("read")
                .as_deref(),
            Some("s3cret")
        );
        super::linux_file_store::delete_secret("svc/a", "acct").expect("delete");
        assert!(super::linux_file_store::read_secret("svc/a", "acct")
            .expect("read after delete")
            .is_none());
        assert!(super::linux_file_store::delete_secret("svc/a", "acct").is_ok());
    }
}
