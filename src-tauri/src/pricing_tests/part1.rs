use super::*;

#[test]
fn account_keychain_services_keep_legacy_primary_with_switchboard_alias() {
    assert_eq!(
        super::SWITCHBOARD_ACCOUNT_KEYCHAIN_SERVICE,
        "com.tarunagarwal.mac-ai-switchboard.account"
    );
    assert_eq!(
        super::SWITCHBOARD_ACCOUNT_COMPAT_KEYCHAIN_SERVICE,
        "com.tarunagarwal.ai-switchboard.account"
    );
}

#[allow(clippy::too_many_arguments)]
fn evaluate_pricing_status(
    authenticated: bool,
    local_grace_started_at: DateTime<Utc>,
    local_grace_ends_at: DateTime<Utc>,
    local_grace_active: bool,
    account_sync_error: Option<String>,
    account: Option<HeadroomAccountProfile>,
    claude: ClaudeAccountProfile,
    launch_discount_active: bool,
    last_known_good_plan_tier: Option<ClaudePlanTier>,
) -> HeadroomPricingStatus {
    let promo = if launch_discount_active {
        PricingPromo {
            active_percent_off: 50,
            cohorts: vec![],
        }
    } else {
        PricingPromo::default()
    };
    evaluate_pricing_status_with_mismatch(
        authenticated,
        local_grace_started_at,
        local_grace_ends_at,
        local_grace_active,
        account_sync_error,
        account,
        claude,
        promo,
        last_known_good_plan_tier,
        None,
    )
}

fn mismatch(recommended: HeadroomSubscriptionTier, clamped: bool) -> TierMismatch {
    TierMismatch {
        paid_tier: HeadroomSubscriptionTier::Pro,
        recommended_tier: recommended,
        recommended_source: TierRecommendationSource::Claude,
        grace_ends_at: Utc::now(),
        clamped,
    }
}

fn active_subscriber(tier: HeadroomSubscriptionTier) -> HeadroomAccountProfile {
    let mut account = trial_account();
    account.trial_active = false;
    account.subscription_active = true;
    account.subscription_tier = Some(tier);
    account
}

fn sample_remote_account() -> RemoteAccountResponse {
    RemoteAccountResponse {
        email: "user@example.com".into(),
        trial_started_at: Some(Utc::now()),
        trial_ends_at: Some(Utc::now()),
        trial_active: true,
        subscription_active: true,
        subscription_tier: Some(HeadroomSubscriptionTier::Pro),
        subscription_started_at: None,
        subscription_renews_at: None,
        subscription_amount_cents: None,
        subscription_billing_period: None,
        subscription_discount_duration: None,
        subscription_discount_duration_in_months: None,
        subscription_cancel_at_period_end: false,
        subscription_ends_at: None,
        invite_code: Some("invite-code".into()),
        accepted_invites_count: 2,
        invite_bonus_percent: 10.0,
    }
}

#[test]
fn identity_payload_serializes_with_camelcase_keys_and_skips_nulls() {
    let identity = IdentityPayload {
        device_id: "abc123".into(),
        claude_account_uuid: Some("claude-uuid".into()),
        claude_plan_tier: Some(ClaudePlanTier::Pro),
        ..Default::default()
    };
    let json = serde_json::to_value(&identity).unwrap();
    assert_eq!(json["deviceId"], "abc123");
    assert_eq!(json["claudeAccountUuid"], "claude-uuid");
    assert_eq!(json["claudePlanTier"], "pro");
    assert!(json.get("chopratejasInstanceId").is_none());
    assert!(json.get("claudeEmail").is_none());
}

#[test]
fn identity_payload_skips_plan_when_none() {
    let identity = IdentityPayload {
        device_id: "abc123".into(),
        ..Default::default()
    };
    let json = serde_json::to_value(&identity).unwrap();
    assert!(json.get("claudePlanTier").is_none());
}

