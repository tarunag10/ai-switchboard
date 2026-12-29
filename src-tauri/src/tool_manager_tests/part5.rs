use super::*;

#[test]
fn requirements_are_stale_flags_unknown_sha() {
    let (root, runtime, manager) = seed_test_runtime("unknown-sha");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.2.45",
            "artifact": { "requirementsLockSha256": "deadbeef".repeat(8) },
        }))
        .unwrap(),
    )
    .expect("receipt");

    assert!(
        manager.requirements_are_stale(),
        "unknown sha must force a reinstall"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_skips_lock_snapshot_when_sha_matches() {
    let (root, runtime, manager) = seed_test_runtime("in-place-current");
    let current_sha = requirements_lock_sha(super::super::bootstrap_requirements_lock());
    // Receipt must be ≥ ATOMIC_REBUILD_FLOOR_VERSION or `prepare_in_place_upgrade`
    // forces an atomic rebuild before reaching the lock-snapshot logic.
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.20.0",
            "artifact": { "requirementsLockSha256": current_sha },
        }))
        .unwrap(),
    )
    .expect("receipt");

    let ctx = manager
        .prepare_in_place_upgrade()
        .expect("eligible for in-place");
    assert_eq!(ctx.previous_version, "0.20.0");
    assert!(
        ctx.previous_lock_backup.is_none(),
        "lock unchanged => no snapshot"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_skips_lock_snapshot_when_stored_sha_is_legacy() {
    if super::super::LEGACY_REQUIREMENTS_LOCK_SHAS.is_empty() {
        return;
    }
    let (root, runtime, manager) = seed_test_runtime("in-place-legacy");
    let legacy_sha = super::super::LEGACY_REQUIREMENTS_LOCK_SHAS[0];
    // Receipt must be ≥ ATOMIC_REBUILD_FLOOR_VERSION; this test exercises
    // the legacy-sha path, not the version-floor path.
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.20.0",
            "artifact": { "requirementsLockSha256": legacy_sha },
        }))
        .unwrap(),
    )
    .expect("receipt");

    let ctx = manager
        .prepare_in_place_upgrade()
        .expect("eligible for in-place");
    assert_eq!(ctx.previous_version, "0.20.0");
    assert!(ctx.previous_lock_backup.is_none());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_snapshots_lock_when_pins_differ() {
    let (root, runtime, manager) = seed_test_runtime("in-place-lock-churn");
    // Receipt must be ≥ ATOMIC_REBUILD_FLOOR_VERSION; this test is about
    // the lock-snapshot path, not the version-floor path (covered by
    // `receipt_requires_atomic_rebuild_below_floor`).
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.20.0",
            "artifact": { "requirementsLockSha256": "deadbeef".repeat(8) },
        }))
        .unwrap(),
    )
    .expect("receipt");
    fs::write(manager.active_lock_path(), b"old-lock-content==1.0\n").expect("seed active lock");

    let ctx = manager
        .prepare_in_place_upgrade()
        .expect("eligible for in-place");
    assert_eq!(ctx.previous_version, "0.20.0");
    let backup = ctx
        .previous_lock_backup
        .as_ref()
        .expect("lock changed => snapshot taken");
    assert_eq!(
        fs::read(backup).expect("backup readable"),
        b"old-lock-content==1.0\n"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_falls_back_to_atomic_when_lock_missing() {
    // Lock pins differ AND the active lock is missing on disk => caller
    // should fall through to the full atomic rebuild so rollback stays
    // safe. Receipt must be ≥ ATOMIC_REBUILD_FLOOR_VERSION so the
    // version-floor early-return doesn't pre-empt the assertion target.
    let (root, runtime, manager) = seed_test_runtime("in-place-no-lock-on-disk");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.20.0",
            "artifact": { "requirementsLockSha256": "deadbeef".repeat(8) },
        }))
        .unwrap(),
    )
    .expect("receipt");
    // no active lock written
    assert!(manager.prepare_in_place_upgrade().is_none());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_skipped_without_installed_version() {
    let (root, runtime, manager) = seed_test_runtime("in-place-no-receipt");
    fs::remove_file(runtime.tools_dir.join("headroom.json")).expect("drop receipt");
    assert!(manager.prepare_in_place_upgrade().is_none());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn prepare_in_place_falls_back_to_atomic_when_receipt_predates_floor() {
    // 0.8.2 (shipped in headroom-desktop 0.2.50-rc.1 and the fallback
    // version on every Sentry boot-validation stall observed for 0.3.6)
    // is below the 0.10.0 floor. Force the rebuild even when the lock
    // snapshot is takeable.
    let (root, runtime, manager) = seed_test_runtime("in-place-pre-floor");
    let current_sha = requirements_lock_sha(super::super::bootstrap_requirements_lock());
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.8.2",
            "artifact": { "requirementsLockSha256": current_sha },
        }))
        .unwrap(),
    )
    .expect("receipt");
    fs::write(manager.active_lock_path(), b"old-lock-content==1.0\n").expect("seed active lock");
    assert!(
        manager.prepare_in_place_upgrade().is_none(),
        "0.8.2 receipt must force atomic rebuild even when lock snapshot is takeable"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn repair_stale_requirements_updates_receipt_and_emits_progress() {
    let (root, runtime, manager) = seed_test_runtime("repair-requirements");
    write_executable(&runtime.managed_python(), "#!/bin/sh\nexit 0\n");
    write_executable(&manager.headroom_entrypoint(), "#!/bin/sh\nexit 0\n");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        br#"{
            "version":"0.8.2",
            "artifact":{"requirementsLockSha256":"stale"},
            "mcp":{"configured":false}
        }"#,
    )
    .expect("seed receipt");

    let mut steps = Vec::new();
    manager
        .repair_stale_requirements_with_progress(|step| steps.push(step.step.to_string()))
        .expect("repair succeeds");

    assert!(steps.iter().any(|step| step == "Repairing dependencies"));
    assert!(steps.iter().any(|step| step == "Configuring integrations"));
    assert!(steps.iter().any(|step| step == "Repair complete"));

    let receipt = fs::read(runtime.tools_dir.join("headroom.json")).expect("receipt");
    let receipt: serde_json::Value = serde_json::from_slice(&receipt).expect("receipt json");
    assert_eq!(
        receipt["artifact"]["requirementsLockSha256"],
        requirements_lock_sha(super::super::bootstrap_requirements_lock())
    );
    assert_eq!(receipt["mcp"]["configured"], true);

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_headroom_succeeds_with_executable_python() {
    let (root, runtime, manager) = seed_test_runtime("smoke-ok");
    write_executable(&runtime.managed_python(), "#!/bin/sh\nexit 0\n");

    manager
        .smoke_test_headroom_with_timeout(super::super::HEADROOM_SMOKE_TEST_TIMEOUT)
        .expect("smoke test succeeds");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_headroom_returns_command_failure_output_on_nonzero_exit() {
    let (root, runtime, manager) = seed_test_runtime("smoke-fail");
    write_executable(
        &runtime.managed_python(),
        "#!/bin/sh\necho failure-stdout\necho failure-stderr >&2\nexit 7\n",
    );

    let err = manager
        .smoke_test_headroom_with_timeout(super::super::HEADROOM_SMOKE_TEST_TIMEOUT)
        .expect_err("smoke test should fail");
    let failure = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<CommandFailure>())
        .expect("command failure");
    assert_eq!(failure.exit_code, Some(7));
    assert!(failure.stdout.contains("failure-stdout"));
    assert!(failure.stderr.contains("failure-stderr"));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_markitdown_is_noop_when_not_installed() {
    let (root, _runtime, manager) = seed_test_runtime("markitdown-smoke-absent");
    manager
        .smoke_test_markitdown_with_timeout(Duration::from_secs(2))
        .expect("no-op when markitdown is absent");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_ponytail_is_noop_when_not_installed() {
    let (root, _runtime, manager) = seed_test_runtime("ponytail-smoke-absent");
    manager
        .smoke_test_ponytail()
        .expect("no-op when ponytail receipt is absent");
    let _ = fs::remove_dir_all(root);
}

#[test]
#[serial_test::serial]
fn ponytail_disabled_receipt_reports_installed_not_missing() {
    // A bundled receipt with enabled:false means the app owns no active
    // guidance blocks, but the card remains installed and can be enabled.
    let _home = TestHome::new("ponytail-disabled-home");
    let (root, runtime, manager) = seed_test_runtime("ponytail-disabled");
    fs::write(
        runtime.tools_dir.join("ponytail.json"),
        br#"{"version":"4.9.0","enabled":false,"delivery":"bundled_guidance","sourceCommit":"2ed6c52c9d7e5e56942508591085fd45dea277d3","bundledResources":["ponytail","ponytail-review","ponytail-audit","ponytail-debt","ponytail-gain","ponytail-help"],"activeProfile":"ponytail","commandsExposed":false,"ownedClients":{},"legacyCleanupPending":[]}"#,
    )
    .expect("receipt");
    assert!(matches!(
        manager.detect_status("ponytail"),
        crate::models::ToolStatus::Healthy
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn uninstall_ponytail_is_noop_without_receipt() {
    // Cleanup must not touch client guidance or plugin config without an
    // app-owned receipt.
    let (root, _runtime, manager) = seed_test_runtime("ponytail-uninstall-noreceipt");
    manager
        .uninstall_ponytail()
        .expect("no-op when ponytail receipt is absent");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_markitdown_succeeds_when_entrypoint_runs() {
    let (root, runtime, manager) = seed_test_runtime("markitdown-smoke-ok");
    fs::write(
        runtime.tools_dir.join("markitdown.json"),
        br#"{"version":"0.1.6","enabled":true}"#,
    )
    .expect("receipt");
    write_executable(&manager.markitdown_entrypoint(), "#!/bin/sh\nexit 0\n");

    manager
        .smoke_test_markitdown_with_timeout(super::super::HEADROOM_SMOKE_TEST_TIMEOUT)
        .expect("smoke test succeeds");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_markitdown_fails_on_nonzero_exit() {
    let (root, runtime, manager) = seed_test_runtime("markitdown-smoke-fail");
    fs::write(
        runtime.tools_dir.join("markitdown.json"),
        br#"{"version":"0.1.6","enabled":true}"#,
    )
    .expect("receipt");
    write_executable(&manager.markitdown_entrypoint(), "#!/bin/sh\nexit 3\n");

    manager
        .smoke_test_markitdown_with_timeout(super::super::HEADROOM_SMOKE_TEST_TIMEOUT)
        .expect_err("smoke test should fail");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_headroom_repairs_pydantic_core_skew_and_retries() {
    let (root, runtime, manager) = seed_test_runtime("smoke-pydantic-skew");
    let state_file = root.join("smoke-attempts");
    let pip_log = root.join("pip-args");
    let script = format!(
        r#"#!/bin/sh
case "$1" in
  -c)
if [ -f '{state}' ]; then
  exit 0
fi
touch '{state}'
cat >&2 <<'EOF'
Traceback (most recent call last):
  File "<string>", line 1, in <module>
SystemError: The installed pydantic-core version (2.41.5) is incompatible with the current pydantic version, which requires 2.46.3. If you encounter this error, make sure that you haven't upgraded pydantic-core manually.
EOF
exit 1
;;
  -m)
echo "$@" >> '{pip_log}'
exit 0
;;
esac
exit 0
"#,
        state = state_file.display(),
        pip_log = pip_log.display(),
    );
    write_executable(&runtime.managed_python(), &script);

    manager
        .smoke_test_headroom()
        .expect("repair should let smoke retry succeed");

    let pip_args = fs::read_to_string(&pip_log).expect("pip log written");
    assert!(
        pip_args.contains("pydantic-core==2.46.3"),
        "expected repair to install pydantic-core==2.46.3, got: {pip_args}"
    );
    // pydantic itself must also be force-reinstalled to collapse any
    // duplicate dist-info dirs that cause the flip-flop skew.
    let pydantic_invocations = pip_args
        .lines()
        .filter(|line| {
            line.contains("--force-reinstall")
                && line.split_whitespace().any(|tok| tok == "pydantic")
        })
        .count();
    assert_eq!(
        pydantic_invocations, 1,
        "expected exactly one force-reinstall of pydantic, got: {pip_args}"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_headroom_does_not_repair_unrelated_failures() {
    let (root, runtime, manager) = seed_test_runtime("smoke-unrelated-fail");
    let state_file = root.join("attempts");
    let script = format!(
        "#!/bin/sh\necho >> '{state}'\necho boom >&2\nexit 1\n",
        state = state_file.display(),
    );
    write_executable(&runtime.managed_python(), &script);

    let err = manager
        .smoke_test_headroom()
        .expect_err("smoke should fail without retry");
    let failure = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<CommandFailure>())
        .expect("command failure");
    assert_eq!(failure.exit_code, Some(1));

    let attempts = fs::read_to_string(&state_file).expect("attempts log");
    assert_eq!(
        attempts.lines().count(),
        1,
        "non-skew failures should not retry"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn smoke_test_headroom_times_out() {
    let (root, runtime, manager) = seed_test_runtime("smoke-timeout");
    write_executable(&runtime.managed_python(), "#!/bin/sh\nsleep 1\n");

    let err = manager
        .smoke_test_headroom_with_timeout(Duration::from_millis(100))
        .expect_err("smoke test should time out");
    let failure = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<CommandFailure>())
        .expect("command failure");
    assert_eq!(failure.exit_code, None);
    assert!(failure.stderr.contains("command timed out after 100ms"));

    let _ = fs::remove_dir_all(root);
}
