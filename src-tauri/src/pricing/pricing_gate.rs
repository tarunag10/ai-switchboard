use super::*;

pub(crate) fn paid_plan_gate(
    tier: &ClaudePlanTier,
    weekly_utilization_pct: Option<f64>,
    invite_bonus_percent: f64,
) -> PaidPlanGate {
    let pricing = pricing_policy_for_plan(tier);
    let bonus = invite_bonus_percent.clamp(0.0, 50.0);
    let nudge_threshold_percent = pricing
        .as_ref()
        .map(|policy| policy.nudge_thresholds_percent[0]);
    let effective_nudge_thresholds_percent: Option<Vec<f64>> = pricing.as_ref().map(|policy| {
        policy
            .nudge_thresholds_percent
            .iter()
            .map(|n| n + bonus)
            .collect()
    });
    let disable_threshold_percent = pricing
        .as_ref()
        .map(|policy| policy.disable_threshold_percent);
    let effective_disable_threshold_percent = pricing.as_ref().map(|policy| {
        (policy.disable_threshold_percent + invite_bonus_percent)
            .min(policy.disable_threshold_percent + 50.0)
    });
    let recommended_subscription_tier = pricing
        .as_ref()
        .map(|policy| policy.recommended_tier.clone());

    let mut optimization_allowed = true;
    let mut should_nudge = false;
    let mut nudge_level: u8 = 0;
    let mut gate_reason = None;
    let gate_message: String;

    if let (Some(weekly_usage), Some(nudges), Some(disable)) = (
        weekly_utilization_pct,
        effective_nudge_thresholds_percent.as_ref(),
        effective_disable_threshold_percent,
    ) {
        if weekly_usage >= disable {
            optimization_allowed = false;
            gate_reason = Some(PricingGateReason::WeeklyUsageLimitReached);
            gate_message = format!(
                "The Headroom engine is paused because you've reached {:.1}% of weekly Claude usage. Upgrade to raise your limit.",
                weekly_usage
            );
        } else {
            nudge_level = nudges.iter().filter(|t| weekly_usage >= **t).count() as u8;
            should_nudge = nudge_level > 0;
            gate_message = if should_nudge {
                format_nudge_message(weekly_usage, disable, nudge_level)
            } else {
                format!(
                    "Headroom is active. It will start nudging at {:.1}% and pause at {:.1}% of weekly Claude usage for your detected plan.",
                    nudges[0], disable
                )
            };
        }
    } else {
        gate_message = "Headroom is active. Send a Claude Code message through Headroom to sync your current weekly usage and pricing threshold.".into();
    }

    PaidPlanGate {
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
    }
}

pub(crate) fn plan_tier_display(tier: &ClaudePlanTier) -> &'static str {
    match tier {
        ClaudePlanTier::Free => "Free",
        ClaudePlanTier::Pro => "Pro",
        ClaudePlanTier::Max5x => "Max x5",
        ClaudePlanTier::Max20x => "Max x20",
        ClaudePlanTier::Unknown => "Unknown",
    }
}

pub(crate) fn format_nudge_message(weekly_usage: f64, disable: f64, level: u8) -> String {
    match level {
        1 => format!(
            "You're at {:.1}% of weekly Claude usage. Upgrade Headroom to keep optimization through {:.1}% — invites also raise your limit.",
            weekly_usage, disable
        ),
        2 => format!(
            "You're at {:.1}% of weekly Claude usage. Headroom pauses at {:.1}% on the free plan — upgrade now to keep going.",
            weekly_usage, disable
        ),
        _ => format!(
            "You're at {:.1}% of weekly Claude usage. Headroom will pause at {:.1}% — upgrade now to avoid losing optimization.",
            weekly_usage, disable
        ),
    }
}

pub fn detect_claude_profile(state: &AppState) -> ClaudeAccountProfile {
    state.cached_claude_profile()
}

/// Decode a JWT's payload segment (no signature verification) into JSON. Codex
/// id/access tokens are base64url without padding; tolerate either form.
pub(crate) fn decode_jwt_payload(token: &str) -> Option<serde_json::Value> {
    use base64::Engine;
    let payload_b64 = token.split('.').nth(1)?;
    let trimmed = payload_b64.trim_end_matches('=');
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(trimmed)
        .ok()?;
    serde_json::from_slice(&decoded).ok()
}

/// Codex billing-type derivation, mirroring Claude's raw `billing_type` slot.
/// Free/Unknown carry nothing; paid personal plans are `"subscription"`; org
/// seats report the plan string so the server can distinguish Business seats.
pub(crate) fn codex_billing_type(plan: &CodexPlanTier, has_org: bool) -> Option<String> {
    match plan {
        CodexPlanTier::Free | CodexPlanTier::Unknown => None,
        CodexPlanTier::Team
        | CodexPlanTier::Business
        | CodexPlanTier::SelfServeBusinessUsageBased
        | CodexPlanTier::Enterprise
        | CodexPlanTier::EnterpriseCbpUsageBased
        | CodexPlanTier::Edu => Some(plan.as_header_str().to_string()),
        CodexPlanTier::Go | CodexPlanTier::Plus | CodexPlanTier::Pro => Some(if has_org {
            plan.as_header_str().to_string()
        } else {
            "subscription".to_string()
        }),
    }
}