#[test]
fn plan_tier_header_value_covers_all_variants() {
    assert_eq!(plan_tier_header_value(&ClaudePlanTier::Free), "free");
    assert_eq!(plan_tier_header_value(&ClaudePlanTier::Pro), "pro");
    assert_eq!(plan_tier_header_value(&ClaudePlanTier::Max5x), "max5x");
    assert_eq!(plan_tier_header_value(&ClaudePlanTier::Max20x), "max20x");
    assert_eq!(plan_tier_header_value(&ClaudePlanTier::Unknown), "unknown");
}

#[test]
fn apply_headers_sets_plan_when_present() {
    let identity = IdentityPayload {
        device_id: "abc123".into(),
        claude_plan_tier: Some(ClaudePlanTier::Max20x),
        ..Default::default()
    };
    let client = reqwest::blocking::Client::new();
    let req = identity
        .apply_headers(client.get("http://example.test"))
        .build()
        .unwrap();
    assert_eq!(
        req.headers().get("X-Headroom-Claude-Plan").unwrap(),
        "max20x"
    );
}

#[test]
fn apply_headers_sets_app_version() {
    let identity = IdentityPayload {
        device_id: "abc123".into(),
        ..Default::default()
    };
    let client = reqwest::blocking::Client::new();
    let req = identity
        .apply_headers(client.get("http://example.test"))
        .build()
        .unwrap();
    assert_eq!(
        req.headers().get("X-Headroom-App-Version").unwrap(),
        env!("CARGO_PKG_VERSION")
    );
}

#[test]
fn apply_headers_omits_plan_when_none() {
    let identity = IdentityPayload {
        device_id: "abc123".into(),
        ..Default::default()
    };
    let client = reqwest::blocking::Client::new();
    let req = identity
        .apply_headers(client.get("http://example.test"))
        .build()
        .unwrap();
    assert!(req.headers().get("X-Headroom-Claude-Plan").is_none());
}

#[test]
fn apply_headers_sets_codex_fields_when_present() {
    let identity = IdentityPayload {
        device_id: "abc123".into(),
        codex_account_uuid: Some("acct_1".into()),
        codex_email: Some("dev@example.com".into()),
        codex_plan_tier: Some(CodexPlanTier::Business),
        codex_organization_type: Some("owner".into()),
        codex_billing_type: Some("business".into()),
        ..Default::default()
    };
    let client = reqwest::blocking::Client::new();
    let req = identity
        .apply_headers(client.get("http://example.test"))
        .build()
        .unwrap();
    let h = req.headers();
    assert_eq!(h.get("X-Headroom-Codex-Plan").unwrap(), "business");
    assert_eq!(h.get("X-Headroom-Codex-Uuid").unwrap(), "acct_1");
    assert_eq!(h.get("X-Headroom-Codex-Email").unwrap(), "dev@example.com");
    assert_eq!(
        h.get("X-Headroom-Codex-Organization-Type").unwrap(),
        "owner"
    );
    assert_eq!(h.get("X-Headroom-Codex-Billing-Type").unwrap(), "business");
    // rate_limit_tier has no source today, so the header is omitted.
    assert!(h.get("X-Headroom-Codex-Rate-Limit-Tier").is_none());
}

#[test]
fn apply_headers_omits_codex_when_none() {
    let identity = IdentityPayload {
        device_id: "abc123".into(),
        ..Default::default()
    };
    let client = reqwest::blocking::Client::new();
    let req = identity
        .apply_headers(client.get("http://example.test"))
        .build()
        .unwrap();
    assert!(req.headers().get("X-Headroom-Codex-Plan").is_none());
    assert!(req.headers().get("X-Headroom-Codex-Uuid").is_none());
}

