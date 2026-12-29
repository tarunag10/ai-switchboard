use super::*;

/// Codex weekly-usage gate, the Codex-only parallel to `paid_plan_gate`. Uses
/// the same nudge thresholds and a 50% disable threshold against the weekly
/// (secondary) window. Enforcement is scoped to Codex traffic via
/// `AppState::codex_bypass`, so it never pauses Claude optimization.
pub(crate) fn codex_plan_gate(weekly_used_percent: Option<f64>, gate_enabled: bool) -> CodexGate {
    let disable = CODEX_WEEKLY_DISABLE_THRESHOLD_PCT;
    let nudges = NUDGE_THRESHOLDS_PERCENT;

    let Some(weekly_usage) = weekly_used_percent else {
        return CodexGate {
            optimization_allowed: true,
            should_nudge: false,
            nudge_level: 0,
            gate_reason: None,
            gate_message:
                "Send a Codex prompt through Headroom to sync your current weekly usage window."
                    .into(),
        };
    };

    if !gate_enabled {
        return CodexGate {
            optimization_allowed: true,
            should_nudge: false,
            nudge_level: 0,
            gate_reason: None,
            gate_message: format!(
                "Codex weekly usage is at {weekly_usage:.0}% of the current window."
            ),
        };
    }

    if weekly_usage >= disable {
        return CodexGate {
            optimization_allowed: false,
            should_nudge: false,
            nudge_level: 0,
            gate_reason: Some(PricingGateReason::CodexWeeklyUsageLimitReached),
            gate_message: format!(
                "The Headroom engine is paused because you've reached {weekly_usage:.1}% of weekly Codex usage. Upgrade to raise your limit."
            ),
        };
    }

    let nudge_level = nudges.iter().filter(|t| weekly_usage >= **t).count() as u8;
    let should_nudge = nudge_level > 0;
    let gate_message = if should_nudge {
        format_codex_nudge_message(weekly_usage, disable, nudge_level)
    } else {
        format!(
            "Headroom is active. It will start nudging at {:.1}% and pause at {:.1}% of weekly Codex usage.",
            nudges[0], disable
        )
    };

    CodexGate {
        optimization_allowed: true,
        should_nudge,
        nudge_level,
        gate_reason: None,
        gate_message,
    }
}

pub(crate) fn format_codex_nudge_message(weekly_usage: f64, disable: f64, level: u8) -> String {
    match level {
        1 => format!(
            "You're at {weekly_usage:.1}% of weekly Codex usage. Upgrade Headroom to keep optimization through {disable:.1}%."
        ),
        2 => format!(
            "You're at {weekly_usage:.1}% of weekly Codex usage. Headroom pauses at {disable:.1}% on the free plan — upgrade now to keep going."
        ),
        _ => format!(
            "You're at {weekly_usage:.1}% of weekly Codex usage. Headroom will pause at {disable:.1}% — upgrade now to avoid losing optimization."
        ),
    }
}

pub fn request_auth_code(state: &AppState, email: &str) -> Result<HeadroomAuthCodeRequest, String> {
    let _ = state;
    let _ = email;
    Err(REMOTE_ACCOUNT_API_DISABLED_ERROR.into())
}

/// Test-only seam: `request_auth_code` against a parameterized base URL so a
/// canned-response test server can stand in for headroom-web.
pub(crate) fn request_auth_code_with_base_url(
    state: &AppState,
    email: &str,
    base_url: &str,
) -> Result<HeadroomAuthCodeRequest, String> {
    let trimmed = email.trim().to_ascii_lowercase();
    if trimmed.is_empty() || !trimmed.contains('@') {
        return Err("Enter a valid email address.".into());
    }

    let response = http_client()?
        .post(join_url(base_url, "desktop/auth/request_code"))
        .json(&RequestCodePayload {
            email: &trimmed,
            identity: IdentityPayload::for_state(state),
        })
        .send()
        .map_err(|err| {
            let msg = format!("Could not request sign-in code: {err}");
            if !is_transient_transport_error(&err) {
                sentry::capture_message(&msg, sentry::Level::Warning);
            }
            msg
        })?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let msg = format!("Could not request sign-in code (status {status}).");
        if status >= 500 {
            sentry::capture_message(&msg, sentry::Level::Error);
        }
        return Err(msg);
    }

    let body: RequestCodeResponse = response.json().map_err(|err| {
        let msg = format!("Could not parse sign-in response: {err}");
        sentry::capture_message(&msg, sentry::Level::Error);
        msg
    })?;

    Ok(HeadroomAuthCodeRequest {
        email: body.email,
        expires_in_seconds: body.expires_in_seconds.max(1).min(AUTH_CODE_EXPIRY_SECONDS),
    })
}

