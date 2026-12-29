use super::*;

#[test]
fn parse_claude_usage_response_skips_windows_missing_required_fields() {
    // Schema-drift smoke: a window object missing `resets_at` should be
    // dropped rather than producing a panic.
    let body = serde_json::json!({
        "five_hour": { "utilization": 10.0 },
        "seven_day": { "resets_at": "2026-04-30T00:00:00Z" },
        "extra_usage": null
    });
    let usage = super::parse_claude_usage_response(&body).expect("parse usage");
    assert!(usage.five_hour.is_none(), "no resets_at → window dropped");
    assert!(usage.seven_day.is_none(), "no utilization → window dropped");
    assert!(usage.extra_usage.is_none());
}

#[test]
fn parse_claude_usage_response_skips_extra_usage_missing_required_field() {
    let body = serde_json::json!({
        "extra_usage": { "monthly_limit": 50.0 }  // missing is_enabled
    });
    let usage = super::parse_claude_usage_response(&body).expect("parse");
    assert!(
        usage.extra_usage.is_none(),
        "extra_usage without is_enabled should be dropped"
    );
}

#[test]
fn parse_claude_usage_response_skips_window_with_malformed_resets_at() {
    let body = serde_json::json!({
        "five_hour": { "utilization": 10.0, "resets_at": "not-a-date" }
    });
    let usage = super::parse_claude_usage_response(&body).expect("parse");
    assert!(usage.five_hour.is_none());
}

// ── codex usage + gate from captured snapshot ───────────────────────────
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

#[test]
fn codex_usage_from_snapshot_builds_usage() {
    let snapshot = codex_snapshot_with_weekly(12.0);
    let usage =
        super::codex_usage_from_snapshot(snapshot, crate::models::CodexPlanTier::Plus, true);
    assert_eq!(usage.limit_name.as_deref(), Some("gpt-5.2-codex"));
    let primary = usage.primary.expect("primary window");
    assert_eq!(primary.used_percent, 42.5);
    assert_eq!(usage.credits_balance.as_deref(), Some("$5.00"));
    assert!(usage.optimization_allowed);
    assert!(
        !usage.should_nudge,
        "12% weekly is below the first nudge threshold"
    );
    assert_eq!(usage.weekly_used_percent, Some(12.0));
    assert_eq!(
        usage.recommended_subscription_tier,
        Some(crate::models::HeadroomSubscriptionTier::Pro),
        "Plus maps to Headroom Pro"
    );
}

#[test]
fn codex_gate_nudges_then_pauses_for_free_account() {
    // Below first threshold: no nudge, optimization allowed.
    let low = super::codex_usage_from_snapshot(
        codex_snapshot_with_weekly(20.0),
        crate::models::CodexPlanTier::Pro,
        true,
    );
    assert!(low.optimization_allowed);
    assert_eq!(low.nudge_level, 0);

    // Crossing thresholds escalates the nudge level.
    let mid = super::codex_usage_from_snapshot(
        codex_snapshot_with_weekly(36.0),
        crate::models::CodexPlanTier::Pro,
        true,
    );
    assert!(mid.optimization_allowed);
    assert_eq!(mid.nudge_level, 2, "36% crosses the 25% and 35% thresholds");
    assert!(mid.should_nudge);

    // At/over the disable threshold: optimization paused with the Codex reason.
    let over = super::codex_usage_from_snapshot(
        codex_snapshot_with_weekly(50.0),
        crate::models::CodexPlanTier::Pro,
        true,
    );
    assert!(!over.optimization_allowed);
    assert!(matches!(
        over.gate_reason,
        Some(crate::models::PricingGateReason::CodexWeeklyUsageLimitReached)
    ));
    assert_eq!(
        over.recommended_subscription_tier,
        Some(crate::models::HeadroomSubscriptionTier::Max20x),
        "ChatGPT Pro maps to Headroom Max x20"
    );
}

#[test]
fn codex_gate_inactive_when_subscribed_or_trialing() {
    // gate_enabled = false (active subscription / trial) → never paused or
    // nudged, even past the disable threshold.
    let usage = super::codex_usage_from_snapshot(
        codex_snapshot_with_weekly(80.0),
        crate::models::CodexPlanTier::Plus,
        false,
    );
    assert!(usage.optimization_allowed);
    assert!(!usage.should_nudge);
    assert!(usage.gate_reason.is_none());
}

#[test]
fn codex_plan_mapping_is_price_parity() {
    use crate::models::{headroom_tier_for_codex_plan, CodexPlanTier, HeadroomSubscriptionTier};
    for plan in [CodexPlanTier::Go, CodexPlanTier::Plus] {
        assert_eq!(
            headroom_tier_for_codex_plan(&plan),
            Some(HeadroomSubscriptionTier::Pro)
        );
    }
    for plan in [
        CodexPlanTier::Team,
        CodexPlanTier::Business,
        CodexPlanTier::SelfServeBusinessUsageBased,
        CodexPlanTier::Edu,
    ] {
        assert_eq!(
            headroom_tier_for_codex_plan(&plan),
            Some(HeadroomSubscriptionTier::Max5x)
        );
    }
    for plan in [
        CodexPlanTier::Pro,
        CodexPlanTier::Enterprise,
        CodexPlanTier::EnterpriseCbpUsageBased,
    ] {
        assert_eq!(
            headroom_tier_for_codex_plan(&plan),
            Some(HeadroomSubscriptionTier::Max20x)
        );
    }
    assert_eq!(headroom_tier_for_codex_plan(&CodexPlanTier::Free), None);
    assert_eq!(
        headroom_tier_for_codex_plan(&CodexPlanTier::Unknown),
        Some(HeadroomSubscriptionTier::Max20x)
    );
    // Free has no mapping, so the usage path falls back to Pro as the entry
    // upgrade.
    let usage = super::codex_usage_from_snapshot(
        codex_snapshot_with_weekly(10.0),
        CodexPlanTier::Free,
        true,
    );
    assert_eq!(
        usage.recommended_subscription_tier,
        Some(HeadroomSubscriptionTier::Pro)
    );
}

