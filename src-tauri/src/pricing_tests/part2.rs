use super::*;

#[test]
fn successful_background_sync_returns_remote_account_profile() {
    let (authenticated, account, error) =
        merge_background_account_sync(Some("session-token"), Ok(sample_remote_account()));

    assert!(authenticated);
    assert!(error.is_none());
    assert_eq!(
        account.as_ref().map(|value| value.email.as_str()),
        Some("user@example.com")
    );
    assert!(matches!(
        account
            .as_ref()
            .and_then(|value| value.subscription_tier.clone()),
        Some(HeadroomSubscriptionTier::Pro)
    ));
}

fn empty_claude_profile(plan_tier: ClaudePlanTier) -> ClaudeAccountProfile {
    ClaudeAccountProfile {
        auth_method: ClaudeAuthMethod::ClaudeAiOauth,
        email: None,
        display_name: None,
        account_uuid: None,
        organization_uuid: None,
        billing_type: None,
        account_created_at: None,
        subscription_created_at: None,
        has_extra_usage_enabled: false,
        plan_tier,
        plan_detection_source: None,
        organization_type: None,
        rate_limit_tier: None,
        weekly_utilization_pct: None,
        five_hour_utilization_pct: None,
        extra_usage_monthly_limit: None,
        profile_fetch_error: None,
    }
}

fn pro_profile_with_weekly(weekly: f64) -> ClaudeAccountProfile {
    let mut p = empty_claude_profile(ClaudePlanTier::Pro);
    p.weekly_utilization_pct = Some(weekly);
    p
}

fn unknown_profile_with_weekly(weekly: f64) -> ClaudeAccountProfile {
    let mut p = empty_claude_profile(ClaudePlanTier::Unknown);
    p.weekly_utilization_pct = Some(weekly);
    p
}

fn max5x_profile_with_weekly(weekly: f64) -> ClaudeAccountProfile {
    let mut p = empty_claude_profile(ClaudePlanTier::Max5x);
    p.weekly_utilization_pct = Some(weekly);
    p
}

fn trial_account() -> HeadroomAccountProfile {
    HeadroomAccountProfile {
        email: "user@example.com".into(),
        trial_started_at: Some(Utc::now()),
        trial_ends_at: Some(Utc::now()),
        trial_active: true,
        subscription_active: false,
        subscription_tier: None,
        subscription_started_at: None,
        subscription_renews_at: None,
        subscription_amount_cents: None,
        subscription_billing_period: None,
        subscription_discount_duration: None,
        subscription_discount_duration_in_months: None,
        subscription_cancel_at_period_end: false,
        subscription_ends_at: None,
        invite_code: None,
        accepted_invites_count: 0,
        invite_bonus_percent: 0.0,
    }
}

fn expired_account(invite_bonus: f64) -> HeadroomAccountProfile {
    HeadroomAccountProfile {
        email: "user@example.com".into(),
        trial_started_at: None,
        trial_ends_at: None,
        trial_active: false,
        subscription_active: false,
        subscription_tier: None,
        subscription_started_at: None,
        subscription_renews_at: None,
        subscription_amount_cents: None,
        subscription_billing_period: None,
        subscription_discount_duration: None,
        subscription_discount_duration_in_months: None,
        subscription_cancel_at_period_end: false,
        subscription_ends_at: None,
        invite_code: None,
        accepted_invites_count: 0,
        invite_bonus_percent: invite_bonus,
    }
}

fn grace() -> (DateTime<Utc>, DateTime<Utc>) {
    let now = Utc::now();
    (now, now + chrono::Duration::hours(72))
}

#[test]
fn trial_active_allows_optimization_without_weekly_gating() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        true,
        None,
        Some(trial_account()),
        pro_profile_with_weekly(95.0),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert!(!status.should_nudge);
    assert!(status.gate_reason.is_none());
}

#[test]
fn active_subscription_allows_optimization_even_over_limit() {
    let (start, end) = grace();
    let mut account = trial_account();
    account.trial_active = false;
    account.subscription_active = true;
    account.subscription_tier = Some(HeadroomSubscriptionTier::Pro);
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        true,
        None,
        Some(account),
        pro_profile_with_weekly(99.0),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert!(status.gate_reason.is_none());
}

#[test]
fn free_tier_is_never_gated_by_weekly_usage() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        empty_claude_profile(ClaudePlanTier::Free),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert!(!status.should_nudge);
    assert!(status.nudge_threshold_percent.is_none());
}

