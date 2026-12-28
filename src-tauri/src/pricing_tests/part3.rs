use super::*;

#[test]
fn pro_at_third_nudge_threshold_fires_level_three() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        pro_profile_with_weekly(46.0),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert_eq!(status.nudge_level, 3);
    // Each level uses distinct copy.
    assert!(status.gate_message.contains("upgrade"));
}

#[test]
fn invite_bonus_shifts_nudge_thresholds() {
    let (start, end) = grace();
    // Pro nudges = 25/35/45; with +10 bonus -> 35/45/55. Usage 30% should
    // be silent (below shifted level 1) and disable shifts to 60%.
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(10.0)),
        pro_profile_with_weekly(30.0),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert_eq!(status.nudge_level, 0);
    assert_eq!(
        status.effective_nudge_thresholds_percent,
        Some(vec![35.0, 45.0, 55.0])
    );
}

#[test]
fn pro_at_disable_threshold_gates_optimization() {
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
        None,
    );
    assert!(!status.optimization_allowed);
    assert!(matches!(
        status.gate_reason,
        Some(PricingGateReason::WeeklyUsageLimitReached)
    ));
}

#[test]
fn invite_bonus_raises_disable_threshold() {
    let (start, end) = grace();
    // Pro disable=50; with +10 bonus -> 60. Usage=55 should not gate.
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(10.0)),
        pro_profile_with_weekly(55.0),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert!(status.should_nudge);
    assert_eq!(status.effective_disable_threshold_percent, Some(60.0));
}

#[test]
fn invite_bonus_is_capped_at_50_percentage_points() {
    let (start, end) = grace();
    // Even if the backend sent 200, the effective cap is +50 (so 50 + 50 = 100).
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(200.0)),
        pro_profile_with_weekly(0.0),
        false,
        None,
    );
    assert_eq!(status.effective_disable_threshold_percent, Some(100.0));
}

#[test]
fn missing_weekly_usage_keeps_optimization_on_for_paid_tier() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        None,
        Some(expired_account(0.0)),
        empty_claude_profile(ClaudePlanTier::Pro),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert!(!status.should_nudge);
}

#[test]
fn authenticated_without_account_keeps_optimization_on() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        true,
        start,
        end,
        false,
        Some("transient".into()),
        None,
        empty_claude_profile(ClaudePlanTier::Pro),
        false,
        None,
    );
    assert!(status.optimization_allowed);
    assert!(!status.needs_authentication);
}

#[cfg(not(debug_assertions))]
#[test]
fn unauthenticated_without_grace_requires_sign_in() {
    let (start, end) = grace();
    let status = evaluate_pricing_status(
        false,
        start,
        end,
        false,
        None,
        None,
        empty_claude_profile(ClaudePlanTier::Pro),
        false,
        None,
    );
    assert!(status.needs_authentication);
    assert!(!status.optimization_allowed);
    assert!(matches!(
        status.gate_reason,
        Some(PricingGateReason::SignInRequired)
    ));
}

fn oauth_profile(
    rate_limit_tier: Option<&str>,
    organization_type: Option<&str>,
    subscription_created_at: Option<DateTime<Utc>>,
) -> ClaudeOauthProfile {
    ClaudeOauthProfile {
        account: ClaudeOauthProfileAccount {
            uuid: None,
            email: None,
            display_name: None,
            created_at: None,
        },
        organization: Some(ClaudeOauthProfileOrganization {
            uuid: None,
            billing_type: None,
            subscription_created_at,
            has_extra_usage_enabled: false,
            organization_type: organization_type.map(str::to_string),
            rate_limit_tier: rate_limit_tier.map(str::to_string),
        }),
    }
}

#[test]
fn detect_plan_tier_rate_limit_20x_wins() {
    let p = oauth_profile(Some("claude_max_20x"), Some("claude_pro"), Some(Utc::now()));
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Max20x
    ));
}

#[test]
fn detect_plan_tier_rate_limit_5x_wins() {
    let p = oauth_profile(Some("claude_max_5x"), Some("claude_pro"), Some(Utc::now()));
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Max5x
    ));
}

#[test]
fn detect_plan_tier_rate_limit_x5_variant_is_max5x() {
    let p = oauth_profile(
        Some("default_claude_max_x5"),
        Some("default_claude"),
        Some(Utc::now()),
    );
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Max5x
    ));
}

