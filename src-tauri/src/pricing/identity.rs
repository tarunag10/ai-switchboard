use super::*;

/// Best-effort: record the user's accepted terms version on the server's
/// device-keyed trial identity. Called right after local acceptance so the
/// server learns immediately; the value also rides along on every subsequent
/// `grace/start` via `IdentityPayload::for_state`. Silent on failure — offline
/// is fine, the next identity push will carry it.
pub fn push_terms_acceptance(state: &AppState, version: u32) {
    if local_mode::enabled() {
        return;
    }

    let mut identity = IdentityPayload::for_state(state);
    identity.accepted_terms_version = Some(version);
    let _ = fetch_grace_start(&identity);
}

/// Stable comparison key for an `IdentityPayload`'s Claude fields. Used to
/// skip redundant `desktop/grace/start` posts when the bearer-triggered
/// worker fires for an account whose fingerprint has not changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityFingerprint {
    pub(crate) claude_account_uuid: Option<String>,
    pub(crate) claude_email: Option<String>,
    pub(crate) claude_plan_tier: Option<ClaudePlanTier>,
    pub(crate) claude_organization_type: Option<String>,
    pub(crate) claude_rate_limit_tier: Option<String>,
    pub(crate) claude_billing_type: Option<String>,
    // Codex plan/account, so an account switch or plan change on the Codex side
    // also forces a fresh `desktop/grace/start` even when Claude is unchanged.
    pub(crate) codex_account_uuid: Option<String>,
    pub(crate) codex_plan_tier: Option<CodexPlanTier>,
}

impl IdentityFingerprint {
    pub(crate) fn from_payload(p: &IdentityPayload) -> Self {
        Self {
            claude_account_uuid: p.claude_account_uuid.clone(),
            claude_email: p.claude_email.clone(),
            claude_plan_tier: p.claude_plan_tier.clone(),
            claude_organization_type: p.claude_organization_type.clone(),
            claude_rate_limit_tier: p.claude_rate_limit_tier.clone(),
            claude_billing_type: p.claude_billing_type.clone(),
            codex_account_uuid: p.codex_account_uuid.clone(),
            codex_plan_tier: p.codex_plan_tier,
        }
    }

    /// True when there is nothing meaningful to report — no UUID and no real
    /// plan tier on either side. This is the bearer-not-yet-captured shape.
    /// Codex-only users (ChatGPT seat, no Claude) still report via the codex
    /// signal, so we don't gate solely on Claude.
    pub(crate) fn is_empty(&self) -> bool {
        self.claude_account_uuid.is_none()
            && matches!(self.claude_plan_tier, None | Some(ClaudePlanTier::Unknown))
            && self.codex_account_uuid.is_none()
            && matches!(self.codex_plan_tier, None | Some(CodexPlanTier::Unknown))
    }
}

/// True when a Claude profile carries every identity field we want headroom-web
/// to record: account UUID, email, and a classified plan tier (i.e. Anthropic's
/// OAuth profile fetch returned a populated payload, not a sparse one).
pub fn is_identity_complete(profile: &ClaudeAccountProfile) -> bool {
    profile.account_uuid.is_some()
        && profile.email.is_some()
        && !matches!(profile.plan_tier, ClaudePlanTier::Unknown)
}

