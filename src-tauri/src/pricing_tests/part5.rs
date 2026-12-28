use super::*;

#[test]
fn verify_auth_code_rejects_blank_code_before_hitting_server() {
    let (state, dir) = temp_app_state();
    let err = super::verify_auth_code_with_base_url(
        &state,
        "user@example.com",
        "   ",
        None,
        "http://127.0.0.1:1",
    )
    .expect_err("blank code rejected");
    assert!(err.contains("authentication code"));
    drop_state(dir);
}

// ── activate_account / create_checkout_session / get_billing_portal_url ─

/// Snapshot HOME / XDG_DATA_HOME, redirect them at a fresh tempdir,
/// ensure_data_dirs, and seed a session token in the (debug) keychain
/// so authenticated functions don't bail at the read_session_token step.
/// Returns a guard whose Drop restores the original env vars.

struct LocalOnlyEnvGuard {
    prev_local: Option<std::ffi::OsString>,
    prev_remote: Option<std::ffi::OsString>,
}

struct RemoteServicesEnvGuard {
    prev_local: Option<std::ffi::OsString>,
    prev_remote: Option<std::ffi::OsString>,
    prev_flavor: Option<std::ffi::OsString>,
}

impl LocalOnlyEnvGuard {
    fn enabled() -> Self {
        let prev_local = std::env::var_os("HEADROOM_LOCAL_ONLY");
        let prev_remote = std::env::var_os("HEADROOM_REMOTE_SERVICES");
        std::env::set_var("HEADROOM_LOCAL_ONLY", "1");
        std::env::remove_var("HEADROOM_REMOTE_SERVICES");
        Self {
            prev_local,
            prev_remote,
        }
    }
}

impl Drop for LocalOnlyEnvGuard {
    fn drop(&mut self) {
        match self.prev_local.take() {
            Some(value) => std::env::set_var("HEADROOM_LOCAL_ONLY", value),
            None => std::env::remove_var("HEADROOM_LOCAL_ONLY"),
        }
        match self.prev_remote.take() {
            Some(value) => std::env::set_var("HEADROOM_REMOTE_SERVICES", value),
            None => std::env::remove_var("HEADROOM_REMOTE_SERVICES"),
        }
    }
}

impl RemoteServicesEnvGuard {
    fn enabled() -> Self {
        let prev_local = std::env::var_os("HEADROOM_LOCAL_ONLY");
        let prev_remote = std::env::var_os("HEADROOM_REMOTE_SERVICES");
        let prev_flavor = std::env::var_os("HEADROOM_BUILD_FLAVOR");
        std::env::set_var("HEADROOM_LOCAL_ONLY", "0");
        std::env::set_var("HEADROOM_REMOTE_SERVICES", "1");
        std::env::set_var("HEADROOM_BUILD_FLAVOR", "operator");
        Self {
            prev_local,
            prev_remote,
            prev_flavor,
        }
    }
}

impl Drop for RemoteServicesEnvGuard {
    fn drop(&mut self) {
        match self.prev_local.take() {
            Some(value) => std::env::set_var("HEADROOM_LOCAL_ONLY", value),
            None => std::env::remove_var("HEADROOM_LOCAL_ONLY"),
        }
        match self.prev_remote.take() {
            Some(value) => std::env::set_var("HEADROOM_REMOTE_SERVICES", value),
            None => std::env::remove_var("HEADROOM_REMOTE_SERVICES"),
        }
        match self.prev_flavor.take() {
            Some(value) => std::env::set_var("HEADROOM_BUILD_FLAVOR", value),
            None => std::env::remove_var("HEADROOM_BUILD_FLAVOR"),
        }
    }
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

#[test]
#[serial_test::serial]
fn activate_account_decodes_remote_envelope_and_returns_pricing_status() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) =
        spawn_canned_response_server(sample_account_envelope_body(), "HTTP/1.1 200 OK");
    let (state, dir) = temp_app_state();

    let result =
        super::activate_account_with_base_url(&state, 42, &format!("http://127.0.0.1:{port}"))
            .expect("activate_account succeeds");

    server.join().unwrap();
    assert!(result.authenticated);
    let account = result.account.expect("account profile populated");
    assert_eq!(account.email, "user@example.com");
    assert!(account.trial_active);
    drop_state(dir);
}

#[test]
#[serial_test::serial]
fn activate_account_clears_session_and_returns_expired_error_on_401() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) =
        spawn_canned_response_server(serde_json::json!({}), "HTTP/1.1 401 Unauthorized");
    let (state, dir) = temp_app_state();

    let err = super::activate_account_with_base_url(&state, 0, &format!("http://127.0.0.1:{port}"))
        .expect_err("401 surfaces as expired session");
    server.join().unwrap();
    assert!(err.contains("session expired"));

    // Session token should be cleared after 401.
    let stored = crate::keychain::read_secret(
        super::SWITCHBOARD_ACCOUNT_KEYCHAIN_SERVICE,
        super::SWITCHBOARD_ACCOUNT_SESSION_ACCOUNT,
    )
    .expect("read after 401");
    assert!(stored.is_none(), "session token cleared after 401");

    drop_state(dir);
}

