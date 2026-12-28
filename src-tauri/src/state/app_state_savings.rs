use super::*;

impl AppState {
    pub fn record_measured_addon_attribution(
        &self,
        source: SavingsAttributionSource,
        label: &str,
        baseline_tokens: u64,
        optimized_tokens: u64,
        request_delta: usize,
        detail: impl Into<String>,
        measurement_id: &str,
        measurement_provenance: Option<crate::models::MeasuredAddonProvenance>,
    ) -> Result<()> {
        if !matches!(
            source,
            SavingsAttributionSource::Caveman
                | SavingsAttributionSource::Ponytail
                | SavingsAttributionSource::Markitdown
        ) {
            return Err(anyhow!(
                "measured add-on attribution only supports Caveman, Ponytail, and MarkItDown"
            ));
        }
        if baseline_tokens <= optimized_tokens || request_delta == 0 {
            return Err(anyhow!(
                "measured attribution requires a positive before/after token delta and request count"
            ));
        }
        let measurement_id = measurement_id.trim();
        if measurement_id.is_empty()
            || measurement_id.len() > 128
            || measurement_id.chars().any(char::is_control)
        {
            return Err(anyhow!(
                "measured attribution requires a stable measurement ID"
            ));
        }
        if let Some(provenance) = &measurement_provenance {
            for (label, value) in [
                ("session ID", provenance.session_id.as_deref()),
                ("provider", provenance.provider.as_deref()),
                ("model", provenance.model.as_deref()),
                (
                    "baseline timestamp",
                    provenance.baseline_observed_at.as_deref(),
                ),
                (
                    "optimized timestamp",
                    provenance.optimized_observed_at.as_deref(),
                ),
            ] {
                if let Some(value) = value {
                    if value.trim().is_empty()
                        || value != value.trim()
                        || value.len() > 256
                        || value.chars().any(char::is_control)
                    {
                        return Err(anyhow!(
                            "measured attribution has invalid {label} provenance"
                        ));
                    }
                }
            }
        }
        let detail = detail.into();
        if detail.trim().is_empty() {
            return Err(anyhow!(
                "measured attribution requires explicit baseline and optimized evidence"
            ));
        }

        let delta_tokens = baseline_tokens.saturating_sub(optimized_tokens);
        let event = SavingsAttributionEvent {
            schema_version: 1,
            id: Uuid::new_v4().to_string(),
            observed_at: Utc::now(),
            scope: SavingsAttributionScope::Session,
            source,
            confidence: SavingsAttributionConfidence::Measured,
            delta_tokens_saved: delta_tokens,
            delta_usd: 0.0,
            total_tokens_sent: optimized_tokens,
            request_delta,
            evidence: vec![format!(
                "{label} measured {delta_tokens} saved tokens from {baseline_tokens} before to {optimized_tokens} after. {}",
                detail.trim()
            )],
            measurement_id: Some(measurement_id.to_string()),
            measurement_provenance,
        };

        self.append_savings_attribution(&event)
    }

    pub fn headroom_provider_billed_for_xray(&self) -> Option<(Option<u64>, Option<u64>)> {
        self.cached_headroom_stats().map(|stats| {
            (
                stats.session_total_tokens_sent,
                stats.session_estimated_tokens_saved,
            )
        })
    }

    pub fn headroom_content_class_for_xray(
        &self,
    ) -> Option<crate::state::ContentClassCompressionStats> {
        self.cached_headroom_stats()
            .map(|stats| stats.content_class)
    }

    pub fn record_provider_billed_counterfactual(
        &self,
        request: crate::provider_billed_counterfactual::ProviderBilledCounterfactualRequest,
    ) -> Result<(), String> {
        let event = crate::provider_billed_counterfactual::build_provider_billed_attribution_event(
            &request,
        )
        .map_err(|error| format!("{error:?}"))?;
        self.append_savings_attribution(&event)
            .map_err(|error| error.to_string())
    }
}