#[test]
fn detect_plan_tier_rate_limit_x20_variant_is_max20x() {
    let p = oauth_profile(
        Some("default_claude_max_x20"),
        Some("default_claude"),
        Some(Utc::now()),
    );
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Max20x
    ));
}

#[test]
fn detect_plan_tier_default_raven_is_max20x() {
    let p = oauth_profile(Some("default_raven"), Some("claude_team"), Some(Utc::now()));
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Max20x
    ));
}

#[test]
fn detect_plan_tier_raven_substring_is_max20x() {
    let p = oauth_profile(
        Some("default_raven_x"),
        Some("claude_team"),
        Some(Utc::now()),
    );
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Max20x
    ));
}

#[test]
fn detect_plan_tier_default_rate_limit_with_claude_max_is_max5x() {
    let p = oauth_profile(
        Some("default_claude_ai"),
        Some("claude_max"),
        Some(Utc::now()),
    );
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Max5x
    ));
}

#[test]
fn detect_plan_tier_default_rate_limit_with_claude_pro_is_pro() {
    let p = oauth_profile(
        Some("default_claude_ai"),
        Some("claude_pro"),
        Some(Utc::now()),
    );
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Pro
    ));
}

#[test]
fn detect_plan_tier_organization_type_claude_free_is_free() {
    let p = oauth_profile(None, Some("claude_free"), Some(Utc::now()));
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Free
    ));
}

#[test]
fn detect_plan_tier_missing_organization_is_free() {
    let p = ClaudeOauthProfile {
        account: ClaudeOauthProfileAccount {
            uuid: None,
            email: None,
            display_name: None,
            created_at: None,
        },
        organization: None,
    };
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Free
    ));
}

#[test]
fn detect_plan_tier_no_subscription_created_at_is_free() {
    let p = oauth_profile(None, None, None);
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Free
    ));
}

#[test]
fn detect_plan_tier_with_subscription_but_no_identifying_fields_is_unknown() {
    let p = oauth_profile(None, None, Some(Utc::now()));
    assert!(matches!(
        detect_plan_tier_from_profile(&p).0,
        ClaudePlanTier::Unknown
    ));
}

#[test]
fn remote_account_clamps_invite_bonus_to_50() {
    let raw = RemoteAccountResponse {
        email: "a@b".into(),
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
        invite_bonus_percent: 999.0,
    };
    assert_eq!(remote_account_to_profile(raw).invite_bonus_percent, 50.0);
}

#[test]
fn remote_account_clamps_negative_invite_bonus_to_zero() {
    let raw = RemoteAccountResponse {
        email: "a@b".into(),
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
        invite_bonus_percent: -10.0,
    };
    assert_eq!(remote_account_to_profile(raw).invite_bonus_percent, 0.0);
}

// ── Anthropic OAuth usage parser ────────────────────────────────────────

#[test]
fn parse_claude_usage_response_decodes_full_payload() {
    let body = serde_json::json!({
        "five_hour": {
            "utilization": 42.5,
            "resets_at": "2026-04-25T15:00:00Z"
        },
        "seven_day": {
            "utilization": 18.75,
            "resets_at": "2026-04-30T00:00:00Z"
        },
        "extra_usage": {
            "is_enabled": true,
            "monthly_limit": 50.0,
            "used_credits": 12.5,
            "utilization": 25.0
        }
    });
    let usage = super::parse_claude_usage_response(&body).expect("parse usage");

    let five = usage.five_hour.expect("five-hour window");
    assert!((five.utilization - 42.5).abs() < f64::EPSILON);

    let seven = usage.seven_day.expect("seven-day window");
    assert!((seven.utilization - 18.75).abs() < f64::EPSILON);

    let extra = usage.extra_usage.expect("extra-usage block");
    assert!(extra.is_enabled);
    assert_eq!(extra.monthly_limit, Some(50.0));
    assert_eq!(extra.used_credits, Some(12.5));
    assert_eq!(extra.utilization, Some(25.0));
}

#[test]
fn parse_claude_usage_response_returns_error_on_api_error_envelope() {
    let body = serde_json::json!({
        "error": { "message": "rate limit exceeded" }
    });
    let err = super::parse_claude_usage_response(&body).expect_err("api error");
    assert!(
        err.contains("rate limit exceeded"),
        "expected rate-limit message, got: {err}"
    );
}

#[test]
fn parse_claude_usage_response_returns_error_with_unknown_message_when_message_missing() {
    let body = serde_json::json!({ "error": {} });
    let err = super::parse_claude_usage_response(&body).expect_err("api error");
    assert!(err.contains("unknown"));
}
