use std::path::PathBuf;

use chrono::{DateTime, Duration, Utc};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::device;
use crate::keychain;
use crate::local_mode;
use crate::models::{
    headroom_tier_for_claude_plan, headroom_tier_for_codex_plan, BillingPeriod,
    ClaudeAccountProfile, ClaudeAuthMethod, ClaudePlanTier, ClaudeUsage, ClaudeUsageWindow,
    CodexAccountProfile, CodexPlanTier, CodexRateLimitSnapshot, CodexUsage, HeadroomAccountProfile,
    HeadroomAuthCodeRequest, HeadroomPricingStatus, HeadroomSubscriptionTier, PricingCohort,
    PricingGateReason, TierMismatch, TierRecommendationSource,
};
use crate::state::AppState;
use crate::storage::{app_data_dir, config_file};

const SWITCHBOARD_ACCOUNT_KEYCHAIN_SERVICE: &str = "com.tarunagarwal.mac-ai-switchboard.account";
const SWITCHBOARD_ACCOUNT_COMPAT_KEYCHAIN_SERVICE: &str = "com.tarunagarwal.ai-switchboard.account";
const SWITCHBOARD_ACCOUNT_SESSION_ACCOUNT: &str = "session-token";
const LOCAL_ONLY_REMOTE_SERVICES_ERROR: &str =
    "Remote account and billing services are disabled in local-only mode.";
const REMOTE_ACCOUNT_API_DISABLED_ERROR: &str =
    "Remote account, billing, and paid plan APIs have been removed from AI Switchboard.";
const LOCAL_GRACE_PERIOD_HOURS: i64 = 72;
const TIER_MISMATCH_GRACE_DAYS: i64 = 14;
// Set to true in dev builds to skip sign-in requirement (indefinite trial)
#[cfg(debug_assertions)]
const INDEFINITE_TRIAL: bool = true;
const AUTH_CODE_EXPIRY_SECONDS: u64 = 900;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LocalPricingState {
    first_seen_at: DateTime<Utc>,
    #[serde(default)]
    reconcile_with_server: bool,
    #[serde(default)]
    mismatch_since: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityPayload {
    device_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    chopratejas_instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    claude_account_uuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    claude_email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    claude_plan_tier: Option<ClaudePlanTier>,
    /// Raw OAuth fields, forwarded verbatim so the server can audit which
    /// taxonomy strings we haven't enumerated yet (especially when the
    /// classified `claude_plan_tier` ends up `unknown`).
    #[serde(skip_serializing_if = "Option::is_none")]
    claude_organization_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    claude_rate_limit_tier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    claude_billing_type: Option<String>,
    // Codex identity, mirroring the Claude fields one-for-one. Sourced from
    // `~/.codex/auth.json` + the live access-token capture
    // (`detect_codex_profile`). Same audit rationale as the raw Claude fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    codex_account_uuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    codex_email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    codex_plan_tier: Option<CodexPlanTier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    codex_organization_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    codex_rate_limit_tier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    codex_billing_type: Option<String>,
    /// Highest Terms-of-Service version the user has accepted locally. Rides
    /// along on every grace/start so the server's device-keyed trial record
    /// captures acceptance. `None` (omitted) when nothing accepted yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    accepted_terms_version: Option<u32>,
}

/// Reqwest errors caused by the user's environment (offline, captive portal,
/// flaky DNS, slow network) rather than anything actionable on our side.
/// Filtering these out of Sentry keeps the activation alert signal-to-noise
/// high.
fn is_transient_transport_error(err: &reqwest::Error) -> bool {
    err.is_connect() || err.is_timeout() || err.is_request()
}

fn plan_tier_header_value(tier: &ClaudePlanTier) -> &'static str {
    match tier {
        ClaudePlanTier::Free => "free",
        ClaudePlanTier::Pro => "pro",
        ClaudePlanTier::Max5x => "max5x",
        ClaudePlanTier::Max20x => "max20x",
        ClaudePlanTier::Unknown => "unknown",
    }
}

impl IdentityPayload {
    fn for_state(state: &AppState) -> Self {
        let claude = state.cached_claude_profile();
        let codex = state.cached_codex_profile();
        let mut payload = Self::build(Some(&claude), codex.as_ref());
        let accepted = state.accepted_terms_version();
        payload.accepted_terms_version = (accepted > 0).then_some(accepted);
        payload
    }

