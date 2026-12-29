use super::*;

impl AppState {
    /// Run a full atomic runtime upgrade with UI progress + boot validation.
    ///
    /// Acquires `upgrade_lock` to guard against concurrent launches. Stops
    /// the proxy, runs `atomic_upgrade_headroom`, then validates the new
    /// runtime by waiting for proxy reachability. On boot-validation failure,
    /// rolls back to the previous venv and records a failure so the UI can
    /// render a retry banner.
    ///
    /// `force_rebuild` skips the in-place upgrade attempt and goes straight
    /// to atomic rebuild. Set by the user-facing "Retry with full rebuild"
    /// flow when an in-place upgrade installed cleanly but the proxy
    /// failed to boot — typically an ABI mismatch in native deps that pip
    /// can't detect.
    pub fn run_upgrade_with_ui(&self, app: &tauri::AppHandle, force_rebuild: bool) {
        let _guard = match self.upgrade_lock.try_lock() {
            Some(g) => g,
            None => {
                log::debug!("run_upgrade_with_ui: upgrade already running; skipping");
                return;
            }
        };

        let current_app_version = app.package_info().version.to_string();
        let maintenance_plan =
            match self.runtime_maintenance_plan_for_app_version(&current_app_version) {
                Some(plan) => plan,
                None => {
                    // App version changed but no runtime maintenance is actually
                    // needed — just stamp the version.
                    self.stamp_app_version(&current_app_version);
                    return;
                }
            };
        let maintenance_kind = match &maintenance_plan {
            RuntimeMaintenancePlan::Upgrade(_) => RuntimeMaintenanceKind::Upgrade,
            RuntimeMaintenancePlan::RequirementsRepair => {
                RuntimeMaintenanceKind::RequirementsRepair
            }
        };
        let target_version = match &maintenance_plan {
            RuntimeMaintenancePlan::Upgrade(release) => release.version().to_string(),
            RuntimeMaintenancePlan::RequirementsRepair => self
                .tool_manager
                .installed_headroom_version()
                .unwrap_or_else(|| "unknown".into()),
        };
        let installed_version = self.tool_manager.installed_headroom_version();

        // User-facing from/to are the app versions — headroom-ai versions are
        // an implementation detail tracked in the failure record only.
        let previous_app_version = self.launch_profile.lock().last_launched_app_version.clone();

        // Snapshot the newest proxy log mtime BEFORE we stop the old proxy and
        // install the new one. At failure time we compare against this to tell
        // "the new proxy wrote some logs (so it at least started python)" from
        // "the new proxy never produced any log activity (likely failed to
        // spawn or crashed pre-import)".
        let pre_upgrade_log_mtime = newest_proxy_log_mtime(&self.tool_manager.logs_dir());

        *self.runtime_upgrade_in_progress.lock() = true;
        self.invalidate_runtime_status_cache();

        // Set up progress state + emit initial event.
        self.set_upgrade_progress(|p| {
            p.running = true;
            p.complete = false;
            p.failed = false;
            p.current_step = "Preparing update".into();
            p.message = "Wrapping up the Headroom engine update.".into();
            p.overall_percent = 0;
            p.from_version = previous_app_version.clone();
            p.to_version = Some(current_app_version.clone());
        });
        emit_runtime_upgrade_progress(app, self);

        self.stop_headroom();

        analytics::track_event(
            app,
            "runtime_upgrade_started",
            Some(serde_json::json!({
                "maintenance_kind": match maintenance_kind {
                    RuntimeMaintenanceKind::Upgrade => "upgrade",
                    RuntimeMaintenanceKind::RequirementsRepair => "requirements_repair",
                },
                "from_version": installed_version,
                "to_version": target_version,
                "app_version": current_app_version,
            })),
        );

        let start = std::time::Instant::now();
        let app_for_progress = app.clone();
        // SAFETY: self has a stable address for the duration of this call; the
        // closure runs inline and does not outlive this scope.
        let self_ptr: *const AppState = self as *const AppState;
        let progress = move |step: BootstrapStepUpdate| {
            let state_ref = unsafe { &*self_ptr };
            state_ref.set_upgrade_progress(|p| {
                p.current_step = step.step.to_string();
                p.message = step.message.clone();
                p.overall_percent = step.percent;
            });
            emit_runtime_upgrade_progress(&app_for_progress, state_ref);
        };

        use crate::tool_manager::UpgradeOutcome;
        let needs_commit_or_rollback = matches!(maintenance_kind, RuntimeMaintenanceKind::Upgrade);
        // Ok carries the pip-output tail captured during install — empty
        // string for RequirementsRepair (no pip ran in our wrapper) and for
        // any path that didn't request a capture. Held across the
        // install→boot-validation boundary so a later boot-validation
        // failure can attach it to the Sentry event.
        let install_result: Result<String, (bool, anyhow::Error)> = match maintenance_plan {
            RuntimeMaintenancePlan::Upgrade(release) => {
                match self
                    .tool_manager
                    .atomic_upgrade_headroom(&release, progress, force_rebuild)
                {
                    UpgradeOutcome::InstalledPendingValidation { pip_output_tail } => {
                        Ok(pip_output_tail)
                    }
                    UpgradeOutcome::InstallFailed { restored, error } => Err((restored, error)),
                }
            }
            RuntimeMaintenancePlan::RequirementsRepair => self
                .tool_manager
                .repair_stale_requirements_with_progress(progress)
                .map(|()| String::new())
                .map_err(|error| (false, error)),
        };
        let install_pip_output_tail: String = match install_result {
            Err((restored, error)) => {
                let duration_ms = start.elapsed().as_millis() as u64;
                log::warn!(
                    "run_upgrade_with_ui: install failed after {duration_ms}ms (restored={restored}): {error:#}"
                );
                let restarted = self.ensure_headroom_running().is_ok();
                let hint = crate::classify_upgrade_error(&error);
                let fallback_hint = match maintenance_kind {
                    RuntimeMaintenanceKind::Upgrade if restored && restarted => {
                        Some("Restarted the Headroom engine with the previous runtime.".into())
                    }
                    RuntimeMaintenanceKind::Upgrade if restored => {
                        Some("Restored the previous runtime, but the Headroom engine still needs a manual restart.".into())
                    }
                    RuntimeMaintenanceKind::Upgrade => {
                        Some("Headroom engine update failed and the previous runtime could not be restored automatically.".into())
                    }
                    RuntimeMaintenanceKind::RequirementsRepair if restarted => {
                        Some("Restarted the Headroom engine with the existing runtime.".into())
                    }
                    RuntimeMaintenanceKind::RequirementsRepair => {
                        Some("Dependency repair failed and Headroom could not be restarted automatically.".into())
                    }
                };
                self.record_upgrade_failure(RuntimeUpgradeFailure {
                    app_version: current_app_version.clone(),
                    target_headroom_version: target_version.clone(),
                    fallback_headroom_version: installed_version.clone(),
                    failure_phase: UpgradeFailurePhase::Install,
                    attempts: 0, // filled in by record_upgrade_failure
                    first_attempt_at: Utc::now(),
                    last_attempt_at: Utc::now(),
                    error_message: format!("{error:#}"),
                    error_hint: hint.or(fallback_hint),
                    rollback_restored: restored || restarted,
                });
                crate::capture_upgrade_failure(
                    &error,
                    restored,
                    "install",
                    None,
                    Some(duration_ms),
                    Some(target_version.as_str()),
                    installed_version.as_deref(),
                    None,
                    None,
                );
                analytics::track_event(
                    app,
                    "runtime_upgrade_failed",
                    Some(serde_json::json!({
                        "phase": "install",
                        "maintenance_kind": match maintenance_kind {
                            RuntimeMaintenanceKind::Upgrade => "upgrade",
                            RuntimeMaintenanceKind::RequirementsRepair => "requirements_repair",
                        },
                        "attempt": self.upgrade_failure_attempts(&current_app_version),
                        "app_version": current_app_version,
                        "restored": restored,
                        "restarted": restarted,
                        "duration_ms": duration_ms,
                    })),
                );
                self.set_upgrade_progress(|p| {
                    p.running = false;
                    p.complete = false;
                    p.failed = true;
                    p.current_step = "Install failed".into();
                    p.message = match maintenance_kind {
                        RuntimeMaintenanceKind::Upgrade if restored && restarted => {
                            "Headroom engine update couldn't install. The previous runtime was restored and restarted.".into()
                        }
                        RuntimeMaintenanceKind::Upgrade if restored => {
                            "Headroom engine update couldn't install. The previous runtime was restored, but it still needs a restart.".into()
                        }
                        RuntimeMaintenanceKind::Upgrade => {
                            "Headroom engine update couldn't install, and the previous runtime could not be restored automatically.".into()
                        }
                        RuntimeMaintenanceKind::RequirementsRepair if restarted => {
                            "Headroom engine dependency repair failed. Restarted the engine with the existing runtime.".into()
                        }
                        RuntimeMaintenanceKind::RequirementsRepair => {
                            "Headroom engine dependency repair failed, and the engine could not be restarted automatically.".into()
                        }
                    };
                    p.overall_percent = 100;
                });
                emit_runtime_upgrade_progress(app, self);
                *self.runtime_upgrade_in_progress.lock() = false;
                self.invalidate_runtime_status_cache();
                return;
            }
            Ok(tail) => tail,
        };

        // Boot validation: start the proxy and wait for reachability.
        self.set_upgrade_progress(|p| {
            p.current_step = "Verifying update".into();
            p.message =
                "Launching updated Headroom. This can take a minute — Headroom may need to download new ML models.".into();
            p.overall_percent = 97;
        });
        emit_runtime_upgrade_progress(app, self);

        let ensure_err = self
            .ensure_headroom_running()
            .err()
            .map(|err| format!("{err:#}"));
        if let Some(err) = ensure_err.as_deref() {
            log::warn!("run_upgrade_with_ui: new proxy failed to spawn: {err}");
        }
        // Snapshot the conditions that gate ensure_headroom_running so a
        // silent short-circuit ("we returned Ok(()) but never spawned") is
        // attributable in Sentry instead of surfacing as a blank "Stalled".
        let post_spawn = PostSpawnSnapshot {
            tracked_child: self.headroom_process.lock().is_some(),
            python_installed: self.tool_manager.python_runtime_installed(),
            proxy_bypass: self.proxy_bypass.load(std::sync::atomic::Ordering::Acquire),
            pricing_allows_optimization: self.pricing_allows_optimization(),
            runtime_paused: self.runtime_is_paused(),
            proxy_reachable: is_headroom_proxy_reachable(),
            ensure_error: ensure_err,
        };
        log::info!(
            "run_upgrade_with_ui: post-spawn tracked_child={} python_installed={} \
             proxy_bypass={} pricing_allows_optimization={} runtime_paused={} \
             proxy_reachable={} ensure_error={:?}",
            post_spawn.tracked_child,
            post_spawn.python_installed,
            post_spawn.proxy_bypass,
            post_spawn.pricing_allows_optimization,
            post_spawn.runtime_paused,
            post_spawn.proxy_reachable,
            post_spawn.ensure_error,
        );

        let outcome = if !post_spawn.tracked_child && !post_spawn.proxy_reachable {
            // No child to wait on AND nothing already listening on :6768.
            // wait_for_boot_validation would burn ~120s of grace+silence
            // here for nothing — bail with a distinct outcome so the
            // failure path knows it's a non-start, not a hang.
            log::warn!(
                "run_upgrade_with_ui: skipping boot validation — no tracked child and no reachable proxy"
            );
            BootValidationOutcome::NotStarted
        } else {
            let app_for_progress = app.clone();
            let self_ptr_progress: *const AppState = self as *const AppState;
            self.wait_for_boot_validation(move |elapsed, active| {
                let state_ref = unsafe { &*self_ptr_progress };
                let elapsed_secs = elapsed.as_secs();
                let message = boot_validation_message(elapsed_secs, active);
                // Gently creep 97 → 99.5 over the max budget so the bar keeps
                // moving — the user sees *something* happen during long waits.
                let percent = 97
                    + ((elapsed_secs as u128 * 250 / RUNTIME_UPGRADE_BOOT_MAX_SECS as u128).min(250)
                        as u8)
                        / 100;
                state_ref.set_upgrade_progress(|p| {
                    p.message = message;
                    p.overall_percent = percent.min(99);
                });
                emit_runtime_upgrade_progress(&app_for_progress, state_ref);
            })
        };
        let boot_ok = outcome.is_ok();
        let outcome_label = outcome.label();
        let duration_ms = start.elapsed().as_millis() as u64;
        log::debug!(
            "run_upgrade_with_ui: boot validation {outcome_label} after {}s",
            duration_ms / 1000
        );

        if boot_ok {
            if needs_commit_or_rollback {
                if let Err(err) = self.tool_manager.commit_headroom_upgrade() {
                    log::warn!("commit_headroom_upgrade: non-fatal: {err:#}");
                }
            }
            self.stamp_app_version(&current_app_version);
            self.clear_upgrade_failure();
            self.set_upgrade_progress(|p| {
                p.running = false;
                p.complete = true;
                p.failed = false;
                p.current_step = "Done".into();
                p.message = match maintenance_kind {
                    RuntimeMaintenanceKind::Upgrade => {
                        format!("Headroom engine updated for AI Switchboard {current_app_version}.")
                    }
                    RuntimeMaintenanceKind::RequirementsRepair => {
                        "Headroom engine repair completed.".into()
                    }
                };
                p.overall_percent = 100;
            });
            emit_runtime_upgrade_progress(app, self);
            analytics::track_event(
                app,
                "runtime_upgrade_completed",
                Some(serde_json::json!({
                    "maintenance_kind": match maintenance_kind {
                        RuntimeMaintenanceKind::Upgrade => "upgrade",
                        RuntimeMaintenanceKind::RequirementsRepair => "requirements_repair",
                    },
                    "from_version": installed_version,
                    "to_version": target_version,
                    "duration_ms": duration_ms,
                })),
            );
            analytics::set_headroom_ai_version(app, self.tool_manager.installed_headroom_version());
            // ensure_headroom_running's gate guards were suppressed during
            // validation so a gated user's brand-new venv could actually be
            // validated (otherwise we'd commit untested or roll back a
            // perfectly good install). Now that the upgrade has committed,
            // restore the gate state by stopping the validation Python if any
            // gate is asserting Python should be down. Client-side routing is
            // already pointed direct-to-Anthropic by whoever asserted the
            // gate, so the validation Python wasn't receiving traffic anyway.
            let gate_wants_python_down =
                self.proxy_bypass.load(std::sync::atomic::Ordering::Acquire)
                    || !self.pricing_allows_optimization()
                    || self.runtime_is_paused();
            if gate_wants_python_down {
                log::info!(
                    "run_upgrade_with_ui: validation succeeded; stopping validation Python because a gate is active"
                );
                self.stop_headroom();
            }
            *self.runtime_upgrade_in_progress.lock() = false;
            self.invalidate_runtime_status_cache();
            return;
        }

        // Boot validation failed — roll back to the previous venv when we have
        // one, otherwise leave the repaired runtime in place and surface the
        // failure so the next launch can retry.
        log::warn!(
            "run_upgrade_with_ui: boot validation failed ({}); rolling back to {:?}",
            outcome_label,
            installed_version
        );
        // Diagnostics for Sentry — capture before stop_headroom() tears down
        // the tracked child and the proxy port. These three booleans
        // distinguish the failure modes that all surface as "Stalled":
        //   tracked_child=false → ensure_headroom_running silently no-op'd
        //   new_proxy_log_written=false → spawn happened but python never
        //                                 reached the logging setup
        //   proxy_port_bound=false → uvicorn never reached its bind() call
        let new_proxy_log_written = log_mtime_advanced(
            pre_upgrade_log_mtime,
            newest_proxy_log_mtime(&self.tool_manager.logs_dir()),
        );
        let boot_diagnostics = crate::UpgradeBootDiagnostics {
            tracked_child: self.headroom_process.lock().is_some(),
            new_proxy_log_written,
            proxy_port_bound: proxy_port_accepts_connection(),
            python_installed: post_spawn.python_installed,
            proxy_bypass: post_spawn.proxy_bypass,
            pricing_allows_optimization: post_spawn.pricing_allows_optimization,
            runtime_paused: post_spawn.runtime_paused,
            ensure_error: post_spawn.ensure_error.clone(),
            pip_output_tail: install_pip_output_tail.clone(),
        };

        // Capture the tail of the proxy log BEFORE stop_headroom runs — for
        // a process that crashed on its own, we want what was written right
        // before the exit. Skip when no fresh writes happened during this
        // validation window: the on-disk log is from a previous run and is
        // actively misleading (the May 2026 incident showed 30 lines from a
        // healthy proxy 16h before the failure).
        let log_tail = if new_proxy_log_written {
            crate::tool_manager::newest_proxy_log_path(&self.tool_manager.logs_dir())
                .map(|path| crate::tool_manager::tail_log_file(&path, 30))
                .filter(|s| !s.is_empty())
        } else {
            None
        };

        self.stop_headroom();
        let rollback_result = if needs_commit_or_rollback {
            self.tool_manager.rollback_headroom_upgrade()
        } else {
            Ok(())
        };
        let rollback_restored = needs_commit_or_rollback && rollback_result.is_ok();
        if let Err(err) = rollback_result {
            log::error!("run_upgrade_with_ui: rollback failed: {err:#}");
        }
        analytics::set_headroom_ai_version(app, self.tool_manager.installed_headroom_version());
        let restarted = self.ensure_headroom_running().is_ok();

        let err_msg = match log_tail.as_deref() {
            Some(tail) => format!(
                "Headroom maintenance for app {} failed boot validation ({}, ran {}ms; internal headroom-ai target: {}, fallback: {:?}).\n\n--- last proxy log lines ---\n{}",
                current_app_version,
                outcome_label,
                duration_ms,
                target_version,
                installed_version,
                tail
            ),
            None => format!(
                "Headroom maintenance for app {} failed boot validation ({}, ran {}ms; internal headroom-ai target: {}, fallback: {:?}).\n\n(no new proxy log lines written during validation window)",
                current_app_version,
                outcome_label,
                duration_ms,
                target_version,
                installed_version
            ),
        };
        // Info-level: capture_upgrade_failure below fires a fully-tagged
        // Level::Error Sentry event with target/fallback versions, log tail,
        // boot diagnostics, and pip output. A warn! here would just produce
        // a duplicate, less informative event.
        log::info!("run_upgrade_with_ui: {err_msg}");
        let err = anyhow::anyhow!("{}", err_msg);
        // The rollback restores the bundled headroom-ai Python package, not the
        // desktop app itself — so user-facing rollback strings reference the
        // Python target/fallback versions (e.g. 0.20.15 → 0.19.0) rather than
        // the desktop app version (which never reverts).
        let fallback_pkg_label = installed_version
            .clone()
            .unwrap_or_else(|| "the previous version".into());
        let error_hint = match maintenance_kind {
            RuntimeMaintenanceKind::Upgrade if rollback_restored && restarted => Some(format!(
                "Reverted to headroom-ai {} and restarted it.",
                fallback_pkg_label
            )),
            RuntimeMaintenanceKind::Upgrade if rollback_restored => {
                Some(format!("Reverted to headroom-ai {}.", fallback_pkg_label))
            }
            RuntimeMaintenanceKind::RequirementsRepair if restarted => Some(
                "Headroom restarted with the repaired runtime, but validation still failed.".into(),
            ),
            RuntimeMaintenanceKind::RequirementsRepair => None,
            _ => None,
        };
        self.record_upgrade_failure(RuntimeUpgradeFailure {
            app_version: current_app_version.clone(),
            target_headroom_version: target_version.clone(),
            fallback_headroom_version: installed_version.clone(),
            failure_phase: if maintenance_kind == RuntimeMaintenanceKind::Upgrade {
                UpgradeFailurePhase::BootValidation
            } else {
                UpgradeFailurePhase::Install
            },
            attempts: 0,
            first_attempt_at: Utc::now(),
            last_attempt_at: Utc::now(),
            error_message: err_msg.clone(),
            error_hint,
            rollback_restored: rollback_restored || restarted,
        });
        crate::capture_upgrade_failure(
            &err,
            rollback_restored || restarted,
            if maintenance_kind == RuntimeMaintenanceKind::Upgrade {
                "boot_validation"
            } else {
                "requirements_repair_boot_validation"
            },
            Some(outcome_label),
            Some(duration_ms),
            Some(target_version.as_str()),
            installed_version.as_deref(),
            log_tail.as_deref(),
            Some(boot_diagnostics),
        );
        analytics::track_event(
            app,
            "runtime_upgrade_failed",
            Some(serde_json::json!({
                "phase": "boot_validation",
                "maintenance_kind": match maintenance_kind {
                    RuntimeMaintenanceKind::Upgrade => "upgrade",
                    RuntimeMaintenanceKind::RequirementsRepair => "requirements_repair",
                },
                "attempt": self.upgrade_failure_attempts(&current_app_version),
                "app_version": current_app_version,
                "restored": rollback_restored,
                "restarted": restarted,
                "duration_ms": duration_ms,
            })),
        );
        // Reuse the headroom-ai labels constructed above for the error_hint —
        // same rationale: rollback is about the Python package, not the app.
        let target_pkg_label = target_version.clone();
        self.set_upgrade_progress(|p| {
            p.running = false;
            p.complete = false;
            p.failed = true;
            p.current_step = "Update didn't start".into();
            p.message = match maintenance_kind {
                RuntimeMaintenanceKind::Upgrade if rollback_restored && restarted => {
                    format!(
                        "headroom-ai {} installed but didn't start. Reverted to headroom-ai {} and restarted it.",
                        target_pkg_label, fallback_pkg_label
                    )
                }
                RuntimeMaintenanceKind::Upgrade if rollback_restored => {
                    format!(
                        "headroom-ai {} installed but didn't start. Reverted to headroom-ai {}.",
                        target_pkg_label, fallback_pkg_label
                    )
                }
                RuntimeMaintenanceKind::Upgrade => format!(
                    "headroom-ai {} installed but didn't start, and rollback failed. Reinstall from the Dashboard.",
                    target_pkg_label
                ),
                RuntimeMaintenanceKind::RequirementsRepair if restarted => {
                    "Headroom runtime repair finished, but startup validation still failed after restart.".into()
                }
                RuntimeMaintenanceKind::RequirementsRepair => {
                    "Headroom runtime repair finished, but startup validation failed. Reinstall from the Dashboard.".into()
                }
            };
            p.overall_percent = 100;
        });
        emit_runtime_upgrade_progress(app, self);
        *self.runtime_upgrade_in_progress.lock() = false;
        self.invalidate_runtime_status_cache();
    }
}
