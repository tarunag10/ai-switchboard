use super::*;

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
fn codex_snapshot_with_weekly(secondary_used: f64) -> super::CodexRateLimitSnapshot {
    super::CodexRateLimitSnapshot {
        limit_name: Some("gpt-5.2-codex".into()),
        primary: Some(crate::models::CodexUsageWindow {
            used_percent: 42.5,
            window_label: Some("5h".into()),
            window_minutes: Some(300),
            seconds_until_reset: Some(7200),
        }),
        secondary: Some(crate::models::CodexUsageWindow {
            used_percent: secondary_used,
            window_label: Some("7d".into()),
            window_minutes: Some(10080),
            seconds_until_reset: Some(86400),
        }),
        credits_balance: Some("$5.00".into()),
        credits_unlimited: false,
    }
}
fn temp_app_state() -> (crate::state::AppState, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("headroom-pricing-test-{}", uuid::Uuid::new_v4()));
    let state = crate::state::AppState::new_in(dir.clone()).expect("app state");
    (state, dir)
}
fn drop_state(dir: std::path::PathBuf) {
    let _ = std::fs::remove_dir_all(dir);
}
fn spawn_canned_response_server(
    body: serde_json::Value,
    status_line: &'static str,
) -> (u16, std::thread::JoinHandle<()>) {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind canned server");
    let port = listener.local_addr().unwrap().port();
    let body_bytes = body.to_string();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        let response = format!(
            "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body_bytes.len(),
            body_bytes
        );
        let _ = stream.write_all(response.as_bytes());
    });
    (port, handle)
}
fn sample_account_envelope_body() -> serde_json::Value {
    serde_json::json!({
        "account": {
            "email": "user@example.com",
            "trialStartedAt": "2026-04-01T00:00:00Z",
            "trialEndsAt": "2026-04-15T00:00:00Z",
            "trialActive": true,
            "subscriptionActive": false,
            "subscriptionTier": null,
            "inviteCode": null,
            "acceptedInvitesCount": 0,
            "inviteBonusPercent": 0
        },
        "launchDiscountActive": false
    })
}

pub(super) struct AuthedTestEnv {
    _scratch: tempfile::TempDir,
    prev_home: Option<std::ffi::OsString>,
    prev_xdg: Option<std::ffi::OsString>,
    prev_local: Option<std::ffi::OsString>,
    prev_remote: Option<std::ffi::OsString>,
    prev_flavor: Option<std::ffi::OsString>,
}
impl AuthedTestEnv {
    pub(super) fn new(session_token: &str) -> Self {
        let scratch = tempfile::tempdir().expect("scratch tempdir");
        let prev_home = std::env::var_os("HOME");
        let prev_xdg = std::env::var_os("XDG_DATA_HOME");
        let prev_local = std::env::var_os("HEADROOM_LOCAL_ONLY");
        let prev_remote = std::env::var_os("HEADROOM_REMOTE_SERVICES");
        let prev_flavor = std::env::var_os("HEADROOM_BUILD_FLAVOR");
        std::env::set_var("HOME", scratch.path());
        std::env::set_var("XDG_DATA_HOME", scratch.path().join(".local").join("share"));
        std::env::set_var("HEADROOM_LOCAL_ONLY", "0");
        std::env::set_var("HEADROOM_REMOTE_SERVICES", "1");
        std::env::set_var("HEADROOM_BUILD_FLAVOR", "operator");
        crate::storage::ensure_data_dirs(&crate::storage::app_data_dir())
            .expect("ensure_data_dirs in scratch");
        crate::keychain::write_secret(
            super::SWITCHBOARD_ACCOUNT_KEYCHAIN_SERVICE,
            super::SWITCHBOARD_ACCOUNT_SESSION_ACCOUNT,
            session_token,
        )
        .expect("seed session token");
        AuthedTestEnv {
            _scratch: scratch,
            prev_home,
            prev_xdg,
            prev_local,
            prev_remote,
            prev_flavor,
        }
    }
}
impl Drop for AuthedTestEnv {
    fn drop(&mut self) {
        match self.prev_home.take() {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
        match self.prev_xdg.take() {
            Some(v) => std::env::set_var("XDG_DATA_HOME", v),
            None => std::env::remove_var("XDG_DATA_HOME"),
        }
        match self.prev_local.take() {
            Some(v) => std::env::set_var("HEADROOM_LOCAL_ONLY", v),
            None => std::env::remove_var("HEADROOM_LOCAL_ONLY"),
        }
        match self.prev_remote.take() {
            Some(v) => std::env::set_var("HEADROOM_REMOTE_SERVICES", v),
            None => std::env::remove_var("HEADROOM_REMOTE_SERVICES"),
        }
        match self.prev_flavor.take() {
            Some(v) => std::env::set_var("HEADROOM_BUILD_FLAVOR", v),
            None => std::env::remove_var("HEADROOM_BUILD_FLAVOR"),
        }
    }
}

#[path = "pricing_tests/part1.rs"]
mod part1;
#[path = "pricing_tests/part2.rs"]
mod part2;
#[path = "pricing_tests/part3.rs"]
mod part3;
#[path = "pricing_tests/part4.rs"]
mod part4;
#[path = "pricing_tests/part5.rs"]
mod part5;
#[path = "pricing_tests/part6.rs"]
mod part6;
