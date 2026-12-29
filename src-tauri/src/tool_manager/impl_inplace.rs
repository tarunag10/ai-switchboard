use super::*;

impl ToolManager {
    /// Recover from a pydantic / pydantic-core version skew by reinstalling
    /// pydantic-core at the version pydantic wants. Triggered when the proxy
    /// log shows the SystemError pydantic raises during import. `--no-deps`
    /// keeps the rest of the venv untouched.
    pub(crate) fn repair_pydantic_core(&self, target_version: &str) -> Result<()> {
        // Reinstall pydantic itself first (no version pin) to rewrite its
        // dist-info. A failed prior upgrade can leave two `pydantic-X.Y.dist-info`
        // dirs in site-packages; `importlib.metadata.metadata('pydantic')` then
        // returns either one non-deterministically, producing flip-flopping
        // "requires N.N.N" errors across attempts. Force-reinstalling pydantic
        // collapses the duplicates so the next pin we apply actually matches
        // what pydantic asks for.
        run_pip_install_with_retries(
            &self.runtime.managed_python(),
            &[
                "-m",
                "pip",
                "install",
                "--timeout",
                "180",
                "--retries",
                "10",
                "--extra-index-url",
                "https://pypi.org/simple",
                "--no-deps",
                "--force-reinstall",
                "pydantic",
            ],
            &self.runtime.root_dir,
        )
        .with_context(|| "reinstalling pydantic to clear duplicate dist-info")?;

        let spec = format!("pydantic-core=={target_version}");
        run_pip_install_with_retries(
            &self.runtime.managed_python(),
            &[
                "-m",
                "pip",
                "install",
                "--timeout",
                "180",
                "--retries",
                "10",
                "--extra-index-url",
                "https://pypi.org/simple",
                "--no-deps",
                "--force-reinstall",
                &spec,
            ],
            &self.runtime.root_dir,
        )
        .with_context(|| format!("reinstalling pydantic-core=={target_version}"))
    }

    /// Restore deps from `previous_lock_backup` via
    /// `pip install --upgrade -r <backup>` — packages already at the old pin
    /// are skipped by pip, only packages that were actually churned by the
    /// failed upgrade get reinstalled.
    pub(crate) fn pip_restore_deps_from_backup(&self, backup_lock: &Path) -> Result<()> {
        run_pip_install_with_retries(
            &self.runtime.managed_python(),
            &[
                "-m",
                "pip",
                "install",
                "--timeout",
                "180",
                "--retries",
                "10",
                "--find-links",
                VENDOR_WHEELS_INDEX_URL,
                "--extra-index-url",
                "https://pypi.org/simple",
                "--upgrade",
                "--requirement",
                backup_lock.to_string_lossy().as_ref(),
            ],
            &self.runtime.root_dir,
        )
        .with_context(|| {
            format!(
                "restoring Headroom dependencies from {}",
                backup_lock.display()
            )
        })
    }

    pub(crate) fn rollback_in_place_upgrade_inner(&self, ctx: &InPlaceUpgradeContext) -> bool {
        // Restore deps first so headroom-ai lands on a consistent dep set.
        let deps_ok = match ctx.previous_lock_backup.as_deref() {
            Some(backup) => {
                let ok = self.pip_restore_deps_from_backup(backup).is_ok();
                let active = self.active_lock_path();
                let _ = std::fs::copy(backup, &active);
                let _ = std::fs::remove_file(backup);
                ok
            }
            None => true,
        };
        let wheel_ok = self
            .pip_force_reinstall_headroom_version(&ctx.previous_version)
            .is_ok();
        let receipt_backup = self.headroom_receipt_backup_path();
        let receipt_path = self.headroom_receipt_path();
        let receipt_ok = if receipt_backup.exists() {
            let copy_ok = std::fs::copy(&receipt_backup, &receipt_path).is_ok();
            let _ = std::fs::remove_file(&receipt_backup);
            copy_ok
        } else {
            true
        };
        self.clear_upgrade_marker();
        deps_ok && wheel_ok && receipt_ok
    }

