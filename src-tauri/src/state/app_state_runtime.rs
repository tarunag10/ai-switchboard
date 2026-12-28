use super::*;

impl AppState {
    /// Returns true if the tracked Headroom process has DEFINITIVELY exited.
    ///
    /// Only reports exited on `Ok(Some(status))` — i.e., the OS told us the
    /// child reaped. `None` (no tracked child) is NOT treated as exited,
    /// because `ensure_headroom_running` intentionally skips spawning when
    /// the intercept layer already reports the proxy reachable; in that
    /// case there's a live proxy we just don't own the Child handle for.
    /// `Err` (child was reaped by someone else) is also not treated as
    /// exited — the OS-level process may well still be serving traffic.
    pub(crate) fn headroom_process_exited(&self) -> Option<String> {
        let mut guard = self.headroom_process.lock();
        match guard.as_mut() {
            None => None,
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(format!("{status}")),
                Ok(None) => None,
                Err(err) => {
                    log::warn!(
                        "headroom_process_exited: try_wait returned Err (treating as still alive): {err}"
                    );
                    None
                }
            },
        }
    }

    /// True iff we own a tracked proxy child that has not yet exited.
    /// Distinguishes "alive (possibly still cold-booting)" from both
    /// "exited/crashed" and "no tracked child at all". `headroom_process_exited`
    /// collapses the latter two into `None`, but the watchdog needs to tell
    /// them apart: an unreachable backend whose tracked child is still alive is
    /// a download-in-progress worth waiting on, whereas a missing or exited
    /// child is a genuine failure to auto-pause immediately.
    pub(crate) fn tracked_child_alive(&self) -> bool {
        let mut guard = self.headroom_process.lock();
        match guard.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }

    pub fn launch_count(&self) -> u64 {
        self.launch_profile.lock().launch_count
    }

    pub fn launch_experience_label(&self) -> &'static str {
        match self.launch_profile.lock().launch_experience {
            LaunchExperience::FirstRun => "first_run",
            LaunchExperience::Resume => "resume",
            LaunchExperience::Dashboard => "dashboard",
        }
    }

    pub fn should_present_on_launch(&self) -> bool {
        true
    }

    pub fn setup_wizard_complete(&self) -> bool {
        self.launch_profile.lock().setup_wizard_complete
    }

    pub fn mark_setup_wizard_complete(&self) {
        let mut profile = self.launch_profile.lock();
        if profile.setup_wizard_complete {
            return;
        }
        profile.setup_wizard_complete = true;
        persist_launch_profile(&self.launch_profile_path, &profile);
    }

    pub fn accepted_terms_version(&self) -> u32 {
        self.launch_profile.lock().accepted_terms_version
    }

    pub fn mark_terms_accepted(&self, version: u32) {
        let mut profile = self.launch_profile.lock();
        if profile.accepted_terms_version >= version {
            return;
        }
        profile.accepted_terms_version = version;
        persist_launch_profile(&self.launch_profile_path, &profile);
    }

    pub fn cached_clients(&self) -> Vec<ClientStatus> {
        const TTL: Duration = Duration::from_secs(8);
        let mut cache = self.cached_clients.lock();
        if let Some((ref clients, at)) = *cache {
            if at.elapsed() < TTL {
                return clients.clone();
            }
        }
        let clients = detect_clients();
        *cache = Some((clients.clone(), Instant::now()));
        clients
    }

    pub fn cached_memory_export(&self) -> Option<String> {
        // Long TTL is safe because:
        //   - live-learning deletion explicitly calls `invalidate_memory_export_cache`
        //   - the activity observer background thread keeps the cache warm on an
        //     independent cadence, so cache misses rarely land on the IPC path
        const TTL: Duration = Duration::from_secs(60);
        let cache = self.cached_memory_export.lock();
        if let Some((ref s, at)) = *cache {
            if at.elapsed() < TTL {
                return Some(s.clone());
            }
        }
        None
    }

    pub fn store_memory_export(&self, stdout: String) {
        *self.cached_memory_export.lock() = Some((stdout, Instant::now()));
    }

    pub fn invalidate_memory_export_cache(&self) {
        *self.cached_memory_export.lock() = None;
    }

    /// Returns the captured Claude bearer token if it is still within its TTL.
    /// Returns `None` if no token has been captured or the last capture is
    /// stale — in either case the caller should prompt the user to send a
    /// fresh request through the proxy.
    pub fn current_bearer_token(&self) -> Option<String> {
        self.claude_bearer_token
            .lock()
            .as_ref()
            .and_then(|token| token.value_if_fresh(BEARER_TOKEN_TTL).map(str::to_string))
    }

    pub fn cached_claude_profile(&self) -> ClaudeAccountProfile {
        const TTL: Duration = Duration::from_secs(300);
        // How long a run of transient profile-fetch failures may suppress the
        // banner before we surface it. Comfortably longer than a normal token
        // rotation gap, short enough that a genuinely expired/revoked token
        // still gets the user's attention.
        const STALE_PROFILE_ESCALATE_AFTER: Duration = Duration::from_secs(15 * 60);

        let current_token = self.current_bearer_token();

        {
            let cache = self.cached_claude_profile.lock();
            if let Some((cached_token, profile, at)) = &*cache {
                if *cached_token == current_token && at.elapsed() < TTL {
                    return profile.clone();
                }
            }
        }

        let detection = pricing::detect_claude_profile_uncached(self);
        let profile = detection.profile;
        if pricing::is_identity_complete(&profile) {
            self.record_complete_identity_fetch();
            *self.stale_profile_since.lock() = None;
        }

        // During a token-rotation gap the captured bearer is briefly stale and
        // Anthropic rejects the profile fetch (401/403, or a 5xx/network blip).
        // Rather than flashing an alarming "sign out" banner, keep serving the
        // last identity-complete profile until a fresh bearer flows through and
        // the next fetch succeeds. We re-key it to the current token so repeated
        // UI polls within this gap don't re-hit Anthropic with the stale token.
        //
        // If the failures persist past STALE_PROFILE_ESCALATE_AFTER the gap is
        // no longer a momentary rotation blip, so we stop suppressing and let
        // the real error (and its banner) through.
        if detection.error_is_transient && !pricing::is_identity_complete(&profile) {
            let escalate = {
                let mut since = self.stale_profile_since.lock();
                let started = since.get_or_insert_with(Instant::now);
                started.elapsed() >= STALE_PROFILE_ESCALATE_AFTER
            };
            if !escalate {
                let mut cache = self.cached_claude_profile.lock();
                if let Some((_, prev, _)) = cache.as_ref() {
                    if pricing::is_identity_complete(prev) {
                        let good = prev.clone();
                        *cache = Some((current_token, good.clone(), Instant::now()));
                        return good;
                    }
                }
            }
        }

        let mut cache = self.cached_claude_profile.lock();
        *cache = Some((current_token, profile.clone(), Instant::now()));
        profile
    }

    /// True iff a `desktop/grace/start` post with this exact set of Claude
    /// fields has already been recorded as successful in this session.
    /// Identity-pusher worker uses this to skip repeat posts when the bearer
    /// rotates but the underlying account/plan has not changed.
    pub fn identity_fingerprint_already_pushed(
        &self,
        fp: &crate::pricing::IdentityFingerprint,
    ) -> bool {
        self.last_pushed_identity_fingerprint
            .lock()
            .as_ref()
            .map(|prev| prev == fp)
            .unwrap_or(false)
    }

    /// Mark the given fingerprint as the most recent one we've pushed to
    /// `desktop/grace/start`. Called by the worker after a successful post,
    /// and by the sign-in / activation paths that send the same payload.
    pub fn record_pushed_identity_fingerprint(&self, fp: crate::pricing::IdentityFingerprint) {
        *self.last_pushed_identity_fingerprint.lock() = Some(fp);
    }

    /// True iff a fresh OAuth profile fetch returned a *complete* identity
    /// (UUID + email + non-Unknown plan tier) within `max_age`. The
    /// identity-pusher worker uses this to throttle further OAuth calls.
    pub fn complete_identity_fetched_within(&self, max_age: Duration) -> bool {
        self.last_complete_identity_fetch_at
            .lock()
            .as_ref()
            .map(|at| at.elapsed() < max_age)
            .unwrap_or(false)
    }

    /// Record that we just successfully fetched a complete OAuth identity.
    /// Called from `cached_claude_profile()` whenever a fresh fetch returns
    /// a fully populated profile, so every code path that re-warms the
    /// profile cache contributes to the throttle window.
    pub(crate) fn record_complete_identity_fetch(&self) {
        *self.last_complete_identity_fetch_at.lock() = Some(Instant::now());
    }

    /// The most recent classifier output that was something other than
    /// `Unknown`. Used by the pricing gate to keep applying real thresholds
    /// when a transient OAuth-profile fetch returns sparse fields and the
    /// live classifier returns Unknown.
    pub fn last_known_good_plan_tier(&self) -> Option<crate::models::ClaudePlanTier> {
        self.last_known_good_plan
            .lock()
            .as_ref()
            .map(|p| p.plan_tier.clone())
    }

    /// Persist a classifier result if it carries real signal. Unknown is
    /// silently ignored — it's "we don't know yet", never an authoritative
    /// downgrade.
    pub fn record_known_good_plan_tier(&self, tier: &crate::models::ClaudePlanTier) {
        if matches!(tier, crate::models::ClaudePlanTier::Unknown) {
            return;
        }
        let entry = LastKnownGoodPlan {
            plan_tier: tier.clone(),
            recorded_at: Utc::now(),
        };
        {
            let mut cache = self.last_known_good_plan.lock();
            if let Some(existing) = cache.as_ref() {
                // Same tier as before — skip the disk write to avoid touching
                // the file on every classification refresh.
                if matches!(
                    (&existing.plan_tier, tier),
                    (
                        crate::models::ClaudePlanTier::Free,
                        crate::models::ClaudePlanTier::Free
                    ) | (
                        crate::models::ClaudePlanTier::Pro,
                        crate::models::ClaudePlanTier::Pro
                    ) | (
                        crate::models::ClaudePlanTier::Max5x,
                        crate::models::ClaudePlanTier::Max5x
                    ) | (
                        crate::models::ClaudePlanTier::Max20x,
                        crate::models::ClaudePlanTier::Max20x
                    )
                ) {
                    return;
                }
            }
            *cache = Some(entry.clone());
        }
        persist_last_known_good_plan(&self.last_known_good_plan_path, &entry);
    }
}
