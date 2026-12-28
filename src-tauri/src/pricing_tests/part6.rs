use super::*;

#[test]
#[serial_test::serial]
fn reactivate_subscription_surfaces_api_error_message() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) = spawn_canned_response_server(
        serde_json::json!({ "error": "Subscription is not scheduled for cancellation." }),
        "HTTP/1.1 422 Unprocessable Entity",
    );

    let err = super::reactivate_subscription_with_base_url(&format!("http://127.0.0.1:{port}"))
        .expect_err("4xx surfaces as error");
    server.join().unwrap();
    assert_eq!(err, "Subscription is not scheduled for cancellation.");
}

#[test]
#[serial_test::serial]
fn reactivate_subscription_clears_session_on_401() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) =
        spawn_canned_response_server(serde_json::json!({}), "HTTP/1.1 401 Unauthorized");

    let err = super::reactivate_subscription_with_base_url(&format!("http://127.0.0.1:{port}"))
        .expect_err("401");
    server.join().unwrap();
    assert!(err.contains("session expired"));

    let stored = crate::keychain::read_secret(
        super::SWITCHBOARD_ACCOUNT_KEYCHAIN_SERVICE,
        super::SWITCHBOARD_ACCOUNT_SESSION_ACCOUNT,
    )
    .unwrap();
    assert!(stored.is_none());
}

#[test]
#[serial_test::serial]
fn get_billing_portal_url_returns_url_from_response() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) = spawn_canned_response_server(
        serde_json::json!({ "url": "https://billing.polar.sh/customer/abc" }),
        "HTTP/1.1 200 OK",
    );

    let url =
        super::get_billing_portal_url_with_base_url(&format!("http://127.0.0.1:{port}"), None)
            .expect("billing portal succeeds");
    server.join().unwrap();

    assert_eq!(url, "https://billing.polar.sh/customer/abc");
}

#[test]
#[serial_test::serial]
fn get_billing_portal_url_rejects_untrusted_redirect_urls() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    for value in [
        "http://billing.polar.sh/customer/abc",
        "https://localhost:6767/customer/abc",
        "https://user:pass@billing.polar.sh/customer/abc",
        "https://billing.polar.sh.evil.example/customer/abc",
        "https://billing.polar.sh/customer/abc\r\nhttps://evil.example",
    ] {
        let _env = AuthedTestEnv::new("session-xyz");
        let (port, server) =
            spawn_canned_response_server(serde_json::json!({ "url": value }), "HTTP/1.1 200 OK");

        let err =
            super::get_billing_portal_url_with_base_url(&format!("http://127.0.0.1:{port}"), None)
                .expect_err("untrusted redirect should fail");
        server.join().unwrap();

        assert!(
            err.contains("Payment redirect"),
            "{value} should fail with payment redirect error, got {err}"
        );
    }
}

#[test]
#[serial_test::serial]
fn get_billing_portal_url_surfaces_api_error_message() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) = spawn_canned_response_server(
        serde_json::json!({ "error": "Customer not found" }),
        "HTTP/1.1 404 Not Found",
    );

    let err =
        super::get_billing_portal_url_with_base_url(&format!("http://127.0.0.1:{port}"), None)
            .expect_err("404 surfaces as error");
    server.join().unwrap();

    assert_eq!(err, "Customer not found");
}

#[test]
fn detect_tier_mismatch_flags_under_subscribed_pro() {
    let account = active_subscriber(HeadroomSubscriptionTier::Pro);
    let claude = empty_claude_profile(ClaudePlanTier::Max20x);
    assert_eq!(
        detect_tier_mismatch(&account, &claude, None),
        Some((
            HeadroomSubscriptionTier::Pro,
            HeadroomSubscriptionTier::Max20x,
            TierRecommendationSource::Claude
        ))
    );
}

#[test]
fn detect_tier_mismatch_ignores_matching_or_higher_paid_tier() {
    let claude = empty_claude_profile(ClaudePlanTier::Pro);
    // Equal tiers.
    assert!(detect_tier_mismatch(
        &active_subscriber(HeadroomSubscriptionTier::Pro),
        &claude,
        None
    )
    .is_none());
    // Paid higher than Claude plan.
    assert!(detect_tier_mismatch(
        &active_subscriber(HeadroomSubscriptionTier::Max20x),
        &claude,
        None
    )
    .is_none());
}

