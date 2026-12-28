use super::*;

impl AppState {
    pub fn dashboard_with_pending_milestones(&self) -> (DashboardState, PendingMilestones) {
        self.build_dashboard(true)
    }

    pub(crate) fn build_dashboard(
        &self,
        drain_pending_milestones: bool,
    ) -> (DashboardState, PendingMilestones) {
        let tools = self.tool_manager.list_tools();
        let clients = self.cached_clients();
        let recent_usage = self.recent_usage.lock().clone();
        let insights = build_insights(
            &recent_usage,
            &clients,
            self.tool_manager.python_runtime_installed(),
        );
        let (mut snapshot, mut daily_savings, mut hourly_savings) = {
            let tracker = self.savings_tracker.lock();
            (
                tracker.snapshot(),
                tracker.daily_savings(),
                tracker.hourly_savings(),
            )
        };
        let mut pending_milestones = PendingMilestones::default();

        let stats = self.cached_headroom_stats();
        let history = self.cached_headroom_history();
        if history.is_some() {
            self.savings_history_loaded
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }

        if let Some(stats) = stats.as_ref() {
            if let Some((updated, updated_daily, updated_hourly, milestones)) =
                self.record_savings_snapshot(stats, drain_pending_milestones)
            {
                snapshot = updated;
                daily_savings = updated_daily;
                hourly_savings = updated_hourly;
                pending_milestones = milestones;
            }
        }

        if let Some(stats) = stats.as_ref() {
            if let Some(requests) = stats.session_requests {
                snapshot.session_requests = requests;
            }
            if let Some(saved_usd) = stats.session_estimated_savings_usd {
                snapshot.session_estimated_savings_usd = saved_usd;
            }
            if let Some(saved_tokens) = stats.session_estimated_tokens_saved {
                snapshot.session_estimated_tokens_saved = saved_tokens;
            }
            if let Some(savings_pct) = stats.session_savings_pct {
                snapshot.session_savings_pct = savings_pct;
            }
        }

        let output_reduction = stats
            .as_ref()
            .and_then(|s| s.output_reduction.as_ref())
            .map(|o| crate::models::OutputReduction {
                method: o.method.clone(),
                reduction_percent: o.reduction_percent,
                ci_low_percent: o.ci_low_percent,
                ci_high_percent: o.ci_high_percent,
                requests: o.requests,
            });

        if let Some(history) = history.as_ref() {
            if let Some(saved_usd) = history.lifetime_estimated_savings_usd {
                snapshot.lifetime_estimated_savings_usd = saved_usd;
            }
            if let Some(saved_tokens) = history.lifetime_estimated_tokens_saved {
                snapshot.lifetime_estimated_tokens_saved = saved_tokens;
            }
            let cutoff_date = savings_history_cutoff_date();
            let cutoff_hour = format!("{cutoff_date}T00:00");
            let native_daily = history.daily_savings();
            let native_hourly = history.hourly_savings();

            // Lock the backend's authoritative settled rollups into the local
            // archive so they survive its history trimming and fill gaps from
            // periods the app wasn't running.
            {
                let today_key = local_day_key(Local::now());
                let mut tracker = self.savings_tracker.lock();
                if tracker.ingest_native_rollups(
                    &native_daily,
                    &native_hourly,
                    &cutoff_date,
                    &today_key,
                ) {
                    let _ = tracker.persist_state();
                }
            }

            daily_savings = merge_daily_savings(daily_savings, native_daily, &cutoff_date);
            hourly_savings = merge_hourly_savings(hourly_savings, native_hourly, &cutoff_hour);
        }

        let (launch_experience, accepted_terms_version) = {
            let profile = self.launch_profile.lock();
            (
                profile.launch_experience.clone(),
                profile.accepted_terms_version,
            )
        };

        (
            DashboardState {
                app_version: "0.0.0".into(),
                launch_experience,
                bootstrap_complete: self.tool_manager.python_runtime_installed(),
                python_runtime_installed: self.tool_manager.python_runtime_installed(),
                lifetime_requests: snapshot.lifetime_requests,
                lifetime_estimated_savings_usd: snapshot.lifetime_estimated_savings_usd,
                lifetime_estimated_tokens_saved: snapshot.lifetime_estimated_tokens_saved,
                session_requests: snapshot.session_requests,
                session_estimated_savings_usd: snapshot.session_estimated_savings_usd,
                session_estimated_tokens_saved: snapshot.session_estimated_tokens_saved,
                session_savings_pct: snapshot.session_savings_pct,
                output_reduction,
                daily_savings,
                hourly_savings,
                savings_history_loaded: self
                    .savings_history_loaded
                    .load(std::sync::atomic::Ordering::Relaxed),
                tools,
                clients,
                recent_usage,
                insights,
                required_terms_version: REQUIRED_TERMS_VERSION,
                accepted_terms_version,
                terms_url: TERMS_URL.to_string(),
            },
            pending_milestones,
        )
    }