#[test]
fn unknown_tier_without_cache_falls_back_to_max20x_thresholds() {
    // No last-known-good cache, no weekly usage signal — fallback applies
    // Max x20 thresholds but the user keeps optimization on (no gating yet).
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        empty_claude_profile(ClaudePlanTier::Unknown),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert!(!status.should_nudge);
    // Max x20 pricing policy is exposed even though classifier returned Unknown.
    assert_eq!(status.disable_threshold_percent, Some(25.0));
    assert!(status.gate_message.contains("Max x20"));
}

#[test]
fn unknown_tier_without_cache_gates_at_pro_disable_threshold() {
    // Same fallback, but weekly usage is already over Pro's 50% disable
    // threshold — the user MUST be paused, not given a free pass.
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        unknown_profile_with_weekly(60.0),
        false,
        None,
    );
    assert!(!status.optimization_allowed);
    assert!(matches!(
        status.gate_reason,
        Some(PricingGateReason::WeeklyUsageLimitReached)
    ));
}

#[test]
fn unknown_tier_with_cached_max5x_uses_max5x_thresholds() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        unknown_profile_with_weekly(60.0),
        false,
        Some(ClaudePlanTier::Max5x),
    );
    assert!(!status.optimization_allowed);
    assert!(matches!(
        status.gate_reason,
        Some(PricingGateReason::WeeklyUsageLimitReached)
    ));
    assert!(matches!(
        status.recommended_subscription_tier,
        Some(HeadroomSubscriptionTier::Max5x)
    ));
}

#[test]
fn max5x_gates_at_25_percent() {
    // Max tiers pause at 25% (vs Pro's 50%). 30% must pause.
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        max5x_profile_with_weekly(30.0),
        false,
        None,
    );
    assert!(!status.optimization_allowed);
    assert!(matches!(
        status.gate_reason,
        Some(PricingGateReason::WeeklyUsageLimitReached)
    ));
    assert_eq!(status.disable_threshold_percent, Some(25.0));
}

#[test]
fn max5x_below_25_percent_nudges_instead_of_pausing() {
    // 18% is under the 25% cutoff but over the 15% nudge level — the user
    // keeps optimization but gets warned.
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        max5x_profile_with_weekly(18.0),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert!(status.should_nudge);
    assert_eq!(status.nudge_threshold_percent, Some(10.0));
}

#[test]
fn unknown_tier_with_cached_pro_below_threshold_nudges_at_pro_levels() {
    // Pro nudges at 25% — confirm fallback applies the nudge, not silence.
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        unknown_profile_with_weekly(30.0),
        false,
        Some(ClaudePlanTier::Pro),
    );
    assert!(status.optimization_allowed);
    assert!(status.should_nudge);
    assert_eq!(status.nudge_threshold_percent, Some(25.0));
}

#[test]
fn live_pro_classification_ignores_cached_free() {
    // Cache says Free (a stale prior signal); classifier now says Pro.
    // Live wins — Pro thresholds apply.
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        pro_profile_with_weekly(50.0),
        false,
        Some(ClaudePlanTier::Free),
    );
    assert!(!status.optimization_allowed);
    assert!(matches!(
        status.gate_reason,
        Some(PricingGateReason::WeeklyUsageLimitReached)
    ));
}

#[test]
fn unknown_tier_with_cached_free_falls_back_to_max20x_not_free() {
    // Free usage is granted only when the live classifier currently
    // returns Free. A cached known-good Free is stale and must not
    // re-open the no-gating path once the live signal goes Unknown.
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        unknown_profile_with_weekly(60.0),
        false,
        Some(ClaudePlanTier::Free),
    );
    assert!(!status.optimization_allowed);
    assert!(matches!(
        status.gate_reason,
        Some(PricingGateReason::WeeklyUsageLimitReached)
    ));
    assert_eq!(status.disable_threshold_percent, Some(25.0));
    assert!(status.gate_message.contains("Max x20"));
}

#[test]
fn unknown_tier_gate_message_names_fallback_tier() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        empty_claude_profile(ClaudePlanTier::Unknown),
        false,
        Some(ClaudePlanTier::Max20x),
    );
    assert!(status.gate_message.contains("Max x20"));
}

#[test]
fn pro_below_nudge_threshold_stays_silent() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        pro_profile_with_weekly(20.0),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert!(!status.should_nudge);
    assert_eq!(status.nudge_level, 0);
}

#[test]
fn pro_at_first_nudge_threshold_fires_level_one() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        pro_profile_with_weekly(25.0),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert!(status.should_nudge);
    assert_eq!(status.nudge_level, 1);
}

#[test]
fn pro_at_second_nudge_threshold_fires_level_two() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        pro_profile_with_weekly(36.0),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert_eq!(status.nudge_level, 2);
}