/// Warm the cached Claude profile and, if it carries new identity fields,
/// push the populated `IdentityPayload` to `desktop/grace/start`.
///
/// Invoked by the bearer-pusher worker thread whenever the intercept proxy
/// captures a fresh bearer. The OAuth-profile fetch is throttled to once
/// per 24 h once we already know who the user is, so the per-hour bearer
/// rotations don't translate into per-hour calls to Anthropic's
/// `/api/oauth/profile`.
///
/// Throttle does NOT short-circuit the function: we still consult
/// `cached_claude_profile()` (which may have been refreshed by the pricing
/// UI) and push whatever fingerprint it yields if it differs from what we
/// last sent to headroom-web. That way an account switch picked up by
/// another path still propagates without waiting for the 24 h window to
/// expire.
///
/// Idempotent: if the resulting fingerprint matches the last successful
/// push in this session, this is a no-op. On HTTP failure the fingerprint
/// is not recorded, so the next bearer change retries.
pub fn warm_and_push_identity(state: &AppState) {
    const COMPLETE_FETCH_THROTTLE: std::time::Duration =
        std::time::Duration::from_secs(24 * 60 * 60);

    // When the throttle is active we skip the explicit cache warm — but we
    // still read whatever's currently cached and let the fingerprint memo
    // decide whether anything is worth pushing. `IdentityPayload::for_state`
    // calls `cached_claude_profile()`, which itself respects the 5-min TTL
    // and will only round-trip to Anthropic on a true cache miss.
    let throttled = state.complete_identity_fetched_within(COMPLETE_FETCH_THROTTLE);
    if !throttled {
        // Force-warm. Cheap when the bearer slot is empty (short-circuits
        // inside `detect_claude_profile_uncached`).
        let _ = state.cached_claude_profile();
    }

    let identity = IdentityPayload::for_state(state);
    let fp = IdentityFingerprint::from_payload(&identity);

    if fp.is_empty() {
        return;
    }

    if state.identity_fingerprint_already_pushed(&fp) {
        return;
    }

    // Fingerprint differs from last push but throttle is active: another
    // path (pricing UI poll, sign-in) must have refreshed the cache with
    // new identity fields. Push them now even though the worker would
    // otherwise have skipped the OAuth fetch — this is the account-switch
    // path.
    match fetch_grace_start(&identity) {
        Ok(_) => state.record_pushed_identity_fingerprint(fp),
        Err(_) => {
            // Silent — matches `reconcile_local_state_with_server`'s
            // pattern. `fetch_grace_start` failures are typically transient
            // (offline, captive portal, headroom-web blip) and the next
            // bearer change will retry. Sentry-capturing per failure would
            // pin every offline session.
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GraceResponse {
    pub(crate) first_seen_at: DateTime<Utc>,
    #[allow(dead_code)]
    pub(crate) grace_ends_at: Option<DateTime<Utc>>,
    #[allow(dead_code)]
    pub(crate) trial_started_at: Option<DateTime<Utc>>,
    #[allow(dead_code)]
    pub(crate) trial_ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub(crate) struct ClaudeOauthProfile {
    pub(crate) account: ClaudeOauthProfileAccount,
    pub(crate) organization: Option<ClaudeOauthProfileOrganization>,
}

#[derive(Debug, Clone)]
pub(crate) struct ClaudeOauthProfileAccount {
    pub(crate) uuid: Option<String>,
    pub(crate) email: Option<String>,
    pub(crate) display_name: Option<String>,
    pub(crate) created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub(crate) struct ClaudeOauthProfileOrganization {
    pub(crate) uuid: Option<String>,
    pub(crate) billing_type: Option<String>,
    pub(crate) subscription_created_at: Option<DateTime<Utc>>,
    pub(crate) has_extra_usage_enabled: bool,
    /// e.g. "claude_pro", "claude_max", "claude_enterprise"
    pub(crate) organization_type: Option<String>,
    /// e.g. "default_claude_ai", "claude_max_5x", "claude_max_20x",
    /// "default_claude_max_x5", "default_claude_max_x20" (Anthropic ships both
    /// the `_5x`/`_20x` and `_x5`/`_x20` orderings in the wild)
    pub(crate) rate_limit_tier: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoteAccountEnvelope {
    pub(crate) account: RemoteAccountResponse,
    #[serde(default)]
    pub(crate) active_percent_off: i64,
    #[serde(default)]
    pub(crate) pricing_ladder: Option<PricingLadderPayload>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoteAccountResponse {
    pub(crate) email: String,
    pub(crate) trial_started_at: Option<DateTime<Utc>>,
    pub(crate) trial_ends_at: Option<DateTime<Utc>>,
    pub(crate) trial_active: bool,
    pub(crate) subscription_active: bool,
    pub(crate) subscription_tier: Option<HeadroomSubscriptionTier>,
    #[serde(default)]
    pub(crate) subscription_started_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub(crate) subscription_renews_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub(crate) subscription_amount_cents: Option<i64>,
    #[serde(default)]
    pub(crate) subscription_billing_period: Option<String>,
    #[serde(default)]
    pub(crate) subscription_discount_duration: Option<String>,
    #[serde(default)]
    pub(crate) subscription_discount_duration_in_months: Option<i64>,
    #[serde(default)]
    pub(crate) subscription_cancel_at_period_end: bool,
    #[serde(default)]
    pub(crate) subscription_ends_at: Option<DateTime<Utc>>,
    pub(crate) invite_code: Option<String>,
    pub(crate) accepted_invites_count: usize,
    pub(crate) invite_bonus_percent: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VerifyCodeResponse {
    pub(crate) session_token: String,
    pub(crate) account: RemoteAccountResponse,
    #[serde(default)]
    pub(crate) active_percent_off: i64,
    #[serde(default)]
    pub(crate) pricing_ladder: Option<PricingLadderPayload>,
}

/// The `pricingLadder` object headroom-web nests in account/config payloads.
/// Only the cohorts are consumed on the desktop; the active percent rides at
/// the envelope top level (`active_percent_off`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PricingLadderPayload {
    #[serde(default)]
    pub(crate) cohorts: Vec<PricingCohort>,
}

/// Founder-pricing promo resolved from whichever payload the desktop fetched
/// (authenticated envelope or public config). `launch_discount_active` is just
/// `active_percent_off > 0`.
#[derive(Debug, Clone, Default)]
pub(crate) struct PricingPromo {
    pub(crate) active_percent_off: i64,
    pub(crate) cohorts: Vec<PricingCohort>,
}

pub(crate) fn build_promo(
    active_percent_off: i64,
    ladder: &Option<PricingLadderPayload>,
) -> PricingPromo {
    PricingPromo {
        active_percent_off,
        cohorts: ladder
            .as_ref()
            .map(|l| l.cohorts.clone())
            .unwrap_or_default(),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RequestCodeResponse {
    pub(crate) email: String,
    pub(crate) expires_in_seconds: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RequestCodePayload<'a> {
    pub(crate) email: &'a str,
    #[serde(flatten)]
    pub(crate) identity: IdentityPayload,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VerifyCodePayload<'a> {
    pub(crate) email: &'a str,
    pub(crate) code: &'a str,
    pub(crate) invite_code: Option<&'a str>,
    #[serde(flatten)]
    pub(crate) identity: IdentityPayload,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CheckoutSessionPayload {
    pub(crate) subscription_tier: HeadroomSubscriptionTier,
    pub(crate) billing_period: BillingPeriod,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CheckoutSessionResponse {
    pub(crate) url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct BillingPortalResponse {
    pub(crate) url: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiErrorResponse {
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) enum RemoteAccountSyncError {
    Unauthorized,
    Other,
}

pub fn get_pricing_status(state: &AppState) -> Result<HeadroomPricingStatus, String> {
    let mut status = free_local_pricing_status(state);
    status.codex = fetch_codex_usage(state, None);
    Ok(status)
}

pub(crate) fn free_local_pricing_status(state: &AppState) -> HeadroomPricingStatus {
    let now = Utc::now();
    HeadroomPricingStatus {
        authenticated: false,
        local_grace_started_at: now,
        local_grace_ends_at: now,
        local_grace_active: true,
        account_sync_error: None,
        needs_authentication: false,
        optimization_allowed: true,
        should_nudge: false,
        nudge_level: 0,
        gate_reason: None,
        gate_message: "AI Switchboard is free. No account or subscription is required.".into(),
        nudge_threshold_percent: None,
        effective_nudge_thresholds_percent: None,
        disable_threshold_percent: None,
        effective_disable_threshold_percent: None,
        recommended_subscription_tier: None,
        tier_mismatch: None,
        claude: detect_claude_profile(state),
        codex: None,
        account: None,
        launch_discount_active: false,
        active_percent_off: 0,
        pricing_cohorts: Vec::new(),
    }
}

/// Weekly (secondary-window) utilization (%) at which the Codex gate pauses
/// optimization on a free Headroom account. Mirrors the Claude paid-plan
/// disable threshold so both gates stay in lockstep.
pub(crate) const CODEX_WEEKLY_DISABLE_THRESHOLD_PCT: f64 = 50.0;

/// Build the Codex subscription usage + gate from the latest rate-limit snapshot
/// the intercept proxy captured off live Codex traffic (`AppState::codex_rate_limits`,
/// populated by `proxy_intercept::parse_codex_rate_limit_headers`). Returns
/// `None` when the Codex connector is disabled or no snapshot has been captured
/// yet (no Codex response has flowed through the proxy).
///
/// `account` is the Headroom account state: the gate only nudges/pauses for free
/// accounts (no active subscription, no active trial), exactly like the Claude
/// paid-plan gate. The plan tier behind the recommendation comes from the Codex
/// OAuth JWT (`AppState::codex_plan_tier`).
pub(crate) fn fetch_codex_usage(
    state: &AppState,
    account: Option<&HeadroomAccountProfile>,
) -> Option<CodexUsage> {
    if !crate::client_adapters::is_codex_enabled() {
        return None;
    }
    let snapshot = state.codex_rate_limits.lock().clone()?;
    let plan_tier = state.codex_plan_tier();
    let gate_enabled = account
        .map(|a| !a.subscription_active && !a.trial_active)
        .unwrap_or(false);
    Some(codex_usage_from_snapshot(snapshot, plan_tier, gate_enabled))
}

/// Derive the display-facing `CodexUsage` (gate state + copy) from a captured
/// snapshot. When `gate_enabled` is false (active subscription/trial, or no
/// account), optimization stays allowed and no nudge fires — usage is shown for
/// reference only.
pub(crate) fn codex_usage_from_snapshot(
    snapshot: CodexRateLimitSnapshot,
    plan_tier: CodexPlanTier,
    gate_enabled: bool,
) -> CodexUsage {
    let recommended_subscription_tier =
        Some(headroom_tier_for_codex_plan(&plan_tier).unwrap_or(HeadroomSubscriptionTier::Pro));
    let weekly_used_percent = snapshot.secondary.as_ref().map(|w| w.used_percent);

    let gate = codex_plan_gate(weekly_used_percent, gate_enabled);

    CodexUsage {
        limit_name: snapshot.limit_name,
        primary: snapshot.primary,
        secondary: snapshot.secondary,
        credits_balance: snapshot.credits_balance,
        credits_unlimited: snapshot.credits_unlimited,
        optimization_allowed: gate.optimization_allowed,
        should_nudge: gate.should_nudge,
        nudge_level: gate.nudge_level,
        gate_reason: gate.gate_reason,
        recommended_subscription_tier,
        weekly_used_percent,
        gate_message: gate.gate_message,
    }
}

pub(crate) struct CodexGate {
    pub(crate) optimization_allowed: bool,
    pub(crate) should_nudge: bool,
    pub(crate) nudge_level: u8,
    pub(crate) gate_reason: Option<PricingGateReason>,
    pub(crate) gate_message: String,
}