pub fn verify_auth_code(
    state: &AppState,
    email: &str,
    code: &str,
    invite_code: Option<&str>,
) -> Result<HeadroomPricingStatus, String> {
    let _ = (state, email, code, invite_code);
    Err(REMOTE_ACCOUNT_API_DISABLED_ERROR.into())
}

/// Test-only seam: `verify_auth_code` against a parameterized base URL so a
/// canned-response test server can stand in for headroom-web.
pub(crate) fn verify_auth_code_with_base_url(
    state: &AppState,
    email: &str,
    code: &str,
    invite_code: Option<&str>,
    base_url: &str,
) -> Result<HeadroomPricingStatus, String> {
    let trimmed_email = email.trim().to_ascii_lowercase();
    let trimmed_code = code.trim();
    if trimmed_email.is_empty() || !trimmed_email.contains('@') {
        return Err("Enter a valid email address.".into());
    }
    if trimmed_code.is_empty() {
        return Err("Enter the authentication code from your email.".into());
    }

    let response = http_client()?
        .post(join_url(base_url, "desktop/auth/verify_code"))
        .json(&VerifyCodePayload {
            email: &trimmed_email,
            code: trimmed_code,
            invite_code: invite_code.map(str::trim).filter(|value| !value.is_empty()),
            identity: IdentityPayload::for_state(state),
        })
        .send()
        .map_err(|err| format!("Could not verify sign-in code: {err}"))?;

    if !response.status().is_success() {
        return Err(format!(
            "Could not verify sign-in code (status {}).",
            response.status().as_u16()
        ));
    }

    let body: VerifyCodeResponse = response
        .json()
        .map_err(|err| format!("Could not parse verification response: {err}"))?;

    write_session_token(&body.session_token)?;

    let local_state = reconcile_local_state_with_server(state)?;
    let local_grace_ends_at = local_state.first_seen_at + Duration::hours(LOCAL_GRACE_PERIOD_HOURS);
    let claude = detect_claude_profile(state);
    let last_known_good_plan_tier = state.last_known_good_plan_tier();
    let account = remote_account_to_profile(body.account);
    let codex_plan = crate::client_adapters::is_codex_enabled().then(|| state.codex_plan_tier());
    let tier_mismatch = resolve_tier_mismatch(Some(&account), &claude, codex_plan);

    Ok(evaluate_pricing_status_with_mismatch(
        true,
        local_state.first_seen_at,
        local_grace_ends_at,
        Utc::now() < local_grace_ends_at,
        None,
        Some(account),
        claude,
        build_promo(body.active_percent_off, &body.pricing_ladder),
        last_known_good_plan_tier,
        tier_mismatch,
    ))
}

pub fn sign_out() -> Result<(), String> {
    clear_session_token()
}

pub fn activate_account(
    state: &AppState,
    lifetime_tokens_saved: u64,
) -> Result<HeadroomPricingStatus, String> {
    let _ = (state, lifetime_tokens_saved);
    Err(REMOTE_ACCOUNT_API_DISABLED_ERROR.into())
}

/// Test-only seam: `activate_account` against a parameterized base URL so a
/// canned-response test server can stand in for headroom-web.
pub(crate) fn activate_account_with_base_url(
    state: &AppState,
    lifetime_tokens_saved: u64,
    base_url: &str,
) -> Result<HeadroomPricingStatus, String> {
    reject_remote_services_in_local_only()?;
    let token = read_session_token()?
        .ok_or_else(|| "Sign in to Headroom before activating desktop access.".to_string())?;
    let identity = IdentityPayload::for_state(state);
    let builder = http_client()?
        .post(join_url(base_url, "desktop/account/activate"))
        .header("Authorization", format!("Bearer {token}"));
    let response = identity
        .apply_headers(builder)
        .json(&serde_json::json!({ "lifetime_tokens_saved": lifetime_tokens_saved }))
        .send()
        .map_err(|err| {
            let msg = format!("Could not activate Headroom desktop access: {err}");
            if !is_transient_transport_error(&err) {
                sentry::capture_message(&msg, sentry::Level::Warning);
            }
            msg
        })?;

    if response.status().as_u16() == 401 {
        clear_session_token()?;
        return Err("Your Headroom session expired. Sign in again.".into());
    }

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let msg = format!("Could not activate Headroom desktop access (status {status}).");
        if status >= 500 {
            sentry::capture_message(&msg, sentry::Level::Error);
        }
        return Err(msg);
    }

    let body: RemoteAccountEnvelope = response.json().map_err(|err| {
        let msg = format!("Could not parse Headroom activation response: {err}");
        sentry::capture_message(&msg, sentry::Level::Error);
        msg
    })?;
    let local_state = reconcile_local_state_with_server(state)?;
    let local_grace_ends_at = local_state.first_seen_at + Duration::hours(LOCAL_GRACE_PERIOD_HOURS);
    let claude = detect_claude_profile(state);
    let last_known_good_plan_tier = state.last_known_good_plan_tier();
    let account = remote_account_to_profile(body.account);
    let codex_plan = crate::client_adapters::is_codex_enabled().then(|| state.codex_plan_tier());
    let tier_mismatch = resolve_tier_mismatch(Some(&account), &claude, codex_plan);

    Ok(evaluate_pricing_status_with_mismatch(
        true,
        local_state.first_seen_at,
        local_grace_ends_at,
        Utc::now() < local_grace_ends_at,
        None,
        Some(account),
        claude,
        build_promo(body.active_percent_off, &body.pricing_ladder),
        last_known_good_plan_tier,
        tier_mismatch,
    ))
}

