use super::*;

/// Test-only seam: `get_billing_portal_url` against a parameterized base URL.
pub(crate) fn get_billing_portal_url_with_base_url(
    base_url: &str,
    target: Option<&str>,
) -> Result<String, String> {
    reject_remote_services_in_local_only()?;
    let token = read_session_token()?
        .ok_or_else(|| "Sign in to Headroom before accessing billing.".to_string())?;
    let mut request = http_client()?
        .get(join_url(base_url, "desktop/billing_portal"))
        .header("Authorization", format!("Bearer {token}"));
    if let Some(target_value) = target {
        request = request.query(&[("target", target_value)]);
    }
    let response = request
        .send()
        .map_err(|err| format!("Could not reach billing portal: {err}"))?;

    if response.status().as_u16() == 401 {
        clear_session_token()?;
        return Err("Your Headroom session expired. Sign in again.".into());
    }

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let api_error = response
            .json::<ApiErrorResponse>()
            .ok()
            .and_then(|body| body.error)
            .filter(|value| !value.trim().is_empty());
        return Err(api_error
            .unwrap_or_else(|| format!("Could not open billing portal (status {status}).")));
    }

    response
        .json::<BillingPortalResponse>()
        .map_err(|err| format!("Could not parse billing portal response: {err}"))
        .and_then(|body| validate_payment_redirect_url(&body.url, &["billing.polar.sh"]))
}

pub(crate) fn validate_payment_redirect_url(
    raw: &str,
    allowed_hosts: &[&str],
) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Payment redirect URL is empty.".to_string());
    }
    if trimmed.contains('\n') || trimmed.contains('\r') {
        return Err("Payment redirect URL cannot contain line breaks.".to_string());
    }
    let parsed =
        reqwest::Url::parse(trimmed).map_err(|_| "Payment redirect URL is invalid.".to_string())?;
    if parsed.scheme() != "https" {
        return Err("Payment redirect URL must use HTTPS.".to_string());
    }
    if parsed.username() != "" || parsed.password().is_some() {
        return Err("Payment redirect URL cannot include embedded credentials.".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "Payment redirect URL must include a host.".to_string())?;
    if !allowed_hosts.contains(&host) {
        return Err("Payment redirect host is not allowed.".to_string());
    }
    Ok(trimmed.to_string())
}

pub(crate) fn reject_remote_services_in_local_only() -> Result<(), String> {
    if local_mode::enabled() {
        Err(LOCAL_ONLY_REMOTE_SERVICES_ERROR.to_string())
    } else {
        Ok(())
    }
}