// ── headroom-web auth contract tests ────────────────────────────────────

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

#[test]
fn request_auth_code_decodes_headroom_web_response() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let body = serde_json::json!({
        "email": "user@example.com",
        "expiresInSeconds": 600
    });
    let (port, server) = spawn_canned_response_server(body, "HTTP/1.1 200 OK");
    let (state, dir) = temp_app_state();

    let result = super::request_auth_code_with_base_url(
        &state,
        "user@example.com",
        &format!("http://127.0.0.1:{port}"),
    )
    .expect("request_auth_code succeeds");

    server.join().unwrap();
    assert_eq!(result.email, "user@example.com");
    assert_eq!(result.expires_in_seconds, 600);
    drop_state(dir);
}

#[test]
fn request_auth_code_clamps_expiry_to_documented_maximum() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let body = serde_json::json!({
        "email": "user@example.com",
        "expiresInSeconds": 99999
    });
    let (port, server) = spawn_canned_response_server(body, "HTTP/1.1 200 OK");
    let (state, dir) = temp_app_state();

    let result = super::request_auth_code_with_base_url(
        &state,
        "user@example.com",
        &format!("http://127.0.0.1:{port}"),
    )
    .expect("request_auth_code succeeds");

    server.join().unwrap();
    assert_eq!(
        result.expires_in_seconds,
        super::AUTH_CODE_EXPIRY_SECONDS,
        "expiry clamped to documented maximum"
    );
    drop_state(dir);
}

#[test]
fn request_auth_code_rejects_invalid_email_before_calling_server() {
    let (state, dir) = temp_app_state();
    let result = super::request_auth_code_with_base_url(
        &state,
        "  ",
        "http://127.0.0.1:1", // would fail if reached
    );
    assert!(matches!(result, Err(msg) if msg.contains("valid email")));
    drop_state(dir);
}

#[test]
fn request_auth_code_returns_error_on_5xx_response() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let body = serde_json::json!({"error": "internal"});
    let (port, server) = spawn_canned_response_server(body, "HTTP/1.1 500 Internal Server Error");
    let (state, dir) = temp_app_state();

    let err = super::request_auth_code_with_base_url(
        &state,
        "user@example.com",
        &format!("http://127.0.0.1:{port}"),
    )
    .expect_err("5xx surfaces as error");

    server.join().unwrap();
    assert!(err.contains("status 500"));
    drop_state(dir);
}

#[test]
#[serial_test::serial]
fn verify_auth_code_decodes_and_writes_session_token() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    // Override HOME / XDG_DATA_HOME so the keychain debug store and
    // app_data_dir live in a fresh tempdir, not the dev's real profile.
    let prev_home = std::env::var_os("HOME");
    let prev_xdg = std::env::var_os("XDG_DATA_HOME");
    let scratch = tempfile::tempdir().expect("scratch tempdir");
    std::env::set_var("HOME", scratch.path());
    std::env::set_var("XDG_DATA_HOME", scratch.path().join(".local").join("share"));
    crate::storage::ensure_data_dirs(&crate::storage::app_data_dir())
        .expect("ensure_data_dirs in scratch");

    let body = serde_json::json!({
        "sessionToken": "session-xyz",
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
    });
    let (port, server) = spawn_canned_response_server(body, "HTTP/1.1 200 OK");
    let (state, dir) = temp_app_state();

    let result = super::verify_auth_code_with_base_url(
        &state,
        "user@example.com",
        "123456",
        None,
        &format!("http://127.0.0.1:{port}"),
    )
    .expect("verify_auth_code succeeds");

    server.join().unwrap();
    assert!(result.authenticated);
    let account = result.account.expect("account profile populated");
    assert_eq!(account.email, "user@example.com");
    assert!(account.trial_active);

    // Session token should have been written to the (debug) keychain.
    let stored = crate::keychain::read_secret(
        super::SWITCHBOARD_ACCOUNT_KEYCHAIN_SERVICE,
        super::SWITCHBOARD_ACCOUNT_SESSION_ACCOUNT,
    )
    .expect("read session token");
    assert_eq!(stored.as_deref(), Some("session-xyz"));

    drop_state(dir);
    match prev_home {
        Some(v) => std::env::set_var("HOME", v),
        None => std::env::remove_var("HOME"),
    }
    match prev_xdg {
        Some(v) => std::env::set_var("XDG_DATA_HOME", v),
        None => std::env::remove_var("XDG_DATA_HOME"),
    }
}
