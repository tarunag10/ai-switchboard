use super::super::*;
use super::*;
use serde_json::json;

#[test]
fn hook_script_falls_through_when_rewritten_first_token_missing_from_path() {
    // The hook has an OR guard that exits 0 when the binaries are missing,
    // so we give it real paths and verify the PATH-resolution check kicks in
    // when `rtk rewrite` produces a command whose first token can't be
    // resolved. That's the regression-prone slice added this session.
    let root = unique_temp_dir("headroom-hook-bash");
    fs::create_dir_all(&root).expect("create root");

    // Fake rtk that always prepends a made-up binary name that won't be on PATH.
    let fake_rtk = root.join("fake-rtk");
    fs::write(
            &fake_rtk,
            "#!/usr/bin/env bash\nshift  # drop the 'rewrite' arg\necho \"__headroom_nonexistent_binary_xyzzy__ $*\"\n",
        )
        .expect("write fake rtk");
    fs::set_permissions(
        &fake_rtk,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .expect("chmod rtk");

    // Use the real system python3 so the embedded Python snippets run.
    let system_python = PathBuf::from("/usr/bin/python3");
    assert!(system_python.exists(), "this test assumes /usr/bin/python3");

    let hook_body = build_headroom_rtk_hook(&fake_rtk, &system_python);
    let hook_path = root.join("hook.sh");
    fs::write(&hook_path, &hook_body).expect("write hook");
    fs::set_permissions(
        &hook_path,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .expect("chmod hook");

    // Hook expects a JSON object on stdin with tool_input.command.
    let stdin = r#"{"tool_input":{"command":"git status"}}"#;
    let output = std::process::Command::new("bash")
        .arg(&hook_path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(stdin.as_bytes())
                .unwrap();
            child.wait_with_output()
        })
        .expect("run hook");

    assert!(output.status.success(), "hook should exit 0");
    assert!(
        output.stdout.is_empty(),
        "hook should emit no rewrite when first token isn't resolvable, got: {:?}",
        String::from_utf8_lossy(&output.stdout)
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn hook_script_emits_rewrite_when_first_token_is_valid_absolute_path() {
    let root = unique_temp_dir("headroom-hook-bash-ok");
    fs::create_dir_all(&root).expect("create root");

    // Pick a binary that definitely exists on macOS/Linux test hosts.
    let real_binary = "/bin/echo";
    assert!(Path::new(real_binary).exists());

    // Fake rtk rewrites to use an absolute path that *does* exist.
    let fake_rtk = root.join("fake-rtk");
    fs::write(
        &fake_rtk,
        format!("#!/usr/bin/env bash\nshift\necho \"{real_binary} $*\"\n"),
    )
    .expect("write fake rtk");
    fs::set_permissions(
        &fake_rtk,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .expect("chmod rtk");

    let system_python = PathBuf::from("/usr/bin/python3");
    let hook_body = build_headroom_rtk_hook(&fake_rtk, &system_python);
    let hook_path = root.join("hook.sh");
    fs::write(&hook_path, &hook_body).expect("write hook");
    fs::set_permissions(
        &hook_path,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .expect("chmod hook");

    let stdin = r#"{"tool_input":{"command":"git status"}}"#;
    let output = std::process::Command::new("bash")
        .arg(&hook_path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(stdin.as_bytes())
                .unwrap();
            child.wait_with_output()
        })
        .expect("run hook");

    assert!(output.status.success(), "hook should exit 0");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
            stdout.contains(real_binary),
            "rewrite should be emitted when first token is a valid absolute path, got stdout: {stdout:?}, stderr: {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    assert!(
        stdout.contains("Headroom RTK auto-rewrite"),
        "should be a rewrite hookSpecificOutput payload"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn hook_script_pins_bare_rtk_token_to_managed_absolute_path() {
    let root = unique_temp_dir("headroom-hook-pin-rtk");
    fs::create_dir_all(&root).expect("create root");

    // Fake rtk emits a bare `rtk` leading token, like the real binary.
    // `rtk` is NOT on PATH here, so without pinning the rewrite would be a
    // "command not found" landmine and the defense-in-depth guard would
    // drop it. Pinning to the managed absolute path must keep the rewrite.
    let fake_rtk = root.join("rtk");
    fs::write(&fake_rtk, "#!/usr/bin/env bash\nshift\necho \"rtk $*\"\n").expect("write fake rtk");
    fs::set_permissions(
        &fake_rtk,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .expect("chmod rtk");

    let system_python = PathBuf::from("/usr/bin/python3");
    let hook_body = build_headroom_rtk_hook(&fake_rtk, &system_python);
    let hook_path = root.join("hook.sh");
    fs::write(&hook_path, &hook_body).expect("write hook");
    fs::set_permissions(
        &hook_path,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .expect("chmod hook");

    let stdin = r#"{"tool_input":{"command":"git status"}}"#;
    let output = std::process::Command::new("bash")
        .arg(&hook_path)
        .env("PATH", "/usr/bin:/bin") // ensure bare `rtk` is unresolvable
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(stdin.as_bytes())
                .unwrap();
            child.wait_with_output()
        })
        .expect("run hook");

    assert!(output.status.success(), "hook should exit 0");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
            stdout.contains("Headroom RTK auto-rewrite"),
            "rewrite should survive when bare `rtk` is pinned to absolute path, got stdout: {stdout:?}, stderr: {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    assert!(
        stdout.contains(&fake_rtk.to_string_lossy().replace('"', "\\\"")),
        "rewritten command should invoke the managed rtk by absolute path, got: {stdout:?}"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn hook_script_emits_rewrite_even_when_rtk_rewrite_exits_nonzero() {
    let root = unique_temp_dir("headroom-hook-bash-nonzero");
    fs::create_dir_all(&root).expect("create root");

    let real_binary = "/bin/echo";
    assert!(Path::new(real_binary).exists());

    // Match the real rtk behavior we observed during smoke testing:
    // emit a rewrite, then exit non-zero. The hook's `|| true` should
    // still preserve the rewritten command.
    let fake_rtk = root.join("fake-rtk");
    fs::write(
        &fake_rtk,
        format!("#!/usr/bin/env bash\nshift\necho \"{real_binary} $*\"\nexit 3\n"),
    )
    .expect("write fake rtk");
    fs::set_permissions(
        &fake_rtk,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .expect("chmod rtk");

    let system_python = PathBuf::from("/usr/bin/python3");
    let hook_body = build_headroom_rtk_hook(&fake_rtk, &system_python);
    let hook_path = root.join("hook.sh");
    fs::write(&hook_path, &hook_body).expect("write hook");
    fs::set_permissions(
        &hook_path,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .expect("chmod hook");

    let stdin = r#"{"tool_input":{"command":"git status"}}"#;
    let output = std::process::Command::new("bash")
        .arg(&hook_path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(stdin.as_bytes())
                .unwrap();
            child.wait_with_output()
        })
        .expect("run hook");

    assert!(output.status.success(), "hook should exit 0");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(real_binary),
        "rewrite output should survive non-zero RTK exit, got stdout: {stdout:?}, stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.contains("Headroom RTK auto-rewrite"),
        "should still emit a rewrite hookSpecificOutput payload"
    );

    let _ = fs::remove_dir_all(root);
}

// ── Lifecycle integration tests ──────────────────────────────────────────
//
// These tests drive `apply_client_setup` / `verify_client_setup` /
// `disable_client_setup` / `clear_client_setups` against a temp $HOME so we
// catch regressions in the user-visible setup-then-teardown flow. Tests are
// serialized via `serial_test` because they mutate process-wide env vars
// (HOME, XDG_DATA_HOME, SHELL).

#[test]
#[serial_test::serial]
// lifecycle-intent: preview,backup,apply,verify,off
fn gemini_setup_writes_verifies_and_cleans_sidecar_only() {
    let home = TestHome::new();
    let sidecar = home.path().join(".gemini").join(SWITCHBOARD_ROUTING_FILE);
    fs::create_dir_all(sidecar.parent().unwrap()).expect("create gemini dir");
    fs::write(&sidecar, "# user note\nkeep this\n").expect("seed sidecar");

    let result = super::super::apply_client_setup("gemini_cli").expect("apply gemini setup");
    assert!(result.applied);
    assert!(!result.already_configured);
    assert!(result
        .changed_files
        .contains(&home.path().join(".zprofile").display().to_string()));
    assert!(result
        .changed_files
        .contains(&sidecar.display().to_string()));
    assert_eq!(result.backup_files.len(), 1);
    assert!(result.verification.verified);
    assert!(result.summary.contains("Switchboard sidecar written"));

    let content = fs::read_to_string(&sidecar).expect("read sidecar");
    assert!(content.contains("# user note\nkeep this"));
    assert!(content.contains("# >>> ai-switchboard:gemini_cli >>>"));
    assert!(content.contains(super::super::HEADROOM_OPENAI_BASE_URL));
    let shell_content = fs::read_to_string(home.path().join(".zprofile")).expect("read shell");
    assert!(shell_content.contains("GOOGLE_GEMINI_BASE_URL=http://127.0.0.1:6767"));
    assert!(shell_content.contains("GEMINI_BASE_URL=http://127.0.0.1:6767"));

    let drifted = content.replace(super::super::HEADROOM_OPENAI_BASE_URL, "http://127.0.0.1:1");
    fs::write(&sidecar, drifted).expect("drift gemini sidecar");
    let drift_verification =
        super::super::verify_client_setup("gemini_cli").expect("verify drifted gemini setup");
    assert!(!drift_verification.verified);
    let repaired = super::super::apply_client_setup("gemini_cli").expect("repair gemini setup");
    assert!(repaired.verification.verified);

    let detected_clients = vec![ClientStatus {
        id: "gemini_cli".into(),
        name: "Gemini CLI".into(),
        installed: true,
        configured: false,
        health: ClientHealth::Attention,
        notes: vec![
            "Gemini binary: /opt/homebrew/bin/gemini".into(),
            format!(
                "Gemini config surface: {}",
                home.path().join(".gemini").display()
            ),
        ],
    }];
    let connectors = list_client_connectors(&detected_clients).expect("list connectors");
    let gemini = connectors
        .iter()
        .find(|connector| connector.client_id == "gemini_cli")
        .expect("gemini connector");
    assert!(gemini.enabled);
    assert!(gemini.verified);
    assert!(gemini.last_configured_at.is_some());
    assert!(gemini
        .automation_path
        .iter()
        .all(|stage| stage.status == "ready"));

    super::super::disable_client_setup("gemini_cli").expect("disable gemini setup");
    let content = fs::read_to_string(&sidecar).expect("read cleaned sidecar");
    assert_eq!(content, "# user note\nkeep this\n");
    let shell_content = fs::read_to_string(home.path().join(".zprofile")).expect("read shell");
    assert!(!shell_content.contains("GOOGLE_GEMINI_BASE_URL"));
    let verification =
        super::super::verify_client_setup("gemini_cli").expect("verify cleaned gemini setup");
    assert!(!verification.verified);
    let cleaned_once = fs::read_to_string(&sidecar).expect("read gemini after first off");
    super::super::disable_client_setup("gemini_cli").expect("repeat disable gemini setup");
    assert_eq!(
        fs::read_to_string(&sidecar).expect("read gemini after second off"),
        cleaned_once
    );
}

#[test]
#[serial_test::serial]
fn gemini_verification_fails_closed_for_each_drifted_shell_export() {
    let home = TestHome::new();
    let sidecar = home.path().join(".gemini").join(SWITCHBOARD_ROUTING_FILE);
    fs::create_dir_all(sidecar.parent().unwrap()).expect("create gemini dir");
    fs::write(&sidecar, "# user note\nkeep this\n").expect("seed sidecar");
    let applied = super::super::apply_client_setup("gemini_cli").expect("apply gemini setup");
    let shell_paths = applied
        .changed_files
        .iter()
        .map(PathBuf::from)
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name != SWITCHBOARD_ROUTING_FILE)
        })
        .collect::<Vec<_>>();
    assert!(
        !shell_paths.is_empty(),
        "apply should report Gemini shell targets"
    );
    let exports = [
        (
            "GOOGLE_GEMINI_BASE_URL",
            "http://127.0.0.1:6767",
            "http://127.0.0.1:1",
        ),
        (
            "GEMINI_BASE_URL",
            "http://127.0.0.1:6767",
            "http://127.0.0.1:2",
        ),
        ("GEMINI_API_KEY", "headroom-local", "wrong-local-key"),
    ];
    for (key, expected, drifted) in exports {
        let expected_line = format!("export {key}={expected}");
        let drifted_line = format!("export {key}={drifted}");
        let mut drifted_target = false;
        for shell_path in &shell_paths {
            let shell = fs::read_to_string(shell_path).expect("read gemini shell");
            if shell.contains(&expected_line) {
                fs::write(shell_path, shell.replace(&expected_line, &drifted_line))
                    .expect("write drifted gemini shell");
                drifted_target = true;
            }
        }
        assert!(drifted_target, "missing {key} before drift");

        let verification =
            super::super::verify_client_setup("gemini_cli").expect("verify drifted gemini shell");
        assert!(!verification.verified, "verification should fail for {key}");
        let repaired = super::super::apply_client_setup("gemini_cli").expect("repair gemini shell");
        assert!(
            repaired.verification.verified,
            "repair should restore {key}"
        );
    }
}