#[test]
fn detect_tier_mismatch_requires_confident_paid_claude_plan() {
    let account = active_subscriber(HeadroomSubscriptionTier::Pro);
    // Free carries no recommended paid tier.
    assert!(
        detect_tier_mismatch(&account, &empty_claude_profile(ClaudePlanTier::Free), None).is_none()
    );
    // Unknown is treated as a paying org customer -> Max x20, so a Pro
    // subscriber is under-tiered and a mismatch is surfaced.
    let mismatch = detect_tier_mismatch(
        &account,
        &empty_claude_profile(ClaudePlanTier::Unknown),
        None,
    )
    .expect("unknown maps to Max x20");
    assert_eq!(mismatch.1, HeadroomSubscriptionTier::Max20x);
}

#[test]
fn detect_tier_mismatch_uses_codex_plan_when_claude_has_none() {
    // Codex Pro -> Max x20; Claude Free carries no recommendation.
    let account = active_subscriber(HeadroomSubscriptionTier::Pro);
    let claude = empty_claude_profile(ClaudePlanTier::Free);
    assert_eq!(
        detect_tier_mismatch(&account, &claude, Some(CodexPlanTier::Pro)),
        Some((
            HeadroomSubscriptionTier::Pro,
            HeadroomSubscriptionTier::Max20x,
            TierRecommendationSource::Codex
        ))
    );
}

#[test]
fn detect_tier_mismatch_takes_higher_of_claude_and_codex() {
    // Claude Pro -> Pro, Codex Pro -> Max x20; the higher (Codex) wins.
    let account = active_subscriber(HeadroomSubscriptionTier::Pro);
    let claude = empty_claude_profile(ClaudePlanTier::Pro);
    assert_eq!(
        detect_tier_mismatch(&account, &claude, Some(CodexPlanTier::Pro)),
        Some((
            HeadroomSubscriptionTier::Pro,
            HeadroomSubscriptionTier::Max20x,
            TierRecommendationSource::Codex
        ))
    );
}

#[test]
fn detect_tier_mismatch_reports_both_when_tiers_match() {
    // Claude Max x20 and Codex Pro both imply Max x20.
    let account = active_subscriber(HeadroomSubscriptionTier::Pro);
    let claude = empty_claude_profile(ClaudePlanTier::Max20x);
    assert_eq!(
        detect_tier_mismatch(&account, &claude, Some(CodexPlanTier::Pro)),
        Some((
            HeadroomSubscriptionTier::Pro,
            HeadroomSubscriptionTier::Max20x,
            TierRecommendationSource::Both
        ))
    );
}

#[test]
fn detect_tier_mismatch_ignores_inactive_subscription() {
    let mut account = active_subscriber(HeadroomSubscriptionTier::Pro);
    account.subscription_active = false;
    let claude = empty_claude_profile(ClaudePlanTier::Max20x);
    assert!(detect_tier_mismatch(&account, &claude, None).is_none());
}

#[test]
fn within_grace_mismatch_keeps_optimization_unlimited() {
    let (start, end) = grace();
    let status = evaluate_pricing_status_with_mismatch(
        true,
        start,
        end,
        true,
        None,
        Some(active_subscriber(HeadroomSubscriptionTier::Pro)),
        pro_profile_with_weekly(99.0),
        PricingPromo::default(),
        None,
        Some(mismatch(HeadroomSubscriptionTier::Max20x, false)),
    );
    assert!(status.optimization_allowed);
    assert!(!status.should_nudge);
    assert!(status.tier_mismatch.is_some());
    assert_eq!(
        status.recommended_subscription_tier,
        Some(HeadroomSubscriptionTier::Max20x)
    );
}

#[test]
fn clamped_mismatch_applies_standard_usage_gate() {
    let (start, end) = grace();
    let status = evaluate_pricing_status_with_mismatch(
        true,
        start,
        end,
        true,
        None,
        Some(active_subscriber(HeadroomSubscriptionTier::Pro)),
        pro_profile_with_weekly(99.0),
        PricingPromo::default(),
        None,
        Some(mismatch(HeadroomSubscriptionTier::Max20x, true)),
    );
    // Over the disable threshold, the standard paid gate pauses optimization.
    assert!(!status.optimization_allowed);
    assert!(matches!(
        status.gate_reason,
        Some(PricingGateReason::WeeklyUsageLimitReached)
    ));
    assert!(status.tier_mismatch.is_some_and(|m| m.clamped));
}
