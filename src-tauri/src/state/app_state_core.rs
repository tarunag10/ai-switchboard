use super::*;

impl AppState {
    pub fn new() -> Result<Self> {
        Self::new_in(app_data_dir())
    }

    pub(crate) fn new_in(base_dir: PathBuf) -> Result<Self> {
        ensure_data_dirs(&base_dir)?;

        let runtime = ManagedRuntime::bootstrap_root(&base_dir);
        let tool_manager = ToolManager::new(runtime);
        let semantic_cache = match crate::semantic_cache::SemanticCacheService::open(
            base_dir.join("semantic-cache.sqlite3"),
            base_dir.join("semantic-cache.json"),
        ) {
            Ok(service) => std::sync::Arc::new(service),
            Err(err) => {
                // A corrupt/locked optional cache must never prevent the
                // switchboard or provider routing from starting. Fall back to
                // an empty disabled in-memory cache and leave the disk receipt
                // for Doctor/log inspection.
                log::warn!("response cache unavailable; using disabled in-memory fallback: {err}");
                let fallback = crate::semantic_cache::SemanticCacheService::open(
                    ":memory:",
                    base_dir.join("semantic-cache-fallback.json"),
                )
                .map_err(|fallback_err| {
                    anyhow::anyhow!("opening response cache fallback: {fallback_err}")
                })?;
                fallback.set_enabled(false).map_err(|fallback_err| {
                    anyhow::anyhow!("disabling response cache fallback: {fallback_err}")
                })?;
                std::sync::Arc::new(fallback)
            }
        };
        let (launch_profile, launch_profile_path) = LaunchProfile::load_or_create(&base_dir)?;
        let (last_known_good_plan, last_known_good_plan_path) = LastKnownGoodPlan::load(&base_dir);
        let repo_memory_mcp_state_path = config_file(&base_dir, "repo-memory-mcp-session.json");
        let repo_memory_mcp_state =
            RepoMemoryMcpSessionState::load(&repo_memory_mcp_state_path).unwrap_or_default();
        let savings_tracker = SavingsTracker::load_or_create(&base_dir)?;
        let activity_facts = ActivityFacts::load_or_create(&base_dir)?;

        let proxy_session_auth = crate::proxy_session_auth::ProxySessionAuth::open(&base_dir);
        let state = Self {
            tool_manager,
            semantic_cache,
            proxy_session_auth,
            model_routing_completion_handles: Mutex::new(BTreeMap::new()),
            completed_model_routing_runs: Mutex::new(BTreeMap::new()),
            analytics_dir: base_dir.join("analytics"),
            recent_usage: Mutex::new(Vec::new()),
            token_xray_revision: AtomicU64::new(0),
            token_xray_update_coalescer: Mutex::new(Default::default()),
            headroom_process: Mutex::new(None),
            repo_memory_mcp_process: Mutex::new(None),
            lifecycle_lock: Mutex::new(()),
            upgrade_lock: Mutex::new(()),
            runtime_paused: Mutex::new(false),
            runtime_auto_paused: AtomicBool::new(false),
            runtime_starting: Mutex::new(false),
            runtime_upgrade_in_progress: Mutex::new(false),
            runtime_upgrade_progress: Mutex::new(RuntimeUpgradeProgress {
                running: false,
                complete: false,
                failed: false,
                current_step: "Idle".into(),
                message: String::new(),
                overall_percent: 0,
                from_version: None,
                to_version: None,
            }),
            last_startup_error: Mutex::new(None),
            bootstrap_progress: Mutex::new(BootstrapProgress {
                running: false,
                complete: false,
                failed: false,
                current_step: "Idle".into(),
                message: "Installer has not started.".into(),
                current_step_eta_seconds: 0,
                overall_percent: 0,
            }),
            claude_bearer_token: Arc::new(Mutex::new(None)),
            codex_rate_limits: Arc::new(Mutex::new(None)),
            codex_plan_tier: Arc::new(Mutex::new(None)),
            proxy_bypass: Arc::new(AtomicBool::new(false)),
            codex_bypass: Arc::new(AtomicBool::new(false)),
            fresh_bearer_tx: Mutex::new(None),
            codex_gate_violation_streak: Arc::new(AtomicU32::new(0)),
            pricing_gate_violation_streak: Arc::new(AtomicU32::new(0)),
            headroom_learn_state: Mutex::new(HeadroomLearnRuntimeState::default()),
            launch_profile: Mutex::new(launch_profile),
            launch_profile_path,
            last_known_good_plan: Mutex::new(last_known_good_plan),
            last_known_good_plan_path,
            repo_memory_mcp_state: Mutex::new(repo_memory_mcp_state),
            repo_memory_mcp_state_path,
            savings_tracker: Mutex::new(savings_tracker),
            activity_facts: Mutex::new(activity_facts),
            cached_clients: Mutex::new(None),
            cached_headroom_stats: Mutex::new(None),
            cached_headroom_history: Mutex::new(None),
            cached_rtk_gain_summary: Mutex::new(None),
            cached_rtk_today_stats: Mutex::new(None),
            cached_rtk_daily_stats: Mutex::new(None),
            cached_rtk_command_families: Mutex::new(None),
            cached_claude_profile: Mutex::new(None),
            cached_codex_profile: Mutex::new(None),
            stale_profile_since: Mutex::new(None),
            last_pushed_identity_fingerprint: Mutex::new(None),
            last_complete_identity_fetch_at: Mutex::new(None),
            cached_memory_export: Mutex::new(None),
            cached_claude_code_projects: Mutex::new(None),
            cached_headroom_learn_prereq: Mutex::new(None),
            cached_runtime_status: Mutex::new(None),
            kompress_prefetch_attempted: AtomicBool::new(false),
            savings_history_loaded: AtomicBool::new(false),
        };

        Ok(state)
    }

