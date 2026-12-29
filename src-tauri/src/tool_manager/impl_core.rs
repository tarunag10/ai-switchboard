use super::*;

impl ToolManager {
    pub fn runtime_root_dir(&self) -> PathBuf {
        self.runtime.root_dir.clone()
    }
    pub fn new(runtime: ManagedRuntime) -> Self {
        let rtk_checksum = rtk_distribution_artifact()
            .ok()
            .and_then(|artifact| artifact.sha256.map(str::to_owned));
        let manifests = vec![
            ManagedToolManifest {
                id: "headroom".into(),
                name: "Headroom".into(),
                description: "Default optimizer stage for every supported client.".into(),
                runtime: "python".into(),
                source_url: "https://pypi.org/project/headroom-ai/".into(),
                version: HEADROOM_PINNED_VERSION.into(),
                checksum: None,
                required: true,
            },
            ManagedToolManifest {
                id: "rtk".into(),
                name: "RTK".into(),
                description:
                    "Token-optimized shell command proxy for your coding agent and your terminal.".into(),
                runtime: "binary".into(),
                source_url: "https://github.com/rtk-ai/rtk".into(),
                version: RTK_VERSION.into(),
                checksum: rtk_checksum,
                required: false,
            },
            ManagedToolManifest {
                id: "markitdown".into(),
                name: "MarkItDown".into(),
                description:
                    "Converts PDF and Office documents to Markdown so they cost far fewer tokens when your agent reads them."
                        .into(),
                runtime: "python".into(),
                source_url: "https://github.com/microsoft/markitdown".into(),
                version: markitdown::MARKITDOWN_PINNED_VERSION.into(),
                checksum: None,
                required: false,
            },
            ManagedToolManifest {
                id: "ponytail".into(),
                name: "Ponytail".into(),
                description:
                    "App-bundled MIT guidance that nudges configured Claude Code and Codex clients to build the least code that safely works. No marketplace install, Node.js hook, runtime download, or auto-update."
                        .into(),
                runtime: "bundled-guidance".into(),
                source_url: "https://github.com/DietrichGebert/ponytail".into(),
                version: ponytail::PONYTAIL_DISPLAY_VERSION.into(),
                checksum: Some(
                    "sha256:1316a2f3f95741d2300b116fe0c2d81ce4a9568656ed0a62643f54aaf09957f2"
                        .into(),
                ),
                required: false,
            },
            ManagedToolManifest {
                id: "caveman".into(),
                name: "Caveman".into(),
                description:
                    "Managed guidance block that nudges the agent toward terse output. Writes a Switchboard-owned block into Claude Code and Codex instruction files."
                        .into(),
                runtime: "plugin".into(),
                source_url: "https://github.com/mac-ai-switchboard/caveman".into(),
                version: caveman::CAVEMAN_DISPLAY_VERSION.into(),
                checksum: None,
                required: false,
            },
        ];

        Self {
            runtime,
            manifests,
            log_marker_cache: Arc::new(Mutex::new(None)),
            leanctx_process: Arc::new(Mutex::new(None)),
        }
    }

    pub fn list_tools(&self) -> Vec<ManagedTool> {
        self.manifests
            .iter()
            .map(|manifest| ManagedTool {
                id: manifest.id.clone(),
                name: manifest.name.clone(),
                description: manifest.description.clone(),
                runtime: manifest.runtime.clone(),
                required: manifest.required,
                enabled: self.tool_enabled(&manifest.id),
                status: self.detect_status(&manifest.id),
                source_url: manifest.source_url.clone(),
                version: if manifest.id == "headroom" {
                    self.installed_headroom_version()
                        .unwrap_or_else(|| manifest.version.clone())
                } else if manifest.id == "ponytail" {
                    self.installed_ponytail_version()
                        .unwrap_or_else(|| manifest.version.clone())
                } else {
                    manifest.version.clone()
                },
                checksum: manifest.checksum.clone(),
                metadata: if manifest.id == "caveman" {
                    Some(json!({ "level": self.caveman_level() }))
                } else if manifest.id == "ponytail" {
                    Some(json!({
                        "delivery": "bundled_guidance",
                        "sourceCommit": crate::ponytail_bundled::PONYTAIL_SOURCE_COMMIT,
                        "bundledResources": crate::ponytail_bundled::skill_ids(),
                        "activeProfile": "ponytail",
                        "commandsExposed": false,
                    }))
                } else {
                    None
                },
            })
            .collect()
    }