#[test]
fn codex_plan_header_value_covers_all_variants() {
    assert_eq!(CodexPlanTier::Free.as_header_str(), "free");
    assert_eq!(CodexPlanTier::Plus.as_header_str(), "plus");
    assert_eq!(CodexPlanTier::Pro.as_header_str(), "pro");
    assert_eq!(CodexPlanTier::Team.as_header_str(), "team");
    assert_eq!(CodexPlanTier::Business.as_header_str(), "business");
    assert_eq!(CodexPlanTier::Enterprise.as_header_str(), "enterprise");
    assert_eq!(CodexPlanTier::Edu.as_header_str(), "edu");
    assert_eq!(CodexPlanTier::Unknown.as_header_str(), "unknown");
}

#[test]
fn codex_billing_type_derivation() {
    // Free/unknown carry nothing.
    assert_eq!(codex_billing_type(&CodexPlanTier::Free, false), None);
    assert_eq!(codex_billing_type(&CodexPlanTier::Unknown, true), None);
    // Paid personal plans report "subscription" when no org.
    assert_eq!(
        codex_billing_type(&CodexPlanTier::Plus, false),
        Some("subscription".into())
    );
    assert_eq!(
        codex_billing_type(&CodexPlanTier::Pro, false),
        Some("subscription".into())
    );
    // Org seats report the plan string.
    assert_eq!(
        codex_billing_type(&CodexPlanTier::Plus, true),
        Some("plus".into())
    );
    assert_eq!(
        codex_billing_type(&CodexPlanTier::Business, false),
        Some("business".into())
    );
    assert_eq!(
        codex_billing_type(&CodexPlanTier::Enterprise, true),
        Some("enterprise".into())
    );
}

#[test]
fn decode_jwt_payload_extracts_codex_claims() {
    use base64::Engine;
    let payload_json = r#"{"email":"dev@example.com","https://api.openai.com/auth":{"chatgpt_account_id":"acct_9","chatgpt_plan_type":"business","organizations":[{"role":"owner","is_default":true}]}}"#;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(payload_json.as_bytes());
    let token = format!("header.{b64}.sig");

    let payload = decode_jwt_payload(&token).expect("decodes");
    assert_eq!(payload["email"], "dev@example.com");
    let auth = &payload["https://api.openai.com/auth"];
    assert_eq!(auth["chatgpt_plan_type"], "business");
    assert_eq!(
        CodexPlanTier::from_claim(auth["chatgpt_plan_type"].as_str().unwrap()),
        CodexPlanTier::Business
    );
    assert_eq!(auth["organizations"][0]["role"], "owner");
}

fn complete_profile() -> ClaudeAccountProfile {
    ClaudeAccountProfile {
        auth_method: ClaudeAuthMethod::ClaudeAiOauth,
        email: Some("user@example.com".into()),
        display_name: Some("User".into()),
        account_uuid: Some("uuid-1".into()),
        organization_uuid: Some("org-1".into()),
        billing_type: Some("personal".into()),
        account_created_at: None,
        subscription_created_at: None,
        has_extra_usage_enabled: false,
        plan_tier: ClaudePlanTier::Pro,
        plan_detection_source: Some("oauth_profile.org.rate_limit_tier".into()),
        organization_type: Some("claude_pro".into()),
        rate_limit_tier: Some("default_claude_ai".into()),
        weekly_utilization_pct: None,
        five_hour_utilization_pct: None,
        extra_usage_monthly_limit: None,
        profile_fetch_error: None,
    }
}

#[test]
fn is_identity_complete_requires_uuid_email_and_known_plan() {
    let mut profile = complete_profile();
    assert!(is_identity_complete(&profile));

    profile.account_uuid = None;
    assert!(!is_identity_complete(&profile));

    profile = complete_profile();
    profile.email = None;
    assert!(!is_identity_complete(&profile));

    profile = complete_profile();
    profile.plan_tier = ClaudePlanTier::Unknown;
    assert!(!is_identity_complete(&profile));

    profile = complete_profile();
    profile.plan_tier = ClaudePlanTier::Free;
    assert!(is_identity_complete(&profile));
}