    pub(crate) fn update_headroom_receipt_after_in_place_upgrade(
        &self,
        release: &HeadroomRelease,
        mcp_install: Value,
    ) -> Result<()> {
        let receipt_path = self.headroom_receipt_path();
        let bytes = std::fs::read(&receipt_path)
            .with_context(|| format!("reading {}", receipt_path.display()))?;
        let mut receipt: Value = serde_json::from_slice(&bytes)
            .with_context(|| format!("parsing {}", receipt_path.display()))?;
        receipt["version"] = json!(release.version);
        if let Some(artifact) = receipt.get_mut("artifact").and_then(|a| a.as_object_mut()) {
            artifact.insert("url".into(), json!(release.wheel_url));
            artifact.insert("sha256".into(), json!(release.sha256));
            artifact.insert(
                "requirementsLockSha256".into(),
                json!(requirements_lock_sha(bootstrap_requirements_lock())),
            );
        }
        receipt["mcp"] = mcp_install;
        std::fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt)?)
            .with_context(|| format!("writing {}", receipt_path.display()))?;
        Ok(())
    }

    /// Finalize a successful atomic upgrade. Deletes the backup venv and
    /// receipt snapshot. Non-fatal if cleanup fails — a future upgrade's
    /// "purge stale backup" step will clean up whatever we left behind.
    pub fn commit_headroom_upgrade(&self) -> Result<()> {
        let backup_dir = self.venv_backup_dir();
        if backup_dir.exists() {
            if let Err(err) = std::fs::remove_dir_all(&backup_dir) {
                log::warn!(
                    "commit_headroom_upgrade: non-fatal: failed to remove {}: {err}",
                    backup_dir.display()
                );
            }
        }
        let _ = std::fs::remove_file(self.headroom_receipt_backup_path());
        let _ = std::fs::remove_file(self.lock_backup_path());
        // Clear the in-progress marker last, so a mid-commit crash (e.g.,
        // between the remove_dir_all of the backup and the marker cleanup)
        // still looks like an interrupted upgrade on the next launch and
        // triggers recovery rather than a potentially-unsafe purge.
        self.clear_upgrade_marker();
        Ok(())
    }

    /// Restore both venv + receipt from their backups. Used from the atomic
    /// upgrade failure path and from the post-boot-validation rollback path.
    /// Returns true if the restore succeeded.
    pub(crate) fn rollback_partial_upgrade(&self, had_live_venv: bool, had_receipt: bool) -> bool {
        // Remove any partial new venv.
        if self.runtime.venv_dir.exists() {
            if let Err(err) = std::fs::remove_dir_all(&self.runtime.venv_dir) {
                log::error!(
                    "rollback: failed to remove partial venv at {}: {err}",
                    self.runtime.venv_dir.display()
                );
                return false;
            }
        }
        let venv_restored = self.restore_venv_from_backup(had_live_venv);
        if !venv_restored {
            return false;
        }
        if had_receipt {
            let receipt_path = self.headroom_receipt_path();
            let receipt_backup = self.headroom_receipt_backup_path();
            if let Err(err) = std::fs::copy(&receipt_backup, &receipt_path) {
                log::error!(
                    "rollback: failed to restore {}: {err}",
                    receipt_path.display()
                );
                return false;
            }
            let _ = std::fs::remove_file(&receipt_backup);
        }
        // Rollback complete — clear the marker so we don't trigger recovery
        // on the next launch.
        self.clear_upgrade_marker();
        true
    }

    pub(crate) fn restore_venv_from_backup(&self, had_live_venv: bool) -> bool {
        if !had_live_venv {
            return true;
        }
        let backup_dir = self.venv_backup_dir();
        if !backup_dir.exists() {
            return true;
        }
        match std::fs::rename(&backup_dir, &self.runtime.venv_dir) {
            Ok(()) => true,
            Err(err) => {
                log::error!(
                    "rollback: failed to restore venv from {}: {err}",
                    backup_dir.display()
                );
                false
            }
        }
    }

    /// Runs MCP install if the receipt shows it is not configured, or was
    /// configured via the legacy `~/.claude/mcp.json` fallback (which Claude
    /// Code ≥2.x ignores). Safe to call at every launch — no-ops when the
    /// server is already registered via `claude mcp add` or direct json write.
    ///
    /// If the install fails with a Python `ModuleNotFoundError`/`ImportError`
    /// in stderr, the venv is missing one or more pinned dependencies despite
    /// the receipt's `requirementsLockSha256` saying otherwise (seen on
    /// upgrades from very-old desktop versions where a partial install left
    /// the receipt stamped but the venv incomplete). Self-heal by running the
    /// requirements repair, which re-installs the full lock file and retries
    /// MCP install internally.
    pub fn ensure_mcp_configured(&self) -> Result<()> {
        if self.headroom_mcp_configured() == Some(true)
            && matches!(
                self.headroom_mcp_install_method().as_deref(),
                Some(MCP_METHOD_CLAUDE_CLI) | Some(MCP_METHOD_DIRECT_CLAUDE_JSON)
            )
        {
            return Ok(());
        }
        let method = match self.install_headroom_mcp() {
            Ok(method) => method,
            Err(err) if looks_like_corrupt_venv_error(&err) => {
                log::warn!(
                    "MCP install hit a Python import error; running requirements repair: {err:#}"
                );
                sentry::capture_message(
                    "MCP install hit corrupt-venv signal; auto-running requirements repair",
                    sentry::Level::Info,
                );
                self.repair_stale_requirements_with_progress(|_| {})
                    .context("auto-repairing venv after MCP install import error")?;
                // repair_stale_requirements_with_progress runs install_headroom_mcp
                // and writes the mcp section of the receipt itself, so we're done.
                return Ok(());
            }
            Err(err) => return Err(err),
        };
        let receipt_path = self.runtime.tools_dir.join("headroom.json");
        if let Ok(bytes) = std::fs::read(&receipt_path) {
            if let Ok(mut receipt) = serde_json::from_slice::<Value>(&bytes) {
                receipt["mcp"] = json!({
                    "configured": true,
                    "proxyUrl": HEADROOM_PROXY_URL,
                    "installMethod": method.as_str(),
                });
                let _ = std::fs::write(&receipt_path, serde_json::to_vec(&receipt)?);
            }
        }
        Ok(())
    }

    pub(crate) fn install_headroom_mcp(&self) -> Result<McpInstallMethod> {
        let entrypoint = self.headroom_entrypoint();
        let detected_claude = crate::claude_cli::detect_claude_cli();

        // GUI apps launched from Finder/Dock inherit a minimal PATH that
        // excludes /opt/homebrew/bin, /usr/local/bin, ~/.claude/local/bin,
        // etc. Without augmentation, `shutil.which("claude")` inside the
        // Python CLI returns None and it falls back to writing
        // ~/.claude/mcp.json — a legacy path Claude Code ≥2.x does not read.
        let run_install = |force: bool| -> Result<(std::process::Output, Vec<&'static str>)> {
            let mut args: Vec<&'static str> =
                vec!["mcp", "install", "--proxy-url", HEADROOM_PROXY_URL];
            if force {
                args.push("--force");
            }
            let mut cmd = build_command(&entrypoint, &args[..], &self.runtime.root_dir)?;
            if let Some(claude_path) = detected_claude.as_ref() {
                if let Some(dir) = claude_path.parent() {
                    let existing = std::env::var("PATH").unwrap_or_default();
                    let augmented = if existing.is_empty() {
                        dir.display().to_string()
                    } else {
                        format!("{}:{}", dir.display(), existing)
                    };
                    cmd.env("PATH", augmented);
                }
            }
            let output = cmd
                .output()
                .with_context(|| format!("starting {} {}", entrypoint.display(), args.join(" ")))
                .context("configuring Headroom MCP integration")?;
            Ok((output, args))
        };

        // Always pass --force so that stale entrypoints left over from a
        // previous Headroom version (e.g. venv python3 path → headroom CLI)
        // are overwritten without a separate retry. --force is a no-op when
        // the config is already correct or absent. Desktop owns this config.
        let (output, args) = run_install(true)?;

        if !output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            let exit_code = output.status.code();
            let signal = exit_status_signal(&output.status);

            // If the Python CLI exited non-zero only because no supported tool
            // (claude, codex, etc.) was detected on PATH, it wrote nothing --
            // but the direct JSON write path below can still configure the
            // integration. Fall through instead of surfacing a Sentry warning.
            if !stdout.contains("not detected on this system") {
                let detected = detected_claude
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "<not detected>".into());
                sentry::with_scope(
                    |scope| {
                        scope.set_extra("claude_cli_detected", detected.clone().into());
                        scope.set_extra(
                            "exit_code",
                            exit_code
                                .map(|c| c.into())
                                .unwrap_or(serde_json::Value::Null),
                        );
                        scope.set_extra(
                            "signal",
                            signal.map(|s| s.into()).unwrap_or(serde_json::Value::Null),
                        );
                        scope.set_extra(
                            "stdout_tail",
                            stdout[stdout.char_indices().rev().nth(2047).map_or(0, |(i, _)| i)..]
                                .into(),
                        );
                        scope.set_extra(
                            "stderr_tail",
                            stderr[stderr.char_indices().rev().nth(2047).map_or(0, |(i, _)| i)..]
                                .into(),
                        );
                    },
                    || {
                        sentry::capture_message(
                            "Headroom MCP install exited non-zero",
                            sentry::Level::Warning,
                        );
                    },
                );
                return Err(anyhow::Error::new(CommandFailure {
                    program: entrypoint.display().to_string(),
                    args: args.iter().map(|s| s.to_string()).collect(),
                    stdout,
                    stderr,
                    exit_code,
                    signal,
                }))
                .context("configuring Headroom MCP integration");
            }
        }

        // Ground truth: did Claude Code actually see the server? The Python
        // CLI's fallback branch writes ~/.claude/mcp.json (legacy, ignored by
        // Claude Code ≥2.x) and exits 0, so the subprocess succeeding is not
        // a reliable proxy for "integration works". Read the file Claude Code
        // actually reads and confirm the registration landed there.
        if claude_code_has_headroom_mcp_server() {
            return Ok(McpInstallMethod::ClaudeCli);
        }

        // The Python CLI couldn't find `claude` (e.g. GUI launch with bare
        // PATH) and wrote ~/.claude/mcp.json instead. Write the entry
        // directly to ~/.claude.json, which is what Claude Code ≥2.x reads.
        if let Ok(()) = write_headroom_to_claude_json(&entrypoint, HEADROOM_PROXY_URL) {
            if claude_code_has_headroom_mcp_server() {
                return Ok(McpInstallMethod::DirectClaudeJson);
            }
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detected = detected_claude
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<not detected>".into());
        sentry::with_scope(
            |scope| {
                scope.set_extra("claude_cli_detected", detected.clone().into());
                scope.set_extra(
                    "stdout_tail",
                    stdout[stdout.char_indices().rev().nth(511).map_or(0, |(i, _)| i)..].into(),
                );
                scope.set_extra(
                    "stderr_tail",
                    stderr[stderr.char_indices().rev().nth(511).map_or(0, |(i, _)| i)..].into(),
                );
            },
            || {
                sentry::capture_message(
                    "Headroom MCP install exited 0 but Claude Code does not see the server \
                     (fell back to ~/.claude/mcp.json which Claude Code ≥2.x ignores).",
                    sentry::Level::Warning,
                );
            },
        );
        Ok(McpInstallMethod::FallbackJson)
    }

    pub(crate) fn write_headroom_requirements_lock(&self, contents: &str) -> Result<PathBuf> {
        let lock_path = self
            .runtime
            .downloads_dir
            .join("headroom-requirements.lock");
        std::fs::write(&lock_path, contents)
            .with_context(|| format!("writing {}", lock_path.display()))?;
        Ok(lock_path)
    }
}