pub fn fetch_claude_usage(state: &AppState) -> Result<ClaudeUsage, String> {
    let access_token = state.current_bearer_token().ok_or_else(|| {
        "No Claude AI token captured yet — make sure Claude Code is running and authenticated via Claude AI (not an API key), then try again after the first request passes through the proxy.".to_string()
    })?;

    let resp = http_client()?
        .get("https://api.anthropic.com/api/oauth/usage")
        .header("Authorization", format!("Bearer {access_token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("Content-Type", "application/json")
        .send()
        .map_err(|e| format!("Request failed: {e}"))?;

    let body: serde_json::Value = resp
        .json()
        .map_err(|e| format!("Failed to parse response: {e}"))?;

    parse_claude_usage_response(&body)
}

/// Pure parser for the Anthropic OAuth usage endpoint response. Extracted so
/// schema-drift tests don't need a live HTTP server.
pub(crate) fn parse_claude_usage_response(body: &serde_json::Value) -> Result<ClaudeUsage, String> {
    use chrono::DateTime;

    if let Some(err) = body.get("error") {
        return Err(format!(
            "API error: {}",
            err["message"].as_str().unwrap_or("unknown")
        ));
    }

    let parse_window = |v: &serde_json::Value| -> Option<ClaudeUsageWindow> {
        let utilization = v.get("utilization")?.as_f64()?;
        let resets_at_str = v.get("resets_at")?.as_str()?;
        let resets_at = DateTime::parse_from_rfc3339(resets_at_str).ok()?.to_utc();
        Some(ClaudeUsageWindow {
            utilization,
            resets_at,
        })
    };

    let five_hour = body.get("five_hour").and_then(parse_window);
    let seven_day = body.get("seven_day").and_then(parse_window);

    let extra_usage = body.get("extra_usage").and_then(|e| {
        Some(crate::models::ClaudeExtraUsage {
            is_enabled: e.get("is_enabled")?.as_bool()?,
            monthly_limit: e.get("monthly_limit").and_then(|v| v.as_f64()),
            used_credits: e.get("used_credits").and_then(|v| v.as_f64()),
            utilization: e.get("utilization").and_then(|v| v.as_f64()),
        })
    });

    Ok(ClaudeUsage {
        five_hour,
        seven_day,
        extra_usage,
    })
}

pub(crate) fn evaluate_pricing_status_with_mismatch(
    authenticated: bool,
    local_grace_started_at: DateTime<Utc>,
    local_grace_ends_at: DateTime<Utc>,
    local_grace_active: bool,
    account_sync_error: Option<String>,
    account: Option<HeadroomAccountProfile>,
    claude: ClaudeAccountProfile,
    promo: PricingPromo,
    last_known_good_plan_tier: Option<ClaudePlanTier>,
    tier_mismatch: Option<TierMismatch>,
) -> HeadroomPricingStatus {
    #[cfg(debug_assertions)]
    let local_grace_active = if INDEFINITE_TRIAL {
        true
    } else {
        local_grace_active
    };
    let needs_authentication = !authenticated && !local_grace_active;
    let mut optimization_allowed = true;
    let mut should_nudge = false;
    let mut nudge_level: u8 = 0;
    let mut gate_reason = None;
    let gate_message: String;
    let mut nudge_threshold_percent = None;
    let mut effective_nudge_thresholds_percent: Option<Vec<f64>> = None;
    let mut disable_threshold_percent = None;
    let mut effective_disable_threshold_percent = None;
    let mut recommended_subscription_tier = None;

    if needs_authentication {
        optimization_allowed = false;
        gate_reason = Some(PricingGateReason::SignInRequired);
        gate_message =
            "Create a Headroom account to unlock your 7-day trial and keep optimization enabled."
                .into();
    } else if let Some(account) = account.as_ref() {
        if account.subscription_active {
            if tier_mismatch.as_ref().is_some_and(|m| m.clamped) {
                let gate = paid_plan_gate(
                    &claude.plan_tier,
                    claude.weekly_utilization_pct,
                    account.invite_bonus_percent,
                );
                optimization_allowed = gate.optimization_allowed;
                should_nudge = gate.should_nudge;
                nudge_level = gate.nudge_level;
                gate_reason = gate.gate_reason;
                nudge_threshold_percent = gate.nudge_threshold_percent;
                effective_nudge_thresholds_percent = gate.effective_nudge_thresholds_percent;
                disable_threshold_percent = gate.disable_threshold_percent;
                effective_disable_threshold_percent = gate.effective_disable_threshold_percent;
                recommended_subscription_tier = gate.recommended_subscription_tier;
                gate_message = gate.gate_message;
            } else {
                recommended_subscription_tier = tier_mismatch.as_ref().map(|m| m.recommended_tier);
                gate_message =
                    "Headroom subscription active. Optimization stays fully enabled.".into();
            }
        } else if account.trial_active {
            gate_message = "Your Headroom trial is active with unlimited optimization.".into();
        } else {
            match claude.plan_tier {
                ClaudePlanTier::Free => {
                    gate_message =
                        "Claude Free accounts can keep using Headroom without weekly usage gating."
                            .into();
                }
                ClaudePlanTier::Unknown => {
                    // Live classifier returned Unknown — Anthropic's OAuth
                    // profile came back sparse. Free usage requires a live
                    // Free signal; cached Free is not enough to grant it
                    // post-trial. Fall back to cached paid tier when present,
                    // otherwise Max x20 — these are paying org customers we
                    // couldn't decode, so apply top-plan thresholds.
                    let effective_tier = match last_known_good_plan_tier.as_ref() {
                        Some(tier) if !matches!(tier, ClaudePlanTier::Free) => tier.clone(),
                        _ => ClaudePlanTier::Max20x,
                    };
                    let gate = paid_plan_gate(
                        &effective_tier,
                        claude.weekly_utilization_pct,
                        account.invite_bonus_percent,
                    );
                    optimization_allowed = gate.optimization_allowed;
                    should_nudge = gate.should_nudge;
                    nudge_level = gate.nudge_level;
                    gate_reason = gate.gate_reason;
                    nudge_threshold_percent = gate.nudge_threshold_percent;
                    effective_nudge_thresholds_percent = gate.effective_nudge_thresholds_percent;
                    disable_threshold_percent = gate.disable_threshold_percent;
                    effective_disable_threshold_percent = gate.effective_disable_threshold_percent;
                    recommended_subscription_tier = gate.recommended_subscription_tier;
                    gate_message = format!(
                        "We couldn't refresh your Claude plan from Anthropic right now, so we're applying {} thresholds until the next sync. {}",
                        plan_tier_display(&effective_tier),
                        gate.gate_message
                    );
                }
                _ => {
                    let gate = paid_plan_gate(
                        &claude.plan_tier,
                        claude.weekly_utilization_pct,
                        account.invite_bonus_percent,
                    );
                    optimization_allowed = gate.optimization_allowed;
                    should_nudge = gate.should_nudge;
                    nudge_level = gate.nudge_level;
                    gate_reason = gate.gate_reason;
                    nudge_threshold_percent = gate.nudge_threshold_percent;
                    effective_nudge_thresholds_percent = gate.effective_nudge_thresholds_percent;
                    disable_threshold_percent = gate.disable_threshold_percent;
                    effective_disable_threshold_percent = gate.effective_disable_threshold_percent;
                    recommended_subscription_tier = gate.recommended_subscription_tier;
                    gate_message = gate.gate_message;
                }
            }
        }
    } else if authenticated {
        gate_message =
            "Headroom account connected, but pricing status could not be synced right now. Optimization stays enabled for now."
                .into();
    } else {
        gate_message =
            "Headroom is active during your first 72 hours. Create an account to unlock the 7-day trial before this grace period ends."
                .into();
    }

    HeadroomPricingStatus {
        authenticated,
        local_grace_started_at,
        local_grace_ends_at,
        local_grace_active,
        account_sync_error,
        needs_authentication,
        optimization_allowed,
        should_nudge,
        nudge_level,
        gate_reason,
        gate_message,
        nudge_threshold_percent,
        effective_nudge_thresholds_percent,
        disable_threshold_percent,
        effective_disable_threshold_percent,
        recommended_subscription_tier,
        tier_mismatch,
        claude,
        codex: None,
        account,
        launch_discount_active: promo.active_percent_off > 0,
        active_percent_off: promo.active_percent_off,
        pricing_cohorts: promo.cohorts,
    }
}

/// Pure comparison: returns `(paid_tier, recommended_tier)` when an active
/// subscriber's paid tier is below the tier their confidently-detected Claude
/// plan implies. Uses the live `claude.plan_tier` only — `Unknown`/`Free`
/// (and any cached fallback) yield no recommended tier, so no mismatch fires.
pub(crate) fn detect_tier_mismatch(
    account: &HeadroomAccountProfile,
    claude: &ClaudeAccountProfile,
    codex_plan: Option<CodexPlanTier>,
) -> Option<(
    HeadroomSubscriptionTier,
    HeadroomSubscriptionTier,
    TierRecommendationSource,
)> {
    if !account.subscription_active {
        return None;
    }
    let paid = account.subscription_tier?;
    // Take the higher-ranked of the Claude- and Codex-implied tiers so a user
    // who routes both is recommended the plan that covers their bigger account.
    let claude_rec = headroom_tier_for_claude_plan(&claude.plan_tier);
    let codex_rec = codex_plan.and_then(|plan| headroom_tier_for_codex_plan(&plan));
    let (recommended, source) = match (claude_rec, codex_rec) {
        (Some(c), Some(x)) if c.rank() > x.rank() => (c, TierRecommendationSource::Claude),
        (Some(c), Some(x)) if x.rank() > c.rank() => (x, TierRecommendationSource::Codex),
        (Some(c), Some(_)) => (c, TierRecommendationSource::Both),
        (Some(c), None) => (c, TierRecommendationSource::Claude),
        (None, Some(x)) => (x, TierRecommendationSource::Codex),
        (None, None) => return None,
    };
    (recommended.rank() > paid.rank()).then_some((paid, recommended, source))
}

/// Detects the mismatch and manages the persisted grace clock. Sets
/// `mismatch_since` on first detection, clears it once resolved, and reports
/// `clamped` after the grace window elapses.
pub(crate) fn resolve_tier_mismatch(
    account: Option<&HeadroomAccountProfile>,
    claude: &ClaudeAccountProfile,
    codex_plan: Option<CodexPlanTier>,
) -> Option<TierMismatch> {
    let (paid_tier, recommended_tier, recommended_source) =
        match account.and_then(|a| detect_tier_mismatch(a, claude, codex_plan)) {
            Some(triple) => triple,
            None => {
                if let Ok(mut local) = load_or_initialize_local_state() {
                    if local.mismatch_since.is_some() {
                        local.mismatch_since = None;
                        let _ = write_local_state(&local);
                    }
                }
                return None;
            }
        };

    let mut local = load_or_initialize_local_state().ok()?;
    let since = match local.mismatch_since {
        Some(since) => since,
        None => {
            let now = Utc::now();
            local.mismatch_since = Some(now);
            let _ = write_local_state(&local);
            now
        }
    };

    let grace_ends_at = since + Duration::days(TIER_MISMATCH_GRACE_DAYS);
    Some(TierMismatch {
        paid_tier,
        recommended_tier,
        recommended_source,
        grace_ends_at,
        clamped: Utc::now() > grace_ends_at,
    })
}

pub(crate) struct PaidPlanGate {
    pub(crate) optimization_allowed: bool,
    pub(crate) should_nudge: bool,
    pub(crate) nudge_level: u8,
    pub(crate) gate_reason: Option<PricingGateReason>,
    pub(crate) gate_message: String,
    pub(crate) nudge_threshold_percent: Option<f64>,
    pub(crate) effective_nudge_thresholds_percent: Option<Vec<f64>>,
    pub(crate) disable_threshold_percent: Option<f64>,
    pub(crate) effective_disable_threshold_percent: Option<f64>,
    pub(crate) recommended_subscription_tier: Option<HeadroomSubscriptionTier>,
}
