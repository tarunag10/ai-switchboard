use super::*;

impl AppState {
    pub(crate) fn cached_headroom_stats(&self) -> Option<HeadroomDashboardStats> {
        // Dashboard polls at 5s; a 4s TTL caused every poll to miss and
        // re-fetch from the proxy. 12s gives at least one cache hit between
        // dashboard refreshes while keeping session savings visibly fresh.
        const TTL: Duration = Duration::from_secs(12);
        let mut cache = self.cached_headroom_stats.lock();
        if let Some((stats, at)) = cache.as_ref() {
            if at.elapsed() < TTL {
                return stats.clone();
            }
        }
        let stats = fetch_headroom_dashboard_stats();
        *cache = Some((stats.clone(), Instant::now()));
        stats
    }

    pub(crate) fn cached_headroom_history(&self) -> Option<HeadroomSavingsHistoryResponse> {
        // Lifetime history moves slowly — the daily/hourly buckets that drive
        // the Home charts only change a handful of times per minute under
        // active traffic. A 30s TTL absorbs most dashboard polls while still
        // updating the chart's most-recent bucket within one full refresh.
        const TTL: Duration = Duration::from_secs(30);
        // A miss (backend not yet reachable on cold start, or a retained
        // last-good value while the proxy is paused) is cached briefly so the
        // chart resolves/recovers within a few seconds, instead of holding the
        // startup loading state or stale data for a full 30s.
        const MISS_TTL: Duration = Duration::from_secs(3);
        let mut cache = self.cached_headroom_history.lock();
        if let Some((history, at, fresh)) = cache.as_ref() {
            let ttl = if *fresh { TTL } else { MISS_TTL };
            if at.elapsed() < ttl {
                return history.clone();
            }
        }
        match fetch_headroom_savings_history() {
            Some(history) => {
                *cache = Some((Some(history.clone()), Instant::now(), true));
                Some(history)
            }
            None => {
                // Retain the last good history so a transient proxy pause
                // doesn't revert the Home chart to the sparse tracker-only
                // layer. Mark it stale so we re-probe on the short miss TTL and
                // recover quickly once the proxy returns.
                let retained = cache.as_ref().and_then(|(h, _, _)| h.clone());
                *cache = Some((retained.clone(), Instant::now(), false));
                retained
            }
        }
    }

    pub(crate) fn cached_rtk_gain_summary(&self) -> Option<RtkGainSummary> {
        const TTL: Duration = Duration::from_secs(10);
        let mut cache = self.cached_rtk_gain_summary.lock();
        if let Some((stats, at)) = cache.as_ref() {
            if at.elapsed() < TTL {
                return stats.clone();
            }
        }
        let stats = self.tool_manager.rtk_gain_summary();
        *cache = Some((stats.clone(), Instant::now()));
        stats
    }

    pub(crate) fn cached_rtk_today_stats(&self) -> Option<crate::models::RtkTodayStats> {
        const TTL: Duration = Duration::from_secs(10);
        let mut cache = self.cached_rtk_today_stats.lock();
        if let Some((stats, at)) = cache.as_ref() {
            if at.elapsed() < TTL {
                return stats.clone();
            }
        }
        let stats = self.tool_manager.rtk_today_stats();
        *cache = Some((stats.clone(), Instant::now()));
        stats
    }

    pub(crate) fn cached_rtk_daily_stats(&self) -> Option<Vec<crate::models::RtkDailyStats>> {
        const TTL: Duration = Duration::from_secs(10);
        let mut cache = self.cached_rtk_daily_stats.lock();
        if let Some((stats, at)) = cache.as_ref() {
            if at.elapsed() < TTL {
                return stats.clone();
            }
        }
        let stats = self.tool_manager.rtk_daily_stats();
        *cache = Some((stats.clone(), Instant::now()));
        stats
    }

    pub(crate) fn cached_rtk_command_families(&self) -> Vec<RtkCommandFamilyStats> {
        const TTL: Duration = Duration::from_secs(10);
        let mut cache = self.cached_rtk_command_families.lock();
        if let Some((families, at)) = cache.as_ref() {
            if at.elapsed() < TTL {
                return families.clone();
            }
        }
        let families = self.tool_manager.rtk_command_families();
        *cache = Some((families.clone(), Instant::now()));
        families
    }

    pub fn dashboard(&self) -> DashboardState {
        // Callers that take this read-only path (tray updater, bootstrap
        // finalize, account activation) must NOT drain pending milestones —
        // doing so silently consumes crossings before `get_dashboard_state`
        // can fire the aptabase event and the in-app notification.
        self.build_dashboard(false).0
    }