#[test]
#[serial_test::serial]
fn activate_account_requires_session_token() {
    let _remote_services = RemoteServicesEnvGuard::enabled();
    // No AuthedTestEnv → no token in keychain. Override HOME so any
    // keychain read still goes to a tempdir, not the dev profile.
    let scratch = tempfile::tempdir().expect("scratch");
    let prev_home = std::env::var_os("HOME");
    let prev_xdg = std::env::var_os("XDG_DATA_HOME");
    std::env::set_var("HOME", scratch.path());
    std::env::set_var("XDG_DATA_HOME", scratch.path().join(".local").join("share"));
    crate::storage::ensure_data_dirs(&crate::storage::app_data_dir()).unwrap();
    let (state, dir) = temp_app_state();

    let err = super::activate_account_with_base_url(&state, 0, "http://127.0.0.1:1")
        .expect_err("no session → error");
    assert!(err.contains("Sign in"));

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

#[test]
#[serial_test::serial]
fn local_only_blocks_remote_account_and_billing_entrypoints_before_auth() {
    let _local_only = LocalOnlyEnvGuard::enabled();
    let (state, dir) = temp_app_state();
    let base_url = "http://127.0.0.1:1";

    let activation = super::activate_account_with_base_url(&state, 0, base_url)
        .expect_err("local-only blocks activation");
    let checkout = super::create_checkout_session_with_base_url(
        HeadroomSubscriptionTier::Pro,
        BillingPeriod::Annual,
        base_url,
    )
    .expect_err("local-only blocks checkout");
    let change_plan = super::change_subscription_plan_with_base_url(
        HeadroomSubscriptionTier::Pro,
        BillingPeriod::Annual,
        base_url,
    )
    .expect_err("local-only blocks plan changes");
    let reactivate = super::reactivate_subscription_with_base_url(base_url)
        .expect_err("local-only blocks reactivation");
    let billing = super::get_billing_portal_url_with_base_url(base_url, Some("subscription"))
        .expect_err("local-only blocks billing portal");

    for err in [activation, checkout, change_plan, reactivate, billing] {
        assert_eq!(err, super::LOCAL_ONLY_REMOTE_SERVICES_ERROR);
    }

    drop_state(dir);
}

#[test]
#[serial_test::serial]
fn create_checkout_session_returns_url_from_response() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) = spawn_canned_response_server(
        serde_json::json!({ "url": "https://buy.polar.sh/abc123" }),
        "HTTP/1.1 200 OK",
    );

    let url = super::create_checkout_session_with_base_url(
        HeadroomSubscriptionTier::Pro,
        BillingPeriod::Annual,
        &format!("http://127.0.0.1:{port}"),
    )
    .expect("checkout session succeeds");
    server.join().unwrap();

    assert_eq!(url, "https://buy.polar.sh/abc123");
}

#[test]
#[serial_test::serial]
fn create_checkout_session_rejects_untrusted_redirect_urls() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    for value in [
        "http://buy.polar.sh/abc123",
        "https://127.0.0.1:6767/checkout",
        "https://user:pass@buy.polar.sh/abc123",
        "https://buy.polar.sh.evil.example/abc123",
        "https://buy.polar.sh/abc123\nhttps://evil.example",
    ] {
        let _env = AuthedTestEnv::new("session-xyz");
        let (port, server) =
            spawn_canned_response_server(serde_json::json!({ "url": value }), "HTTP/1.1 200 OK");

        let err = super::create_checkout_session_with_base_url(
            HeadroomSubscriptionTier::Pro,
            BillingPeriod::Annual,
            &format!("http://127.0.0.1:{port}"),
        )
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
fn create_checkout_session_surfaces_api_error_message() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) = spawn_canned_response_server(
        serde_json::json!({ "error": "Plan unavailable in your region" }),
        "HTTP/1.1 400 Bad Request",
    );

    let err = super::create_checkout_session_with_base_url(
        HeadroomSubscriptionTier::Pro,
        BillingPeriod::Annual,
        &format!("http://127.0.0.1:{port}"),
    )
    .expect_err("4xx surfaces as error");
    server.join().unwrap();

    assert_eq!(err, "Plan unavailable in your region");
}

#[test]
#[serial_test::serial]
fn create_checkout_session_falls_back_to_status_message_when_no_api_error() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) =
        spawn_canned_response_server(serde_json::json!({}), "HTTP/1.1 502 Bad Gateway");

    let err = super::create_checkout_session_with_base_url(
        HeadroomSubscriptionTier::Pro,
        BillingPeriod::Annual,
        &format!("http://127.0.0.1:{port}"),
    )
    .expect_err("error");
    server.join().unwrap();

    assert!(err.contains("status 502"));
}

#[test]
#[serial_test::serial]
fn create_checkout_session_clears_session_on_401() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) =
        spawn_canned_response_server(serde_json::json!({}), "HTTP/1.1 401 Unauthorized");

    let err = super::create_checkout_session_with_base_url(
        HeadroomSubscriptionTier::Pro,
        BillingPeriod::Annual,
        &format!("http://127.0.0.1:{port}"),
    )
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
fn reactivate_subscription_succeeds_on_200() {
    if crate::test_support::skip_if_local_socket_unavailable() {
        return;
    }
    let _env = AuthedTestEnv::new("session-xyz");
    let (port, server) =
        spawn_canned_response_server(serde_json::json!({ "ok": true }), "HTTP/1.1 200 OK");

    super::reactivate_subscription_with_base_url(&format!("http://127.0.0.1:{port}"))
        .expect("reactivate succeeds");
    server.join().unwrap();
}