/// Build a [`CodexAccountProfile`] from `~/.codex/auth.json`. `plan_tier` and
/// `account_uuid` are also available from live traffic (`state.codex_plan_tier`
/// + the access-token bearer), so this prefers a live, classified plan tier
/// over the on-disk id_token when present. `email` and `organization_type` only
/// exist in the id_token, so they require the file. Returns `None` only when
/// nothing at all is known (no file and no live capture).
pub fn detect_codex_profile(state: &AppState) -> Option<CodexAccountProfile> {
    let live_tier = state.codex_plan_tier();
    let path = dirs::home_dir()?.join(".codex").join("auth.json");
    let on_disk = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok());

    // No file: fall back to whatever the live access-token decode captured.
    let Some(root) = on_disk else {
        if matches!(live_tier, CodexPlanTier::Unknown) {
            return None;
        }
        return Some(CodexAccountProfile {
            plan_tier: Some(live_tier),
            plan_detection_source: Some("access_token".to_string()),
            ..Default::default()
        });
    };

    let tokens = root.get("tokens");
    let id_token = tokens
        .and_then(|t| t.get("id_token"))
        .and_then(|v| v.as_str());
    let payload = id_token.and_then(decode_jwt_payload);
    let auth = payload
        .as_ref()
        .and_then(|p| p.get("https://api.openai.com/auth"));

    let email = payload
        .as_ref()
        .and_then(|p| p.get("email"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let account_uuid = auth
        .and_then(|a| a.get("chatgpt_account_id"))
        .and_then(|v| v.as_str())
        .or_else(|| {
            tokens
                .and_then(|t| t.get("account_id"))
                .and_then(|v| v.as_str())
        })
        .map(str::to_string);

    let organization_type = auth
        .and_then(|a| a.get("organizations"))
        .and_then(|v| v.as_array())
        .and_then(|orgs| orgs.first())
        .and_then(|o| o.get("role"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    // Prefer the live, classified tier; fall back to the id_token claim.
    let (plan_tier, source) = if !matches!(live_tier, CodexPlanTier::Unknown) {
        (live_tier, "access_token")
    } else {
        let claim = auth
            .and_then(|a| a.get("chatgpt_plan_type"))
            .and_then(|v| v.as_str())
            .map(CodexPlanTier::from_claim);
        match claim {
            Some(tier) => (tier, "id_token"),
            None => (CodexPlanTier::Unknown, "none"),
        }
    };

    let billing_type = codex_billing_type(&plan_tier, organization_type.is_some());

    Some(CodexAccountProfile {
        email,
        account_uuid,
        plan_tier: Some(plan_tier),
        organization_type,
        rate_limit_tier: None,
        billing_type,
        plan_detection_source: Some(source.to_string()),
    })
}

/// Result of a live profile detection. `error_is_transient` is true when the
/// fetch failed for a reason that clears itself once a fresh bearer flows
/// through the proxy (stale-token 401/403, 5xx, or a network blip), signalling
/// the caller to keep serving the last known-good profile rather than flashing
/// a banner.
pub struct ProfileDetection {
    pub profile: ClaudeAccountProfile,
    pub error_is_transient: bool,
}

pub fn detect_claude_profile_uncached(state: &AppState) -> ProfileDetection {
    let Some(token) = state.current_bearer_token() else {
        // No token yet — proxy hasn't seen a request through. Return a minimal
        // profile so the app can show "send a message first" messaging.
        return ProfileDetection {
            profile: ClaudeAccountProfile {
                auth_method: ClaudeAuthMethod::Unknown,
                email: None,
                display_name: None,
                account_uuid: None,
                organization_uuid: None,
                billing_type: None,
                account_created_at: None,
                subscription_created_at: None,
                has_extra_usage_enabled: false,
                plan_tier: ClaudePlanTier::Unknown,
                plan_detection_source: None,
                organization_type: None,
                rate_limit_tier: None,
                weekly_utilization_pct: None,
                five_hour_utilization_pct: None,
                extra_usage_monthly_limit: None,
                profile_fetch_error: None,
            },
            error_is_transient: false,
        };
    };

    let (profile, profile_fetch_error, error_is_transient) = match fetch_oauth_profile(&token) {
        Ok(p) => (Some(p), None, false),
        Err(err) => (None, Some(err.message), err.transient),
    };
    let usage = fetch_claude_usage(state).ok();

    let (plan_tier, plan_detection_source) = if let Some(ref p) = profile {
        detect_plan_tier_from_profile(p)
    } else {
        (ClaudePlanTier::Unknown, None)
    };

    // Persist the classifier output when it carries real signal so the
    // pricing gate can fall back to it next time Anthropic returns a sparse
    // profile and we'd otherwise classify as Unknown. The helper filters
    // Unknown internally.
    state.record_known_good_plan_tier(&plan_tier);

    let detected = ClaudeAccountProfile {
        auth_method: ClaudeAuthMethod::ClaudeAiOauth,
        email: profile.as_ref().and_then(|p| p.account.email.clone()),
        display_name: profile
            .as_ref()
            .and_then(|p| p.account.display_name.clone()),
        account_uuid: profile.as_ref().and_then(|p| p.account.uuid.clone()),
        organization_uuid: profile
            .as_ref()
            .and_then(|p| p.organization.as_ref().and_then(|o| o.uuid.clone())),
        billing_type: profile
            .as_ref()
            .and_then(|p| p.organization.as_ref().and_then(|o| o.billing_type.clone())),
        account_created_at: profile.as_ref().and_then(|p| p.account.created_at),
        subscription_created_at: profile.as_ref().and_then(|p| {
            p.organization
                .as_ref()
                .and_then(|o| o.subscription_created_at)
        }),
        has_extra_usage_enabled: profile
            .as_ref()
            .and_then(|p| p.organization.as_ref().map(|o| o.has_extra_usage_enabled))
            .unwrap_or(false),
        plan_tier,
        plan_detection_source,
        organization_type: profile.as_ref().and_then(|p| {
            p.organization
                .as_ref()
                .and_then(|o| o.organization_type.clone())
        }),
        rate_limit_tier: profile.as_ref().and_then(|p| {
            p.organization
                .as_ref()
                .and_then(|o| o.rate_limit_tier.clone())
        }),
        weekly_utilization_pct: usage
            .as_ref()
            .and_then(|u| u.seven_day.as_ref().map(|w| w.utilization)),
        five_hour_utilization_pct: usage
            .as_ref()
            .and_then(|u| u.five_hour.as_ref().map(|w| w.utilization)),
        extra_usage_monthly_limit: usage
            .as_ref()
            .and_then(|u| u.extra_usage.as_ref().and_then(|e| e.monthly_limit)),
        profile_fetch_error,
    };

    ProfileDetection {
        profile: detected,
        error_is_transient,
    }
}

/// Failure from the OAuth profile fetch. `transient` marks the conditions
/// that resolve on their own once a fresh bearer flows through the proxy
/// (network blip, 5xx, or a 401/403 from a stale captured token during the
/// token-rotation gap). Callers suppress the banner for transient errors and
/// keep serving the last known-good profile instead.
pub(crate) struct ProfileFetchError {
    pub(crate) message: String,
    pub(crate) transient: bool,
}

pub(crate) fn fetch_oauth_profile(token: &str) -> Result<ClaudeOauthProfile, ProfileFetchError> {
    let response = http_client()
        .map_err(|message| ProfileFetchError {
            message,
            transient: true,
        })?
        .get("https://api.anthropic.com/api/oauth/profile")
        .header("Authorization", format!("Bearer {token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("Content-Type", "application/json")
        .send()
        .map_err(|_| ProfileFetchError {
            message: "Couldn't reach Anthropic to refresh your Claude plan. Check your internet \
                      connection and we'll try again shortly."
                .to_string(),
            transient: true,
        })?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let (message, transient) = if status >= 500 {
            (
                format!(
                    "Anthropic is having trouble serving your Claude plan right now (HTTP \
                     {status}). We'll keep trying."
                ),
                true,
            )
        } else if status == 401 || status == 403 {
            (
                "Anthropic rejected our request for your Claude plan. Try signing out of Claude \
                 Code and back in."
                    .to_string(),
                true,
            )
        } else {
            (
                format!(
                    "Anthropic returned an unexpected response for your Claude plan (HTTP \
                     {status}). We'll try again shortly."
                ),
                false,
            )
        };
        return Err(ProfileFetchError { message, transient });
    }

    let body: serde_json::Value = response.json().map_err(|err| {
        sentry::capture_message(
            &format!("Could not parse Claude OAuth profile: {err}"),
            sentry::Level::Error,
        );
        ProfileFetchError {
            message: "We couldn't read the response from Anthropic for your Claude plan. Please \
                      report this if it keeps happening."
                .to_string(),
            transient: false,
        }
    })?;

    parse_oauth_profile_value(&body).ok_or_else(|| ProfileFetchError {
        message: "Anthropic's response didn't include your Claude account details. Please report \
                  this if it keeps happening."
            .to_string(),
        transient: false,
    })
}