    pub fn set_fresh_bearer_notifier(
        &self,
        fresh_bearer_tx: crate::proxy_intercept::FreshBearerNotifier,
    ) {
        *self.fresh_bearer_tx.lock() = Some(fresh_bearer_tx);
    }

    pub fn ensure_proxy_intercept_running(&self) {
        if intercept_port_accepts_connection() {
            return;
        }
        let Some(fresh_bearer_tx) = self.fresh_bearer_tx.lock().clone() else {
            log::warn!("cannot respawn proxy intercept: bearer notifier is not initialized");
            return;
        };
        log::warn!("proxy intercept on 127.0.0.1:6767 is not accepting connections; respawning");
        crate::proxy_intercept::spawn(
            Arc::clone(&self.claude_bearer_token),
            Arc::clone(&self.codex_rate_limits),
            Arc::clone(&self.codex_plan_tier),
            Arc::clone(&self.proxy_bypass),
            Arc::clone(&self.codex_bypass),
            Arc::clone(&self.semantic_cache),
            Arc::clone(&self.proxy_session_auth),
            fresh_bearer_tx,
        );
        self.invalidate_runtime_status_cache();
    }

    pub fn warm_runtime_on_launch(&self, app: &tauri::AppHandle) {
        // Always check for a mid-upgrade interrupt first. If the last app
        // run was killed between move-aside and commit, the venv.backup/
        // dir holds the real working environment and the live venv is a
        // partial install. Restore before doing anything else.
        let _ = self.tool_manager.recover_from_interrupted_upgrade();

        if !self.tool_manager.python_runtime_installed() {
            // First-run; start_bootstrap (wizard) handles install.
            return;
        }

        let saved_mode = crate::client_adapters::load_switchboard_mode();
        let wants_headroom = matches!(
            saved_mode,
            Some(SwitchboardMode::Headroom | SwitchboardMode::Full) | None
        );
        let wants_rtk = matches!(
            saved_mode,
            Some(SwitchboardMode::Rtk | SwitchboardMode::Full) | None
        );

        if !wants_headroom {
            self.stop_headroom();
            self.set_runtime_paused(true);
            self.set_runtime_auto_paused(false);
        }

        self.set_runtime_starting(true);
        self.enforce_pricing_gate();
        self.stop_python_if_gated();

        // rtk is pinned to a specific version in source. On an app upgrade the
        // bundled binary on disk can be stale because bootstrap only runs on
        // first-run. Reinstall if the receipt's version doesn't match the
        // pinned version. install_rtk hits GitHub Releases, so this needs
        // network — failure here is logged and we move on.
        match self.tool_manager.ensure_rtk_current() {
            Ok(true) => log::info!("rtk refreshed to pinned version on launch"),
            Ok(false) => {}
            Err(err) => log::warn!("rtk version check on launch failed: {err}"),
        }

        if wants_rtk {
            if let Err(err) = ensure_rtk_integrations(
                &self.tool_manager.rtk_entrypoint(),
                &self.tool_manager.managed_python(),
            ) {
                log::warn!("RTK integrations failed during warm_runtime_on_launch: {err:#}");
            }
        }

        // App-version-triggered atomic runtime upgrade. Replaces the old
        // receipt-vs-pinned drift path.
        if self.should_run_runtime_upgrade(app) {
            // Auto-trigger never forces rebuild — that's reserved for the
            // user-facing "Retry with full rebuild" recovery flow.
            self.run_upgrade_with_ui(app, false);
        } else {
            // No Python maintenance needed, but the desktop app version may
            // still have moved (cosmetic-only release on the same headroom-ai
            // pin). Without this stamp the launch profile drifts: every
            // version in the chain that ships the same headroom-ai never
            // gets recorded, and `previous_app_version` reads back as
            // whatever desktop version most recently changed the Python pin
            // — which can be many releases stale.
            let current_app_version = app.package_info().version.to_string();
            if self.can_stamp_no_maintenance(&current_app_version) {
                self.stamp_app_version(&current_app_version);
            }
        }

        // Independent of the upgrade: if MCP is not configured (e.g. it failed
        // during a prior install), retry it now.
        if wants_headroom {
            if let Err(err) = self.tool_manager.ensure_mcp_configured() {
                // install_headroom_mcp captures rich structured data to Sentry
                // at the failure site; log to file only to avoid a duplicate
                // (and stripped) Sentry event from the FileLogger forwarder.
                log::info!("headroom MCP configuration failed: {err:#}");
            }
        } else {
            self.set_runtime_starting(false);
            self.invalidate_runtime_status_cache();
            return;
        }

        // Seed the output-shaper savings baseline BEFORE starting the proxy.
        // This is the launch path for already-installed users (start_bootstrap
        // only runs the first-install wizard), so without it the seeding never
        // runs after an app update. It must precede proxy start: the recorder
        // loads the baseline once at boot and clobbers a later-written one on
        // flush, so seeding first is what lets the number appear without an app
        // relaunch. Idempotent and bounded; we are already on a background
        // thread, so the one-time scan does not block the UI.
        self.tool_manager.seed_verbosity_baseline_if_needed();

        match self.ensure_headroom_running() {
            Ok(()) => {
                crate::port_conflict::note_proxy_started(app);
            }
            Err(err) => {
                log::debug!("failed to auto-start headroom during app launch: {err}");
                let handled = crate::port_conflict::note_proxy_failed(app, &err, true);
                if !handled {
                    crate::capture_headroom_start_failure(
                        "headroom auto-start failed during launch",
                        &err,
                    );
                }
            }
        }

        self.verify_repo_memory_mcp_on_app_relaunch();

        // Hold `starting` until the probe `runtime_status()` uses
        // (`is_headroom_proxy_reachable` → 6767/readyz) actually returns true.
        // `wait_for_boot_validation` accepts /livez, which can flip green
        // before /readyz does; clearing `starting` on livez alone opens a
        // window where the UI poller sees !running && !starting and fires
        // the "Headroom isn't running" notification while readiness is still
        // loading.
        //
        // 5-minute ceiling: cold-boot in the Python proxy synchronously warms
        // an ONNX embedder (hf_hub_download of all-MiniLM-L6-v2), which on
        // first launch or with a slow network can hold /readyz at 503 for
        // 30s+. The old 60s deadline cleared `starting` before /readyz came
        // up, letting the watchdog auto-pause a process that was about to
        // recover — see Sentry `proxy_unreachable_post_boot`. The loop breaks
        // immediately on reachability, so a longer ceiling has no cost in the
        // happy path; this only changes behavior for genuinely slow boots.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
        while std::time::Instant::now() < deadline {
            if is_headroom_proxy_reachable() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }

        self.set_runtime_starting(false);
    }
}