#[test]
fn identity_fingerprint_round_trips_payload_claude_fields() {
    let payload = IdentityPayload {
        device_id: "device-abc".into(),
        chopratejas_instance_id: Some("ignored".into()),
        claude_account_uuid: Some("uuid-1".into()),
        claude_email: Some("user@example.com".into()),
        claude_plan_tier: Some(ClaudePlanTier::Max20x),
        claude_organization_type: Some("claude_max".into()),
        claude_rate_limit_tier: Some("default_claude_max_x20".into()),
        claude_billing_type: Some("personal".into()),
        codex_account_uuid: Some("acct_1".into()),
        codex_plan_tier: Some(CodexPlanTier::Business),
        accepted_terms_version: Some(1),
        ..Default::default()
    };
    let fp = IdentityFingerprint::from_payload(&payload);

    // Same payload produces equal fingerprint.
    assert_eq!(fp, IdentityFingerprint::from_payload(&payload));

    // Mutating any Claude field changes the fingerprint.
    let mut other = payload.clone();
    other.claude_plan_tier = Some(ClaudePlanTier::Pro);
    assert_ne!(fp, IdentityFingerprint::from_payload(&other));

    // Mutating a fingerprinted Codex field also changes the fingerprint.
    let mut codex_change = payload.clone();
    codex_change.codex_plan_tier = Some(CodexPlanTier::Plus);
    assert_ne!(fp, IdentityFingerprint::from_payload(&codex_change));

    // device_id / chopratejas_instance_id are not part of the fingerprint.
    let mut device_only_diff = payload.clone();
    device_only_diff.device_id = "different-device".into();
    device_only_diff.chopratejas_instance_id = Some("different".into());
    assert_eq!(fp, IdentityFingerprint::from_payload(&device_only_diff));
}

#[test]
fn identity_fingerprint_is_empty_when_no_claude_signal_captured() {
    // Bearer-not-yet-captured shape: no UUID, plan_tier defaulted to Unknown.
    let empty_unknown = IdentityFingerprint::from_payload(&IdentityPayload {
        device_id: "abc".into(),
        claude_plan_tier: Some(ClaudePlanTier::Unknown),
        ..Default::default()
    });
    assert!(empty_unknown.is_empty());

    // Device-only payload: no plan tier at all.
    let device_only = IdentityFingerprint::from_payload(&IdentityPayload {
        device_id: "abc".into(),
        ..Default::default()
    });
    assert!(device_only.is_empty());

    // Anything with a real plan tier OR a UUID is NOT empty.
    let with_plan = IdentityFingerprint::from_payload(&IdentityPayload {
        device_id: "abc".into(),
        claude_plan_tier: Some(ClaudePlanTier::Pro),
        ..Default::default()
    });
    assert!(!with_plan.is_empty());

    let with_uuid = IdentityFingerprint::from_payload(&IdentityPayload {
        device_id: "abc".into(),
        claude_account_uuid: Some("uuid".into()),
        claude_plan_tier: Some(ClaudePlanTier::Unknown),
        ..Default::default()
    });
    assert!(!with_uuid.is_empty());
}

#[test]
fn local_pricing_state_back_compat_parses_old_payload_without_reconcile_flag() {
    let raw = r#"{"first_seen_at":"2026-04-10T00:00:00Z"}"#;
    let state: LocalPricingState = serde_json::from_str(raw).unwrap();
    assert!(!state.reconcile_with_server);
}

#[test]
fn unauthorized_background_sync_keeps_local_session_authenticated() {
    let (authenticated, account, error) = merge_background_account_sync(
        Some("session-token"),
        Err(RemoteAccountSyncError::Unauthorized),
    );

    assert!(authenticated);
    assert!(account.is_none());
    assert!(error.is_some());
}

#[test]
fn transient_background_sync_error_keeps_local_session_authenticated() {
    let (authenticated, account, error) =
        merge_background_account_sync(Some("session-token"), Err(RemoteAccountSyncError::Other));

    assert!(authenticated);
    assert!(account.is_none());
    assert!(error.is_some());
}
