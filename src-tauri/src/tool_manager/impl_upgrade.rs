use super::*;

impl ToolManager {
    /// Apply an ad-hoc codesign signature to every native extension (.so /
    /// .dylib) under the venv's site-packages. PyPI wheels arrive unsigned,
    /// and some endpoint protection (EDR) tooling either blocks unsigned
    /// freshly-extracted binaries outright or makes them slower to load on
    /// first execution. An ad-hoc signature (`codesign --force --sign -`)
    /// satisfies macOS Gatekeeper's "signed" check and clears at least one
    /// class of EDR heuristic without us shipping a Developer ID at runtime.
    ///
    /// Best-effort: failures are logged and ignored. The install must not
    /// fail because codesign couldn't sign one file — the smoke test that
    /// follows is the real gate.
    pub(crate) fn ad_hoc_sign_venv_natives(&self) -> usize {
        if !cfg!(target_os = "macos") {
            return 0;
        }
        let site_packages = self
            .runtime
            .venv_dir
            .join("lib")
            .join("python3.12")
            .join("site-packages");
        if !site_packages.exists() {
            return 0;
        }
        let mut native_paths: Vec<PathBuf> = Vec::new();
        if let Err(err) = collect_native_extensions(&site_packages, &mut native_paths) {
            log::warn!(
                "ad-hoc codesign skipped: failed to walk {}: {err:#}",
                site_packages.display()
            );
            return 0;
        }
        if native_paths.is_empty() {
            return 0;
        }
        let total = native_paths.len();
        // One codesign invocation can accept many file arguments; ARG_MAX
        // (~256KB on macOS) is well above what we'd hit even with 1000+
        // long paths, so we avoid the per-file fork-exec overhead.
        let output = Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .args(&native_paths)
            .output();
        match output {
            Ok(out) if out.status.success() => {
                log::info!("ad-hoc codesign signed {total} venv native extensions");
                total
            }
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr);
                log::warn!(
                    "ad-hoc codesign exited {:?} for {total} files: {}",
                    out.status.code(),
                    stderr.trim()
                );
                0
            }
            Err(err) => {
                log::warn!("ad-hoc codesign failed to spawn: {err:#}");
                0
            }
        }
    }

    pub(crate) fn venv_backup_dir(&self) -> PathBuf {
        let mut dir = self.runtime.venv_dir.clone();
        let file_name = format!(
            "{}.backup",
            dir.file_name().and_then(|n| n.to_str()).unwrap_or("venv")
        );
        dir.set_file_name(file_name);
        dir
    }

    pub(crate) fn headroom_receipt_path(&self) -> PathBuf {
        self.runtime.tools_dir.join("headroom.json")
    }

    pub(crate) fn headroom_receipt_backup_path(&self) -> PathBuf {
        self.runtime.tools_dir.join("headroom.json.backup")
    }

    pub(crate) fn upgrade_marker_path(&self) -> PathBuf {
        self.runtime.runtime_dir.join("upgrade.in_progress.json")
    }

    pub(crate) fn write_upgrade_marker(
        &self,
        target_version: &str,
        in_place_previous_version: Option<&str>,
        in_place_previous_lock_backup: Option<&Path>,
    ) -> Result<()> {
        let marker = self.upgrade_marker_path();
        let mut body = json!({
            "target_version": target_version,
            "started_at": Utc::now().to_rfc3339(),
        });
        if let Some(previous) = in_place_previous_version {
            body["in_place"] = json!(true);
            body["previous_version"] = json!(previous);
        }
        if let Some(backup) = in_place_previous_lock_backup {
            body["previous_lock_backup"] = json!(backup);
        }
        std::fs::write(&marker, serde_json::to_vec_pretty(&body)?)
            .with_context(|| format!("writing {}", marker.display()))?;
        Ok(())
    }

    /// Read the in-progress upgrade marker and, if it records an in-place
    /// upgrade, return (previous_version, target_version, previous_lock_backup).
    /// Returns None for missing markers and for full-venv-rebuild markers.
    pub(crate) fn read_in_place_marker(&self) -> Option<(String, String, Option<PathBuf>)> {
        let bytes = std::fs::read(self.upgrade_marker_path()).ok()?;
        let body: Value = serde_json::from_slice(&bytes).ok()?;
        if body.get("in_place").and_then(|v| v.as_bool()) != Some(true) {
            return None;
        }
        let previous = body.get("previous_version")?.as_str()?.to_string();
        let target = body.get("target_version")?.as_str()?.to_string();
        let lock_backup = body
            .get("previous_lock_backup")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        Some((previous, target, lock_backup))
    }

    pub(crate) fn clear_upgrade_marker(&self) {
        let _ = std::fs::remove_file(self.upgrade_marker_path());
    }

    /// Inspect disk state for the signature of an interrupted previous upgrade
    /// and restore the backup venv as the live venv if so.
    ///
    /// Interrupted = upgrade marker file present. The backup venv is treated
    /// as the canonical "old, working" one; the live venv (if any) is whatever
    /// partial state was left behind. Safe to call at every upgrade entry.
    ///
    /// Returns true if recovery was performed.
    pub fn recover_from_interrupted_upgrade(&self) -> bool {
        let marker = self.upgrade_marker_path();
        if !marker.exists() {
            return false;
        }

        // In-place recovery: pip install is atomic per-package, so the venv
        // may be in a mixed state (some packages at target pins, others at
        // previous pins). Restore deps from the lock snapshot (if the
        // interrupted upgrade took that path) and force-reinstall the prior
        // headroom-ai so the next launch starts from a known-good state.
        // `check_headroom_upgrade` will then retry the swap fresh.
        if let Some((previous_version, _target, previous_lock_backup)) = self.read_in_place_marker()
        {
            log::info!(
                "recover_from_interrupted_upgrade: in-place upgrade was in progress; \
                 reinstalling previous headroom-ai {previous_version}"
            );
            if let Some(ref backup) = previous_lock_backup {
                let _ = self.pip_restore_deps_from_backup(backup);
                let _ = std::fs::copy(backup, self.active_lock_path());
                let _ = std::fs::remove_file(backup);
            }
            let _ = self.pip_force_reinstall_headroom_version(&previous_version);
            let receipt_backup = self.headroom_receipt_backup_path();
            let receipt_path = self.headroom_receipt_path();
            if receipt_backup.exists() {
                let _ = std::fs::copy(&receipt_backup, &receipt_path);
                let _ = std::fs::remove_file(&receipt_backup);
            }
            self.clear_upgrade_marker();
            return true;
        }

        let backup_dir = self.venv_backup_dir();
        let venv_dir = &self.runtime.venv_dir;
        let receipt_backup = self.headroom_receipt_backup_path();
        let receipt_path = self.headroom_receipt_path();

        log::info!(
            "recover_from_interrupted_upgrade: found stale marker at {}; restoring backup",
            marker.display()
        );

        if backup_dir.exists() {
            // The live venv (if present) is a partial/unknown new install.
            // Blow it away and put the backup back in its place.
            if venv_dir.exists() {
                if let Err(err) = std::fs::remove_dir_all(venv_dir) {
                    log::error!(
                        "recover_from_interrupted_upgrade: failed to remove partial venv at {}: {err}",
                        venv_dir.display()
                    );
                    // Leave everything in place; clearing the marker would be
                    // worse than leaving it for a later manual intervention.
                    return false;
                }
            }
            if let Err(err) = std::fs::rename(&backup_dir, venv_dir) {
                log::error!(
                    "recover_from_interrupted_upgrade: failed to restore venv from {}: {err}",
                    backup_dir.display()
                );
                return false;
            }
            if receipt_backup.exists() {
                let _ = std::fs::copy(&receipt_backup, &receipt_path);
                let _ = std::fs::remove_file(&receipt_backup);
            }
        } else {
            // No backup to restore from. Rare — the user (or a script) deleted
            // the backup dir while the marker was still live. Best we can do
            // is clear the marker so we don't loop on this state.
            log::warn!(
                "recover_from_interrupted_upgrade: no backup at {}; clearing marker",
                backup_dir.display()
            );
        }
        self.clear_upgrade_marker();
        true
    }

    /// Atomic runtime upgrade. Moves the current venv aside, creates a fresh
    /// venv at the original path, installs the new release, runs a smoke test.
    ///
    /// On success: returns `InstalledPendingValidation` — the backup is **still
    /// on disk** and the caller must call either [`commit_headroom_upgrade`] (if
    /// the new proxy boots) or [`rollback_headroom_upgrade`] (if it doesn't).
    ///
    /// On failure in any install step: rolls back internally, restoring the
    /// previous venv + receipt byte-for-byte, and returns `InstallFailed`.
    ///
    /// `force_rebuild` skips the in-place upgrade attempt and goes straight
    /// to the move-aside-and-rebuild path. Used by the user-facing "Retry
    /// with full rebuild" recovery flow when an in-place upgrade installed
    /// cleanly but boot validation failed (typically an ABI mismatch in
    /// native deps that pip can't detect).
    pub fn atomic_upgrade_headroom<F>(
        &self,
        release: &HeadroomRelease,
        mut progress: F,
        force_rebuild: bool,
    ) -> UpgradeOutcome
    where
        F: FnMut(BootstrapStepUpdate),
    {
        progress(BootstrapStepUpdate {
            step: "Preparing update",
            message: "Checking for previous upgrade state.".into(),
            eta_seconds: 2,
            percent: 5,
        });

        // If a prior upgrade was interrupted (process killed between
        // move-aside and success-commit), the backup is the REAL venv.
        // Restore it before doing anything destructive.
        let _recovered = self.recover_from_interrupted_upgrade();

        // In-place path: mutate the live venv rather than rebuilding it.
        // Covers both the wheel-only case (lock unchanged) and the lock-churn
        // case (`pip install --upgrade -r lock` reinstalls only the pins that
        // actually differ). Skipped when `force_rebuild` is set (user-
        // initiated recovery from a botched in-place upgrade) or when
        // `prepare_in_place_upgrade` decides the receipt isn't safe to
        // mutate in-place.
        if !force_rebuild {
            if let Some(ctx) = self.prepare_in_place_upgrade() {
                return self.in_place_upgrade_headroom(release, ctx, progress);
            }
        }

        let venv_dir = self.runtime.venv_dir.clone();
        let backup_dir = self.venv_backup_dir();
        let receipt_path = self.headroom_receipt_path();
        let receipt_backup = self.headroom_receipt_backup_path();

        // Best-effort: purge any leftover backup from a cleanly-completed
        // previous upgrade. recover_from_interrupted_upgrade above has
        // already handled any backup that belongs to an in-flight upgrade.
        if backup_dir.exists() {
            if let Err(err) = std::fs::remove_dir_all(&backup_dir) {
                return UpgradeOutcome::InstallFailed {
                    restored: false,
                    error: anyhow!(
                        "failed to remove stale venv backup at {}: {err}",
                        backup_dir.display()
                    ),
                };
            }
        }
        let _ = std::fs::remove_file(&receipt_backup);

        // Disk-space pre-check: building a fresh venv doubles space usage
        // momentarily. Refuse if less than 1 GB is free on the root volume.
        if let Some(avail) = available_disk_bytes(&self.runtime.root_dir) {
            const ONE_GB: u64 = 1_024 * 1_024 * 1_024;
            if avail < ONE_GB {
                return UpgradeOutcome::InstallFailed {
                    restored: false,
                    error: anyhow!(
                        "insufficient disk space for runtime upgrade: {} MB free, 1024 MB required",
                        avail / (1024 * 1024)
                    ),
                };
            }
        }

        // Move current venv + receipt aside. Write the in-progress marker
        // FIRST so that if we're killed between the rename and
        // commit/rollback, the next launch can recognize and recover.
        let had_live_venv = venv_dir.exists();
        if had_live_venv {
            if let Err(err) = self.write_upgrade_marker(&release.version, None, None) {
                return UpgradeOutcome::InstallFailed {
                    restored: false,
                    error: err.context("writing upgrade-in-progress marker"),
                };
            }
            if let Err(err) = std::fs::rename(&venv_dir, &backup_dir) {
                self.clear_upgrade_marker();
                return UpgradeOutcome::InstallFailed {
                    restored: false,
                    error: anyhow!("failed to move {} aside: {err}", venv_dir.display()),
                };
            }
        }
        let had_receipt = receipt_path.exists();
        if had_receipt {
            if let Err(err) = std::fs::copy(&receipt_path, &receipt_backup) {
                let restored = self.restore_venv_from_backup(had_live_venv);
                return UpgradeOutcome::InstallFailed {
                    restored,
                    error: anyhow!("failed to snapshot {}: {err}", receipt_path.display()),
                };
            }
        }

        progress(BootstrapStepUpdate {
            step: "Creating environment",
            message: "Creating isolated Headroom virtual environment.".into(),
            eta_seconds: 20,
            percent: 15,
        });

        if let Err(err) = self.create_managed_venv() {
            let restored = self.rollback_partial_upgrade(had_live_venv, had_receipt);
            return UpgradeOutcome::InstallFailed {
                restored,
                error: err.context("creating replacement Headroom virtualenv"),
            };
        }

        // install_headroom_release emits its own granular progress from ~40-90%.
        let pip_capture = std::cell::RefCell::new(PipOutputCapture::new(100));
        if let Err(err) = self.install_headroom_release(release, &mut progress, Some(&pip_capture))
        {
            let restored = self.rollback_partial_upgrade(had_live_venv, had_receipt);
            return UpgradeOutcome::InstallFailed {
                restored,
                error: err,
            };
        }

        progress(BootstrapStepUpdate {
            step: "Verifying install",
            message: "Running Headroom import smoke test.".into(),
            eta_seconds: 3,
            percent: 95,
        });

        if let Err(err) = self.smoke_test_headroom() {
            let restored = self.rollback_partial_upgrade(had_live_venv, had_receipt);
            return UpgradeOutcome::InstallFailed {
                restored,
                error: err,
            };
        }

        // Re-stamp the READY flag on the fresh venv. Without this,
        // `python_runtime_installed()` returns false (the flag lives inside
        // venv_dir, which was replaced during the swap), which would make
        // `ensure_headroom_running()` early-return without spawning the
        // new proxy — silently breaking boot validation.
        if let Err(err) = self.write_ready_flag() {
            let restored = self.rollback_partial_upgrade(had_live_venv, had_receipt);
            return UpgradeOutcome::InstallFailed {
                restored,
                error: err.context("writing READY flag on upgraded venv"),
            };
        }

        progress(BootstrapStepUpdate {
            step: "Install complete",
            message: "Install finished. Verifying Headroom boot…".into(),
            eta_seconds: 0,
            percent: 97,
        });

        UpgradeOutcome::InstalledPendingValidation {
            pip_output_tail: pip_capture.into_inner().into_string(),
        }
    }
}