    /// Rebuilds the current local calendar-day briefing from existing evidence,
    /// then refreshes the content-free daily snapshot and durable normalized
    /// event projections. Event writes are idempotent and independently
    /// retained for the shorter detailed-analytics window.
    pub fn daily_usage_briefing(&self) -> crate::analytics_models::DailyUsageBriefingV1 {
        let dashboard = self.dashboard();
        let attribution = self.savings_attribution_events();
        let briefing = crate::daily_briefing::build_briefing(&dashboard, attribution.clone());
        let normalized =
            crate::analytics_normalization::normalize(&dashboard, attribution, |_| true, |_| true);
        if let Err(error) =
            crate::analytics_store::save_events(&self.analytics_dir, &normalized.events)
        {
            log::warn!("could not persist normalized analytics events: {error:#}");
        }
        if let Err(error) =
            crate::analytics_store::save_daily_snapshot(&self.analytics_dir, &briefing)
        {
            log::warn!("could not persist daily usage briefing: {error:#}");
        }
        briefing
    }

    pub fn list_daily_usage_briefings(
        &self,
    ) -> Result<Vec<crate::analytics_models::DailyUsageBriefingV1>> {
        // Always rebuild the current day before listing historical snapshots so
        // a relaunch never returns a stale "today" row.
        self.daily_usage_briefing();
        crate::analytics_store::list_daily_snapshots(&self.analytics_dir)
    }

    pub fn preview_clear_usage_analytics(
        &self,
    ) -> Result<crate::analytics_store::UsageAnalyticsClearPreviewV1> {
        crate::analytics_store::preview_clear(&self.analytics_dir)
    }

    pub fn clear_usage_analytics(
        &self,
    ) -> Result<crate::analytics_store::UsageAnalyticsClearPreviewV1> {
        crate::analytics_store::clear(&self.analytics_dir)
    }

    pub fn list_usage_analytics_events(
        &self,
    ) -> Result<Vec<crate::analytics_models::NormalizedAnalyticsEventV1>> {
        crate::analytics_store::list_events(&self.analytics_dir)
    }

    /// Observe a batch of transformations into ActivityFacts (for feed
    /// synthetic-event detection: new-model / daily-record / all-time-record),
    /// persist any changes, and return the emitted synthetic events plus the
    /// current bounded history of recent synthetic events.
    pub fn observe_activity_from_transformations(
        &self,
        transformations: &[TransformationFeedEvent],
    ) -> ActivityObservation {
        let mut facts = self.activity_facts.lock();
        let mut fresh: Vec<ActivityEvent> = Vec::new();
        let mut ordered: Vec<&TransformationFeedEvent> = transformations.iter().collect();
        // Feed arrives newest-first; observe oldest-first so records update in order.
        ordered.sort_by(|a, b| {
            a.timestamp
                .clone()
                .unwrap_or_default()
                .cmp(&b.timestamp.clone().unwrap_or_default())
        });
        for transformation in ordered {
            let observed_at = transformation
                .timestamp
                .as_deref()
                .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(Utc::now);
            fresh.extend(facts.observe_transformation(transformation, observed_at));
        }

        let _ = facts.save_if_dirty();
        ActivityObservation { fresh }
    }

    pub fn observe_learnings_today(
        &self,
        patterns_today: u32,
        project_inputs: Vec<crate::activity_facts::LearningsProjectInput>,
        active_project_path: Option<&str>,
    ) -> crate::models::LearningsMilestoneEvent {
        let mut facts = self.activity_facts.lock();
        let event = facts.observe_learnings_today(
            patterns_today,
            project_inputs,
            active_project_path,
            Utc::now(),
        );
        let _ = facts.save_if_dirty();
        event
    }

    /// Scan the Claude Code project list for candidates that should be
    /// prompted to run Train. Delegates the decision logic and bookkeeping
    /// (fire-once for never-trained, 7-day cooldown for stale) to
    /// `ActivityFacts::observe_train_suggestions`.
    pub fn observe_train_suggestions(&self, projects: &[ClaudeCodeProject]) -> Vec<ActivityEvent> {
        let mut facts = self.activity_facts.lock();
        let events = facts.observe_train_suggestions(projects, Utc::now());
        let _ = facts.save_if_dirty();
        events
    }

    /// Read-only snapshot of the latest-of-kind slots. The `get_activity_feed`
    /// IPC command wraps this straight into the response; observation runs on
    /// a backend timer and is the sole writer.
    pub fn activity_feed_snapshot(&self) -> crate::models::ActivityFeedSnapshot {
        let mut snapshot = self.activity_facts.lock().activity_feed_snapshot();
        snapshot.rtk_today = self.cached_rtk_today_stats();
        snapshot
    }

    pub fn purge_message_logs(&self) -> crate::models::PurgeResult {
        let mut facts = self.activity_facts.lock();
        facts.reset_for_message_log_purge();
        crate::message_logging::purge_message_logs_with_runtime_logs(
            facts.path(),
            Some(&self.tool_manager.logs_dir()),
        )
    }