    /// Cache TTL for `list_claude_code_projects`. Long enough that rapid tab
    /// switches and pre-warms hit the cache instead of re-scanning the
    /// projects directory. A dedicated background thread
    /// (`spawn_claude_projects_warmer`) keeps this fresh at ~75s cadence so
    /// most Optimize opens still avoid a cold filesystem scan.
    /// Completed learn runs explicitly invalidate via
    /// `invalidate_claude_code_projects_cache`, so staleness isn't a concern
    /// for learn-driven UI updates.
    const CLAUDE_PROJECTS_CACHE_TTL: Duration = Duration::from_secs(90);

    pub fn list_claude_code_projects(&self) -> Result<Vec<ClaudeCodeProject>> {
        if let Some(cached) = self.cached_claude_code_projects_fresh() {
            return Ok(cached);
        }
        let projects = self.list_claude_code_projects_uncached()?;
        *self.cached_claude_code_projects.lock() = Some((projects.clone(), Instant::now()));
        Ok(projects)
    }

    pub(crate) fn cached_claude_code_projects_fresh(&self) -> Option<Vec<ClaudeCodeProject>> {
        let cache = self.cached_claude_code_projects.lock();
        if let Some((ref projects, at)) = *cache {
            if at.elapsed() < Self::CLAUDE_PROJECTS_CACHE_TTL {
                return Some(projects.clone());
            }
        }
        None
    }

    pub fn invalidate_claude_code_projects_cache(&self) {
        *self.cached_claude_code_projects.lock() = None;
    }

    pub(crate) fn list_claude_code_projects_uncached(&self) -> Result<Vec<ClaudeCodeProject>> {
        let projects_dir = claude_projects_dir();
        if !projects_dir.exists() {
            return Ok(Vec::new());
        }

        let mut grouped_projects = BTreeMap::<String, ClaudeProjectScan>::new();
        let entries = std::fs::read_dir(&projects_dir)
            .with_context(|| format!("reading {}", projects_dir.display()))?;

        for entry in entries.filter_map(|item| item.ok()) {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }

            let folder_name = entry
                .file_name()
                .to_str()
                .map(|value| value.to_string())
                .unwrap_or_default();
            if folder_name.is_empty() || folder_name.starts_with('.') {
                continue;
            }

            let session_files = list_session_jsonl_files(&path);
            if session_files.is_empty() {
                continue;
            }

            let latest_file = session_files
                .iter()
                .max_by_key(|file| {
                    std::fs::metadata(file)
                        .and_then(|meta| meta.modified())
                        .ok()
                })
                .cloned();
            let Some(latest_file) = latest_file else {
                continue;
            };

            let Some(modified) = std::fs::metadata(&latest_file)
                .and_then(|meta| meta.modified())
                .ok()
            else {
                continue;
            };

            let project_path = extract_cwd_from_session_file(&latest_file)
                .unwrap_or_else(|| decode_project_folder_name(&folder_name));
            // Skip ghost projects: `~/.claude/projects/` holds session files
            // for folders that have since been moved or deleted. Falling back
            // to the raw (non-canonical) path surfaces these as live projects,
            // triggers Train suggestions that can never resolve, and — when a
            // ghost shares a basename with a real project — makes the Activity
            // tile look like it's nagging about the working copy.
            let project_path = match std::fs::canonicalize(&project_path) {
                Ok(p) => p.to_string_lossy().into_owned(),
                Err(_) => continue,
            };
            if project_path.trim().is_empty() {
                continue;
            }
            let scan = grouped_projects.entry(project_path).or_default();
            scan.last_worked_at = scan.last_worked_at.max(Some(modified));
            scan.add_session_files(session_files);
        }

