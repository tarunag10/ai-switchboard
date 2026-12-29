use super::*;

#[test]
fn collect_native_extensions_walks_recursively_and_filters_by_extension() {
    let root = unique_temp_dir("collect-natives");
    let sp = root.join("site-packages");
    let pkg = sp.join("torch").join("_C");
    fs::create_dir_all(&pkg).expect("nested dirs");
    // Should be collected:
    fs::write(sp.join("mmh3.cpython-312-darwin.so"), b"").expect("so file");
    fs::write(pkg.join("libtorch_python.dylib"), b"").expect("dylib file");
    fs::write(
        sp.join("hnswlib").join("hnswlib.cpython-312-darwin.so"),
        b"",
    )
    .or_else(|_| {
        fs::create_dir_all(sp.join("hnswlib")).and_then(|_| {
            fs::write(
                sp.join("hnswlib").join("hnswlib.cpython-312-darwin.so"),
                b"",
            )
        })
    })
    .expect("nested so");
    // Should NOT be collected:
    fs::write(sp.join("README.md"), b"docs").expect("md file");
    fs::write(sp.join("module.py"), b"code").expect("py file");
    fs::write(pkg.join("_C.pyi"), b"stubs").expect("pyi file");

    let mut paths = Vec::new();
    super::super::collect_native_extensions(&sp, &mut paths).expect("walk ok");
    paths.sort();

    assert_eq!(paths.len(), 3, "expected 3 native files, got {paths:?}");
    assert!(paths
        .iter()
        .any(|p| p.ends_with("mmh3.cpython-312-darwin.so")));
    assert!(paths.iter().any(|p| p.ends_with("libtorch_python.dylib")));
    assert!(paths
        .iter()
        .any(|p| p.ends_with("hnswlib.cpython-312-darwin.so")));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn ad_hoc_sign_venv_natives_returns_zero_when_site_packages_missing() {
    // Fresh venv dir with no lib/python3.12/site-packages subtree — the
    // helper must silently return 0 rather than error. This is the path
    // exercised on every install before pip has populated the venv.
    let (root, _runtime, manager) = seed_test_runtime("codesign-no-sitepackages");
    assert_eq!(manager.ad_hoc_sign_venv_natives(), 0);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn commit_headroom_upgrade_removes_lock_backup() {
    let (root, _runtime, manager) = seed_test_runtime("commit-lock-backup");
    let lock_backup = manager.lock_backup_path();
    fs::write(&lock_backup, b"old-lock==1.0\n").expect("seed lock backup");

    manager.commit_headroom_upgrade().expect("commit ok");

    assert!(
        !lock_backup.exists(),
        "in-place lock backup should be removed on commit"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn write_and_read_in_place_marker_roundtrip() {
    let (root, _runtime, manager) = seed_test_runtime("marker-roundtrip");
    let lock_backup = manager.lock_backup_path();
    fs::write(&lock_backup, b"old-lock\n").expect("seed lock backup");

    manager
        .write_upgrade_marker("0.11.0", Some("0.10.8"), Some(&lock_backup))
        .expect("marker");

    let (prev, target, backup) = manager
        .read_in_place_marker()
        .expect("marker should parse as in-place");
    assert_eq!(prev, "0.10.8");
    assert_eq!(target, "0.11.0");
    assert_eq!(backup.as_deref(), Some(lock_backup.as_path()));

    // Atomic-rebuild markers (no previous_version) must not parse as in-place.
    manager
        .write_upgrade_marker("0.11.0", None, None)
        .expect("atomic marker");
    assert!(manager.read_in_place_marker().is_none());

    // Wheel-only shape (previous_version but no lock backup).
    manager
        .write_upgrade_marker("0.10.8", Some("0.10.7"), None)
        .expect("wheel-only marker");
    let (prev, target, backup) = manager.read_in_place_marker().expect("parse");
    assert_eq!(prev, "0.10.7");
    assert_eq!(target, "0.10.8");
    assert!(backup.is_none());

    let _ = fs::remove_dir_all(root);
}

#[test]
fn update_headroom_receipt_after_in_place_upgrade_rewrites_artifact() {
    // Guards the legacy-sha migration path. When LEGACY_REQUIREMENTS_LOCK_SHAS
    // is empty (current state after the 0.19.0 lock regen), there is no
    // legacy fixture to inject — re-enable when a future cosmetic-only lock
    // change re-populates the list.
    if super::super::LEGACY_REQUIREMENTS_LOCK_SHAS.is_empty() {
        return;
    }
    let (root, runtime, manager) = seed_test_runtime("receipt-rewrite");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": "0.10.4",
            "artifact": {
                "url": "https://old.example/headroom_ai-0.10.4.whl",
                "sha256": "oldoldold",
                "requirementsLockSha256": super::super::LEGACY_REQUIREMENTS_LOCK_SHAS[0],
            },
            "mcp": { "configured": false },
        }))
        .unwrap(),
    )
    .expect("seed receipt");

    let release = HeadroomRelease {
        version: "0.10.8".into(),
        wheel_url: "https://new.example/headroom_ai-0.10.8.whl".into(),
        sha256: "newnewnew".into(),
    };
    let mcp = serde_json::json!({ "configured": true, "proxyUrl": "http://127.0.0.1:6767" });
    manager
        .update_headroom_receipt_after_in_place_upgrade(&release, mcp.clone())
        .expect("receipt update ok");

    let receipt: serde_json::Value = serde_json::from_slice(
        &fs::read(runtime.tools_dir.join("headroom.json")).expect("read receipt"),
    )
    .expect("parse receipt");
    assert_eq!(receipt["version"], "0.10.8");
    assert_eq!(receipt["artifact"]["url"], release.wheel_url);
    assert_eq!(receipt["artifact"]["sha256"], release.sha256);
    assert_eq!(
        receipt["artifact"]["requirementsLockSha256"],
        requirements_lock_sha(super::super::bootstrap_requirements_lock()),
        "legacy sha must be migrated to the comment-insensitive form"
    );
    assert_eq!(receipt["mcp"], mcp);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rollback_headroom_upgrade_restores_from_backup() {
    // Simulate state after a boot-validation failure: a NEW venv is live
    // at venv_dir, the previous one is at venv_dir.backup, and the old
    // receipt is snapshotted.
    let (root, runtime, manager) = seed_test_runtime("rollback");
    let backup = manager.venv_backup_dir();

    // "Move" the current live venv to backup and create a fake "new" venv.
    fs::rename(&runtime.venv_dir, &backup).expect("move aside");
    fs::create_dir_all(&runtime.venv_dir).expect("new venv dir");
    fs::write(runtime.venv_dir.join("new-marker"), b"new").expect("new marker");
    fs::copy(
        runtime.tools_dir.join("headroom.json"),
        manager.headroom_receipt_backup_path(),
    )
    .expect("snapshot receipt");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        br#"{"version":"9.9.9"}"#,
    )
    .expect("new receipt");

    manager
        .rollback_headroom_upgrade()
        .expect("rollback succeeds");

    // The live venv should now be the original (contains "marker", not "new-marker").
    assert!(
        runtime.venv_dir.join("marker").exists(),
        "restored marker present"
    );
    assert!(
        !runtime.venv_dir.join("new-marker").exists(),
        "new venv wiped"
    );
    assert!(!backup.exists(), "backup consumed");
    let receipt = fs::read(runtime.tools_dir.join("headroom.json")).expect("receipt");
    assert!(
        String::from_utf8_lossy(&receipt).contains("0.0.1"),
        "receipt restored to previous: {}",
        String::from_utf8_lossy(&receipt)
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rollback_headroom_upgrade_is_noop_without_backup() {
    let (root, _runtime, manager) = seed_test_runtime("rollback-noop");
    manager.rollback_headroom_upgrade().expect("noop ok");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn recover_from_interrupted_upgrade_restores_backup_as_live() {
    // Simulate an interrupted upgrade: marker present, venv.backup has
    // the real old venv, venv has some partial new content.
    let (root, runtime, manager) = seed_test_runtime("interrupted");
    let backup = manager.venv_backup_dir();

    // Move original venv aside (as atomic_upgrade would).
    fs::rename(&runtime.venv_dir, &backup).expect("move aside");
    // Simulate a partial new venv left by an interrupted pip install.
    fs::create_dir_all(&runtime.venv_dir).expect("partial venv");
    fs::write(runtime.venv_dir.join("partial-marker"), b"interrupted").expect("partial");
    // Marker file and receipt backup (written by atomic_upgrade).
    manager
        .write_upgrade_marker("0.8.2", None, None)
        .expect("marker");
    fs::copy(
        runtime.tools_dir.join("headroom.json"),
        manager.headroom_receipt_backup_path(),
    )
    .expect("receipt snapshot");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        br#"{"version":"9.9.9-partial"}"#,
    )
    .expect("new receipt");

    let recovered = manager.recover_from_interrupted_upgrade();
    assert!(recovered, "recovery should fire");

    // The live venv should be the restored original.
    assert!(
        runtime.venv_dir.join("marker").exists(),
        "original restored"
    );
    assert!(
        !runtime.venv_dir.join("partial-marker").exists(),
        "partial new venv discarded"
    );
    assert!(!backup.exists(), "backup consumed");
    assert!(
        !manager.upgrade_marker_path().exists(),
        "marker cleared after recovery"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn recover_from_interrupted_upgrade_is_noop_without_marker() {
    let (root, _runtime, manager) = seed_test_runtime("interrupted-noop");
    assert!(!manager.recover_from_interrupted_upgrade());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn recover_from_interrupted_upgrade_handles_wheel_only_marker() {
    // In-place marker without a lock backup (wheel-only interrupted
    // upgrade). The pip reinstall inside recovery fails harmlessly without
    // a real python; we only assert the file-manipulation side: receipt
    // restored, marker cleared.
    let (root, runtime, manager) = seed_test_runtime("recover-wheel-only");
    manager
        .write_upgrade_marker("0.10.8", Some("0.10.7"), None)
        .expect("marker");
    fs::write(
        manager.headroom_receipt_backup_path(),
        br#"{"version":"0.10.7"}"#,
    )
    .expect("receipt snapshot");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        br#"{"version":"0.10.8-partial"}"#,
    )
    .expect("partial receipt");

    assert!(manager.recover_from_interrupted_upgrade());

    assert!(
        !manager.upgrade_marker_path().exists(),
        "marker cleared after recovery"
    );
    assert!(
        !manager.headroom_receipt_backup_path().exists(),
        "receipt backup consumed"
    );
    let receipt: serde_json::Value = serde_json::from_slice(
        &fs::read(runtime.tools_dir.join("headroom.json")).expect("read receipt"),
    )
    .expect("parse receipt");
    assert_eq!(receipt["version"], "0.10.7", "receipt restored to previous");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn recover_from_interrupted_upgrade_handles_in_place_marker_with_lock_backup() {
    // In-place marker with a lock backup. Recovery should: copy the lock
    // backup back to the active lock path, remove the backup, restore the
    // receipt, and clear the marker. Pip calls fail harmlessly without a
    // real python.
    let (root, runtime, manager) = seed_test_runtime("recover-lock-backup");
    let active_lock = manager.active_lock_path();
    let lock_backup = manager.lock_backup_path();
    fs::write(&active_lock, b"new-lock==2.0\n").expect("seed active lock");
    fs::write(&lock_backup, b"old-lock==1.0\n").expect("seed lock backup");

    manager
        .write_upgrade_marker("0.11.0", Some("0.10.8"), Some(&lock_backup))
        .expect("marker");
    fs::write(
        manager.headroom_receipt_backup_path(),
        br#"{"version":"0.10.8"}"#,
    )
    .expect("receipt snapshot");

    assert!(manager.recover_from_interrupted_upgrade());

    assert!(!manager.upgrade_marker_path().exists(), "marker cleared");
    assert!(!lock_backup.exists(), "lock backup consumed");
    assert_eq!(
        fs::read(&active_lock).expect("read active lock"),
        b"old-lock==1.0\n",
        "active lock rolled back to snapshot content"
    );
    assert!(!manager.headroom_receipt_backup_path().exists());
    let receipt: serde_json::Value = serde_json::from_slice(
        &fs::read(runtime.tools_dir.join("headroom.json")).expect("read receipt"),
    )
    .expect("parse receipt");
    assert_eq!(receipt["version"], "0.10.8");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn atomic_upgrade_purges_stale_backup_and_reports_failure_without_python() {
    // Without a real standalone python available, the upgrade will fail.
    // We still want to verify that a stale backup from a previous aborted
    // upgrade is removed before the attempt, and that the live venv is
    // preserved or restored byte-for-byte after the failure.
    let (root, runtime, manager) = seed_test_runtime("atomic-stale");

    // Pre-seed a stale backup (simulating a previous aborted upgrade).
    let stale_backup = manager.venv_backup_dir();
    fs::create_dir_all(&stale_backup).expect("stale backup");
    fs::write(stale_backup.join("stale-marker"), b"stale").expect("stale marker");

    // Fake release — bogus URL ensures download/install would fail even
    // if we somehow reached that step.
    let release = HeadroomRelease {
        version: "0.0.0-test".into(),
        wheel_url: "https://example.invalid/headroom.whl".into(),
        sha256: "deadbeef".into(),
    };

    let outcome = manager.atomic_upgrade_headroom(&release, |_| {}, true);

    match outcome {
        UpgradeOutcome::InstallFailed { .. } => {}
        UpgradeOutcome::InstalledPendingValidation { .. } => {
            panic!("unexpected success without python");
        }
    }

    // Live venv is still present with its original content. Depending on
    // which preflight failed, the old venv may never have been moved.
    assert!(
        runtime.venv_dir.join("marker").exists(),
        "original marker preserved or restored"
    );
    // Stale backup purged (either consumed during restore or cleaned at start).
    assert!(!stale_backup.exists(), "stale backup removed");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn requirements_are_stale_recognizes_legacy_sha_and_migrates_receipt() {
    if super::super::LEGACY_REQUIREMENTS_LOCK_SHAS.is_empty() {
        return;
    }
    let (root, runtime, manager) = seed_test_runtime("legacy-sha-migrate");
    let legacy_sha = super::super::LEGACY_REQUIREMENTS_LOCK_SHAS[0];
    let receipt_path = runtime.tools_dir.join("headroom.json");
    fs::write(
        &receipt_path,
        serde_json::to_vec(&serde_json::json!({
            "version": "0.2.50",
            "artifact": { "requirementsLockSha256": legacy_sha },
        }))
        .unwrap(),
    )
    .expect("receipt");

    assert!(
        !manager.requirements_are_stale(),
        "legacy sha should be treated as current"
    );

    let receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(&receipt_path).expect("receipt read")).expect("json");
    assert_eq!(
        receipt["artifact"]["requirementsLockSha256"],
        requirements_lock_sha(super::super::bootstrap_requirements_lock()),
        "receipt should be migrated to the new-format sha"
    );

    let _ = fs::remove_dir_all(root);
}