    pub fn python_runtime_installed(&self) -> bool {
        self.runtime.ready_flag().exists() && self.runtime.managed_python().exists()
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.runtime.logs_dir()
    }

    pub fn tools_dir(&self) -> PathBuf {
        self.runtime.tools_dir.clone()
    }

    pub fn headroom_entrypoint(&self) -> PathBuf {
        self.runtime.venv_dir.join("bin").join("headroom")
    }

    pub fn managed_python(&self) -> PathBuf {
        self.runtime.managed_python()
    }

    /// Seed the output-shaper savings baseline by mining the user's Claude Code
    /// transcripts once. The proxy's `/stats` `output_shaping` estimate stays
    /// `available: false` until this baseline exists, so without it the
    /// dashboard would never show an output-reduction number. Heuristic-only
    /// (no `--llm-judge`), so it needs no API key or network, and writes the
    /// baseline into `~/.headroom/output_savings.json` (the same `workspace_dir`
    /// the proxy's recorder reads).
    ///
    /// Targets a single transcript-rich project rather than `--all`: upstream's
    /// `_run_verbosity` writes the ledger *inside* its per-project loop
    /// (last-project-wins), so `--apply --all` overwrites the baseline with
    /// whatever project sorts last — often a near-empty one. We instead pick the
    /// project with the most transcript bytes and pass its real path via
    /// `--project`. Baseline strata (model / turn kind / size / tools) are
    /// project-independent, so one busy project yields a usable baseline. (A
    /// proper cross-project aggregate belongs upstream; tracked separately.)
    ///
    /// Best-effort and idempotent: skips when a baseline is already present.
    ///
    /// MUST run *before* the proxy starts. The proxy's `SavingsRecorder` loads
    /// the baseline once at boot and, on its periodic flush, writes its
    /// in-memory ledger back to disk — so a baseline written after the proxy is
    /// running is both invisible (never reloaded) and eventually clobbered by an
    /// empty-baseline flush. Seeding first means the recorder boots with the
    /// real baseline and the number shows without an app relaunch. Synchronous
    /// but bounded by `HEADROOM_BASELINE_SEED_TIMEOUT`; callers already run it on
    /// a background thread, so the one-time ~3s scan never blocks the UI.
    ///
    /// The learned verbosity level it also writes is intentionally ignored: the
    /// proxy spawn pins `HEADROOM_VERBOSITY_LEVEL=2`, the manual-override tier.
    pub fn seed_verbosity_baseline_if_needed(&self) {
        if verbosity_baseline_present() {
            log::debug!("verbosity baseline seeding skipped: baseline already present");
            return;
        }
        let entrypoint = self.headroom_entrypoint();
        if !entrypoint.exists() {
            log::debug!(
                "verbosity baseline seeding skipped: entrypoint not yet installed at {}",
                entrypoint.display()
            );
            return;
        }
        log::info!("seeding output-shaper verbosity baseline (no baseline present yet)");
        let Some(project_cwd) = busiest_claude_project_cwd() else {
            log::info!("verbosity baseline seeding skipped: no Claude transcripts found");
            return;
        };
        let args = [
            "learn",
            "--verbosity",
            "--apply",
            "--project",
            project_cwd.as_str(),
        ];
        // Bounded so a pathological transcript corpus can never hang launch:
        // typical runs are a few seconds; the cap only trips on outliers, after
        // which we proceed and retry next launch.
        match run_command_with_timeout(
            &entrypoint,
            &args,
            &self.runtime.root_dir,
            HEADROOM_BASELINE_SEED_TIMEOUT,
        ) {
            Ok(()) => log::info!("seeded output-shaper verbosity baseline from {project_cwd}"),
            Err(err) => log::info!("verbosity baseline seeding failed: {err:#}"),
        }
    }

    pub fn headroom_learn_log_path(&self, project_path: &str) -> PathBuf {
        let logs_dir = self.runtime.logs_dir();
        let project_name = Path::new(project_path)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("project");
        let safe_name: String = project_name
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        let mut hasher = Sha256::new();
        hasher.update(project_path.as_bytes());
        let digest = format!("{:x}", hasher.finalize());
        let short_hash = &digest[..12];
        logs_dir.join(format!("headroom-learn-{safe_name}-{short_hash}.log"))
    }