/// Fire-and-forget: reports a milestone to the server so it can trigger
/// the feedback email for users who were below the threshold at sign-up.
/// Silently no-ops if the user is not signed in or the request fails.
pub fn report_milestone(milestone_tokens_saved: u64) {
    let _ = milestone_tokens_saved;
}

pub fn create_checkout_session(
    subscription_tier: HeadroomSubscriptionTier,
    billing_period: BillingPeriod,
) -> Result<String, String> {
    let _ = (subscription_tier, billing_period);
    Err(REMOTE_ACCOUNT_API_DISABLED_ERROR.into())
}

/// Test-only seam: `create_checkout_session` against a parameterized base URL.
pub(crate) fn create_checkout_session_with_base_url(
    subscription_tier: HeadroomSubscriptionTier,
    billing_period: BillingPeriod,
    base_url: &str,
) -> Result<String, String> {
    reject_remote_services_in_local_only()?;
    let token = read_session_token()?
        .ok_or_else(|| "Sign in to Headroom before starting checkout.".to_string())?;
    let response = http_client()?
        .post(join_url(base_url, "desktop/checkout"))
        .header("Authorization", format!("Bearer {token}"))
        .json(&CheckoutSessionPayload {
            subscription_tier,
            billing_period,
        })
        .send()
        .map_err(|err| format!("Could not create checkout session: {err}"))?;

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
            .unwrap_or_else(|| format!("Could not create checkout session (status {status}).")));
    }

    response
        .json::<CheckoutSessionResponse>()
        .map_err(|err| format!("Could not parse checkout response: {err}"))
        // Only reached after local-only blocks remote billing calls (see
        // reject_remote_services_in_local_only).
        .and_then(|body| validate_payment_redirect_url(&body.url, &["buy.polar.sh"]))
}

pub fn change_subscription_plan(
    subscription_tier: HeadroomSubscriptionTier,
    billing_period: BillingPeriod,
) -> Result<(), String> {
    let _ = (subscription_tier, billing_period);
    Err(REMOTE_ACCOUNT_API_DISABLED_ERROR.into())
}

/// Test-only seam: `change_subscription_plan` against a parameterized base URL.
pub(crate) fn change_subscription_plan_with_base_url(
    subscription_tier: HeadroomSubscriptionTier,
    billing_period: BillingPeriod,
    base_url: &str,
) -> Result<(), String> {
    reject_remote_services_in_local_only()?;
    let token = read_session_token()?
        .ok_or_else(|| "Sign in to Headroom before changing your plan.".to_string())?;
    let response = http_client()?
        .post(join_url(base_url, "desktop/subscriptions/change_plan"))
        .header("Authorization", format!("Bearer {token}"))
        .json(&CheckoutSessionPayload {
            subscription_tier,
            billing_period,
        })
        .send()
        .map_err(|err| format!("Could not change subscription plan: {err}"))?;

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
            .unwrap_or_else(|| format!("Could not change subscription plan (status {status}).")));
    }

    Ok(())
}

pub fn reactivate_subscription() -> Result<(), String> {
    Err(REMOTE_ACCOUNT_API_DISABLED_ERROR.into())
}

pub(crate) fn reactivate_subscription_with_base_url(base_url: &str) -> Result<(), String> {
    reject_remote_services_in_local_only()?;
    let token = read_session_token()?
        .ok_or_else(|| "Sign in to Headroom before reactivating your plan.".to_string())?;
    let response = http_client()?
        .post(join_url(base_url, "desktop/subscriptions/reactivate"))
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .map_err(|err| format!("Could not reactivate subscription: {err}"))?;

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
            .unwrap_or_else(|| format!("Could not reactivate subscription (status {status}).")));
    }

    Ok(())
}

pub fn get_billing_portal_url(target: Option<String>) -> Result<String, String> {
    let _ = target;
    Err(REMOTE_ACCOUNT_API_DISABLED_ERROR.into())
}