    fn device_only() -> Self {
        Self::build(None, None)
    }

    fn build(claude: Option<&ClaudeAccountProfile>, codex: Option<&CodexAccountProfile>) -> Self {
        let device = device::current();
        Self {
            device_id: device.machine_id_digest,
            chopratejas_instance_id: device.chopratejas_instance_id,
            claude_account_uuid: claude.and_then(|p| p.account_uuid.clone()),
            claude_email: claude.and_then(|p| p.email.clone()),
            claude_plan_tier: claude.map(|p| p.plan_tier.clone()),
            claude_organization_type: claude.and_then(|p| p.organization_type.clone()),
            claude_rate_limit_tier: claude.and_then(|p| p.rate_limit_tier.clone()),
            claude_billing_type: claude.and_then(|p| p.billing_type.clone()),
            codex_account_uuid: codex.and_then(|p| p.account_uuid.clone()),
            codex_email: codex.and_then(|p| p.email.clone()),
            codex_plan_tier: codex.and_then(|p| p.plan_tier),
            codex_organization_type: codex.and_then(|p| p.organization_type.clone()),
            codex_rate_limit_tier: codex.and_then(|p| p.rate_limit_tier.clone()),
            codex_billing_type: codex.and_then(|p| p.billing_type.clone()),
            accepted_terms_version: None,
        }
    }

    fn apply_headers(
        &self,
        mut builder: reqwest::blocking::RequestBuilder,
    ) -> reqwest::blocking::RequestBuilder {
        builder = builder.header("X-Headroom-App-Version", env!("CARGO_PKG_VERSION"));
        builder = builder.header("X-Headroom-Device-Id", &self.device_id);
        if let Some(value) = self.chopratejas_instance_id.as_deref() {
            builder = builder.header("X-Headroom-Chopratejas-Id", value);
        }
        if let Some(value) = self.claude_account_uuid.as_deref() {
            builder = builder.header("X-Headroom-Claude-Uuid", value);
        }
        if let Some(value) = self.claude_email.as_deref() {
            builder = builder.header("X-Headroom-Claude-Email", value);
        }
        if let Some(tier) = self.claude_plan_tier.as_ref() {
            builder = builder.header("X-Headroom-Claude-Plan", plan_tier_header_value(tier));
        }
        if let Some(value) = self.claude_organization_type.as_deref() {
            builder = builder.header("X-Headroom-Claude-Organization-Type", value);
        }
        if let Some(value) = self.claude_rate_limit_tier.as_deref() {
            builder = builder.header("X-Headroom-Claude-Rate-Limit-Tier", value);
        }
        if let Some(value) = self.claude_billing_type.as_deref() {
            builder = builder.header("X-Headroom-Claude-Billing-Type", value);
        }
        if let Some(value) = self.codex_account_uuid.as_deref() {
            builder = builder.header("X-Headroom-Codex-Uuid", value);
        }
        if let Some(value) = self.codex_email.as_deref() {
            builder = builder.header("X-Headroom-Codex-Email", value);
        }
        if let Some(tier) = self.codex_plan_tier.as_ref() {
            builder = builder.header("X-Headroom-Codex-Plan", tier.as_header_str());
        }
        if let Some(value) = self.codex_organization_type.as_deref() {
            builder = builder.header("X-Headroom-Codex-Organization-Type", value);
        }
        if let Some(value) = self.codex_rate_limit_tier.as_deref() {
            builder = builder.header("X-Headroom-Codex-Rate-Limit-Tier", value);
        }
        if let Some(value) = self.codex_billing_type.as_deref() {
            builder = builder.header("X-Headroom-Codex-Billing-Type", value);
        }
        if let Some(version) = self.accepted_terms_version {
            builder = builder.header("X-Headroom-Terms-Version", version.to_string());
        }
        builder
    }
}

mod http;
mod identity;
mod plans;
mod pricing_gate;
mod profile_parse;
mod remote_account;

pub(crate) use http::*;
pub(crate) use identity::*;
pub(crate) use plans::*;
pub(crate) use pricing_gate::*;
pub(crate) use profile_parse::*;
pub(crate) use remote_account::*;

#[cfg(test)]
#[path = "pricing_tests.rs"]
mod tests;