        let mut projects = Vec::new();
        for (project_path, scan) in grouped_projects {
            let Some(project) = build_claude_code_project(&self.tool_manager, project_path, scan)
            else {
                continue;
            };
            projects.push(project);
        }

        projects.sort_by(|left, right| right.last_worked_at.cmp(&left.last_worked_at));
        Ok(projects)
    }

    pub(crate) fn record_savings_snapshot(
        &self,
        stats: &HeadroomDashboardStats,
        drain_pending_milestones: bool,
    ) -> Option<(
        SavingsTotalsSnapshot,
        Vec<DailySavingsPoint>,
        Vec<HourlySavingsPoint>,
        PendingMilestones,
    )> {
        let mut tracker = self.savings_tracker.lock();
        let snapshot = tracker.observe(stats)?;
        let daily_savings = tracker.daily_savings();
        let hourly_savings = tracker.hourly_savings();
        let _ = maybe_append_measured_headroom_attribution(&mut tracker, stats);
        let milestones = if drain_pending_milestones {
            PendingMilestones {
                token: tracker.take_pending_lifetime_token_milestones(),
            }
        } else {
            PendingMilestones::default()
        };
        Some((snapshot, daily_savings, hourly_savings, milestones))
    }

    pub(crate) fn pricing_allows_optimization(&self) -> bool {
        pricing::get_pricing_status(self)
            .map(|status| status.optimization_allowed)
            .unwrap_or(true)
    }

    /// Flip the bypass flag based on current pricing. Safe to call while
    /// holding `lifecycle_lock` — this never tries to acquire it. Stopping
    /// the Python proxy is `stop_python_if_gated`'s job (it does take the
    /// lock) and must be invoked separately.
    ///
    /// Does NOT touch `client-setup.json`, `~/.claude/settings.json`, or
    /// shell blocks. Those are durable user setup, not runtime state — the
    /// bypass flag alone is enough to make the Rust intercept pass traffic
    /// straight through to api.anthropic.com while Python is down.
    pub(crate) fn enforce_pricing_gate(&self) {
        match pricing::get_pricing_status(self) {
            Ok(status) if !status.optimization_allowed => {
                self.proxy_bypass
                    .store(true, std::sync::atomic::Ordering::Release);
            }
            Ok(_) => {
                self.proxy_bypass
                    .store(false, std::sync::atomic::Ordering::Release);
            }
            Err(_) => {}
        }
    }

    /// Stop the Python proxy when pricing currently disallows optimization.
    /// Acquires `lifecycle_lock`, so callers MUST NOT already hold it.
    pub(crate) fn stop_python_if_gated(&self) {
        if !self.pricing_allows_optimization() {
            self.stop_headroom();
        }
    }

    /// Reconcile the runtime against a freshly evaluated pricing status.
    /// Detects gated→ungated and ungated→gated transitions and runs the
    /// matching side-effects (start/stop the Python proxy, flip the bypass
    /// flag). Idempotent on no-op cases — safe to call from every pricing
    /// poll.
    ///
    /// The ungated→gated transition is debounced: the bypass flip only
    /// fires once `optimization_allowed=false` has been observed for
    /// `PRICING_GATE_DEBOUNCE_POLLS` consecutive polls. The gated→ungated
    /// direction has no debounce — recovery should be immediate.
    ///
    /// Acquires `lifecycle_lock` (via `stop_headroom` / `ensure_headroom_running`),
    /// so callers MUST NOT already hold it.
    pub fn apply_pricing_gate_status(&self, status: &crate::models::HeadroomPricingStatus) {
        let was_bypassed = self.proxy_bypass.load(std::sync::atomic::Ordering::Acquire);
        let should_bypass = !status.optimization_allowed;

        if should_bypass {
            // Once bypassed, the streak is moot — keep it pinned at the
            // threshold so a future gated→ungated→gated re-flip still
            // requires a full debounce window.
            if was_bypassed {
                return;
            }
            let prev = self
                .pricing_gate_violation_streak
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            let streak = prev.saturating_add(1);
            if streak < PRICING_GATE_DEBOUNCE_POLLS {
                log::info!(
                    "pricing_gate: gated reading {streak}/{PRICING_GATE_DEBOUNCE_POLLS} — debouncing before bypass flip"
                );
                return;
            }
            // Transition: ungated → gated. Flip bypass FIRST so the Rust
            // intercept passes new requests straight through to Anthropic
            // while we're tearing Python down — otherwise there's a window
            // where 6767 → 6768 connect fails and Claude Code sees 502.
            self.proxy_bypass
                .store(true, std::sync::atomic::Ordering::Release);
            self.stop_headroom();
        } else {
            // Any ungated reading clears the violation streak so a later
            // gated reading starts the debounce window over.
            self.pricing_gate_violation_streak
                .store(0, std::sync::atomic::Ordering::Release);
            if was_bypassed {
                // Transition: gated → ungated (e.g., user just upgraded or
                // weekly usage rolled over). Clear bypass and bring Python
                // back online. No client_setups restore needed — gating
                // never tore them down.
                self.proxy_bypass
                    .store(false, std::sync::atomic::Ordering::Release);
                if let Err(err) = self.ensure_headroom_running() {
                    log::warn!(
                        "apply_pricing_gate_status: ensure_headroom_running failed: {err:#}"
                    );
                }
            }
        }
    }

    pub fn codex_plan_tier(&self) -> crate::models::CodexPlanTier {
        (*self.codex_plan_tier.lock()).unwrap_or(crate::models::CodexPlanTier::Unknown)
    }

    /// TTL-cached Codex identity profile, the Codex analog of
    /// `cached_claude_profile`. Reads `~/.codex/auth.json` at most once per TTL.
    /// `None` when nothing is known yet (no auth.json and no live capture).
    pub fn cached_codex_profile(&self) -> Option<CodexAccountProfile> {
        const TTL: Duration = Duration::from_secs(300);
        {
            let cache = self.cached_codex_profile.lock();
            if let Some((profile, at)) = &*cache {
                if at.elapsed() < TTL {
                    return profile.clone();
                }
            }
        }
        let profile = pricing::detect_codex_profile(self);
        *self.cached_codex_profile.lock() = Some((profile.clone(), Instant::now()));
        profile
    }

    /// Codex-only parallel to `apply_pricing_gate_status`. Flips `codex_bypass`
    /// from the Codex gate's `optimization_allowed`, debounced the same way.
    /// Unlike the Claude gate this NEVER stops the Python backend — enforcement
    /// is per-request in the intercept (OpenAI-path traffic forwards direct),
    /// so a Codex overage can't pause Claude optimization for a mixed user.
    pub fn apply_codex_pricing_gate_status(&self, codex: Option<&crate::models::CodexUsage>) {
        let was_bypassed = self.codex_bypass.load(std::sync::atomic::Ordering::Acquire);
        // No Codex usage signal yet → leave the current state untouched rather
        // than clearing a gate that a transient empty poll didn't disprove.
        let Some(codex) = codex else {
            return;
        };
        let should_bypass = !codex.optimization_allowed;

        if should_bypass {
            if was_bypassed {
                return;
            }
            let prev = self
                .codex_gate_violation_streak
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            let streak = prev.saturating_add(1);
            if streak < PRICING_GATE_DEBOUNCE_POLLS {
                log::info!(
                    "codex_gate: gated reading {streak}/{PRICING_GATE_DEBOUNCE_POLLS} — debouncing before bypass flip"
                );
                return;
            }
            self.codex_bypass
                .store(true, std::sync::atomic::Ordering::Release);
        } else {
            self.codex_gate_violation_streak
                .store(0, std::sync::atomic::Ordering::Release);
            if was_bypassed {
                self.codex_bypass
                    .store(false, std::sync::atomic::Ordering::Release);
            }
        }
    }
}