    pub fn savings_attribution_events(&self) -> Vec<SavingsAttributionEvent> {
        self.savings_tracker.lock().attribution_events()
    }

    /// Supplies a bounded content-free update when caller evidence changed.
    /// `None` is intentional for duplicate tracker writes and unchanged polls.
    pub fn token_xray_live_update(
        &self,
        since_revision: Option<u64>,
    ) -> Option<crate::analytics_models::TokenXrayLiveUpdateV1> {
        let revision = self.token_xray_revision.load(Ordering::Acquire);
        if since_revision.is_some_and(|known| known >= revision) {
            return None;
        }
        let snapshot = crate::token_xray::build_snapshot_with_cache_metrics(
            &self.dashboard(),
            self.savings_attribution_events(),
            crate::optimization::telemetry_store::prompt_cache_totals_evidence_result()
                .ok()
                .flatten(),
            self.headroom_provider_billed_for_xray(),
            self.headroom_content_class_for_xray(),
        );
        self.token_xray_update_coalescer
            .lock()
            .project(snapshot, revision)
    }

    pub(crate) fn append_savings_attribution(&self, event: &SavingsAttributionEvent) -> Result<()> {
        self.savings_tracker
            .lock()
            .append_attribution_event(event)?;
        self.token_xray_revision.fetch_add(1, Ordering::Release);
        Ok(())
    }

    pub fn savings_attribution_counters(&self) -> Vec<SavingsAttributionCounter> {
        aggregate_savings_attribution_counters(&self.savings_tracker.lock().attribution_events())
    }

    pub fn record_repo_intelligence_attribution(
        &self,
        summary: &crate::models::RepoIntelligenceSummary,
    ) -> Result<()> {
        let Some(event) = build_repo_intelligence_attribution_event(summary) else {
            return Ok(());
        };
        self.append_savings_attribution(&event)
    }

    /// Persist an Agent Memory estimate only when a full secret-safe preview
    /// supplied both before and after token counts. The manifest is structural
    /// metadata only, so the ledger contains neither paths nor instructions.
    pub fn record_agent_memory_attribution(
        &self,
        manifest: &crate::models::AgentMemorySessionManifest,
    ) -> Result<()> {
        let Some(event) = build_agent_memory_attribution_event(manifest) else {
            return Ok(());
        };
        self.append_savings_attribution(&event)
    }

    pub fn record_markitdown_attribution(
        &self,
        changed_files: &[String],
        backup_files: &[String],
    ) -> Result<()> {
        let Some(event) = build_addon_attribution_event(
            "markitdown",
            None,
            Some(changed_files),
            Some(backup_files),
            None,
        ) else {
            return Ok(());
        };
        self.append_savings_attribution(&event)
    }

    pub fn record_caveman_attribution(
        &self,
        caveman_level: &str,
        changed_files: &[String],
        backup_files: &[String],
    ) -> Result<()> {
        let Some(event) = build_addon_attribution_event(
            "caveman",
            Some(caveman_level),
            Some(changed_files),
            Some(backup_files),
            None,
        ) else {
            return Ok(());
        };
        self.append_savings_attribution(&event)
    }

    pub fn record_ponytail_attribution(&self, registered_hosts: &[String]) -> Result<()> {
        let Some(event) =
            build_addon_attribution_event("ponytail", None, None, None, Some(registered_hosts))
        else {
            return Ok(());
        };
        self.append_savings_attribution(&event)
    }

    /// Emit a weekly recap rolling up the 7 days ending last Sunday.
    /// Previously Monday-only; now runs on any day whose check is due so the
    /// first launch after an upgrade catches up on last week's recap if it
    /// was missed. Two gates: `weekly_recap_check_due` (once per 24h) and
    /// the per-week key inside `maybe_record_weekly_recap`.
    pub fn maybe_emit_weekly_recap(&self) -> Option<ActivityEvent> {
        let now = Utc::now();
        // Cheap pre-check — skip aggregation entirely if we've already
        // checked within 24h. The callee re-checks defensively.
        if !self.activity_facts.lock().weekly_recap_check_due(now) {
            return None;
        }

        let today = Local::now().date_naive();
        let recap_monday = most_recent_monday(today);
        let start = recap_monday.checked_sub_days(chrono::Days::new(7))?;
        let end = recap_monday.pred_opt()?;

        let totals = {
            let tracker = self.savings_tracker.lock();
            aggregate_weekly_totals(&tracker.daily_savings, start, end)
        };

        let mut facts = self.activity_facts.lock();
        let event = facts.maybe_record_weekly_recap(recap_monday, totals, now);
        let _ = facts.save_if_dirty();
        event
    }
}
