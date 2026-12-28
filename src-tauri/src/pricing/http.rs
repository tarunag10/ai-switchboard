use super::*;

pub(crate) fn http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|err| format!("Could not build HTTP client: {err}"))
}

pub(crate) fn api_url(path: &str) -> String {
    join_url("", path)
}

pub(crate) fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

pub(crate) fn non_empty_string(value: String) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub(crate) const NUDGE_THRESHOLDS_PERCENT: [f64; 3] = [25.0, 35.0, 45.0];
// Max tiers pause at 25% (vs 50% for Pro), so their nudges sit below that
// cutoff to keep the warn-then-pause cadence instead of pausing with no notice.
pub(crate) const MAX_TIER_NUDGE_THRESHOLDS_PERCENT: [f64; 3] = [10.0, 15.0, 20.0];

#[derive(Debug, Clone)]
pub(crate) struct PricingPolicy {
    pub(crate) nudge_thresholds_percent: [f64; 3],
    pub(crate) disable_threshold_percent: f64,
    pub(crate) recommended_tier: HeadroomSubscriptionTier,
}

pub(crate) fn pricing_policy_for_plan(plan: &ClaudePlanTier) -> Option<PricingPolicy> {
    match plan {
        ClaudePlanTier::Free => None,
        ClaudePlanTier::Pro => Some(PricingPolicy {
            nudge_thresholds_percent: NUDGE_THRESHOLDS_PERCENT,
            disable_threshold_percent: 50.0,
            recommended_tier: HeadroomSubscriptionTier::Pro,
        }),
        ClaudePlanTier::Max5x => Some(PricingPolicy {
            nudge_thresholds_percent: MAX_TIER_NUDGE_THRESHOLDS_PERCENT,
            disable_threshold_percent: 25.0,
            recommended_tier: HeadroomSubscriptionTier::Max5x,
        }),
        ClaudePlanTier::Max20x => Some(PricingPolicy {
            nudge_thresholds_percent: MAX_TIER_NUDGE_THRESHOLDS_PERCENT,
            disable_threshold_percent: 25.0,
            recommended_tier: HeadroomSubscriptionTier::Max20x,
        }),
        ClaudePlanTier::Unknown => None,
    }
}