    pub fn headroom_learn_last_run_at(&self, project_path: &str) -> Option<String> {
        let path = self.headroom_learn_log_path(project_path);
        if let Ok(modified) = std::fs::metadata(path).and_then(|meta| meta.modified()) {
            let timestamp: DateTime<Utc> = modified.into();
            return Some(timestamp.to_rfc3339());
        }

        self.headroom_learn_metadata(project_path)
            .and_then(|metadata| metadata.learned_at)
    }

    /// Bundled metadata used to populate a `ClaudeCodeProject` row. Reads
    /// CLAUDE.md + MEMORY.md once instead of three times, which collapses
    /// 6 file reads per project down to 2 during the project list scan.
    pub fn headroom_learn_project_summary(
        &self,
        project_path: &str,
    ) -> HeadroomLearnProjectSummary {
        let metadata = self.headroom_learn_metadata(project_path);
        let log_last_run_at = std::fs::metadata(self.headroom_learn_log_path(project_path))
            .and_then(|meta| meta.modified())
            .ok()
            .map(|m| {
                let t: DateTime<Utc> = m.into();
                t.to_rfc3339()
            });
        HeadroomLearnProjectSummary {
            last_run_at: log_last_run_at
                .or_else(|| metadata.as_ref().and_then(|m| m.learned_at.clone())),
            has_persisted_learnings: metadata.is_some(),
            pattern_count: metadata.and_then(|m| m.pattern_count),
        }
    }

    pub(crate) fn headroom_learn_metadata(
        &self,
        project_path: &str,
    ) -> Option<HeadroomLearnMetadata> {
        let mut candidates = self
            .headroom_learn_memory_paths(project_path)
            .into_iter()
            .filter_map(|path| read_headroom_learn_metadata_from_path(&path))
            .collect::<Vec<_>>();
        candidates.sort_by(|left, right| right.sort_key.cmp(&left.sort_key));
        candidates
            .into_iter()
            .next()
            .map(|candidate| candidate.metadata)
    }

    pub(crate) fn headroom_learn_memory_paths(&self, project_path: &str) -> Vec<PathBuf> {
        vec![
            Path::new(project_path).join("CLAUDE.md"),
            claude_project_memory_file(project_path),
        ]
    }

    pub fn bootstrap_all(&self) -> Result<ManagedRuntime> {
        self.bootstrap_all_with_progress(|_| {})
    }

    pub fn bootstrap_all_with_progress<F>(&self, mut progress: F) -> Result<ManagedRuntime>
    where
        F: FnMut(BootstrapStepUpdate),
    {
        progress(BootstrapStepUpdate {
            step: "Preparing install",
            message: "Setting up managed directories.".into(),
            eta_seconds: 3,
            percent: 5,
        });
        self.runtime.ensure_layout()?;

        if !self.runtime.standalone_python().exists() {
            progress(BootstrapStepUpdate {
                step: "Downloading Python",
                message: "Fetching pinned standalone Python runtime.".into(),
                eta_seconds: 75,
                percent: 18,
            });
            self.install_python_distribution(|update| progress(update))?;
        } else {
            progress(BootstrapStepUpdate {
                step: "Python runtime",
                message: "Pinned Python runtime already available locally.".into(),
                eta_seconds: 3,
                percent: 18,
            });
        }

        if !self.runtime.managed_python().exists() {
            progress(BootstrapStepUpdate {
                step: "Creating environment",
                message: "Creating isolated Headroom virtual environment.".into(),
                eta_seconds: 25,
                percent: 35,
            });
            self.create_managed_venv()?;
        } else {
            progress(BootstrapStepUpdate {
                step: "Environment",
                message: "Isolated runtime already present.".into(),
                eta_seconds: 3,
                percent: 35,
            });
        }

        progress(BootstrapStepUpdate {
            step: "Installing Headroom",
            message: "Installing Headroom and required dependencies.".into(),
            eta_seconds: 95,
            percent: 58,
        });
        self.install_headroom()?;

        // RTK is opt-in: bootstrap no longer installs it. Users add it from the
        // Addons tab, which calls install_addon("rtk").
        progress(BootstrapStepUpdate {
            step: "Finalizing",
            message: "Writing managed runtime receipts and completion markers.".into(),
            eta_seconds: 6,
            percent: 90,
        });
        self.write_ready_flag()?;
        self.write_bootstrap_receipt()?;
        progress(BootstrapStepUpdate {
            step: "Install complete",
            message: "Headroom runtime installed successfully.".into(),
            eta_seconds: 0,
            percent: 100,
        });
        Ok(self.runtime.clone())
    }
}
