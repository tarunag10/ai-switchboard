use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRouteInput {
    pub(crate) client: String,
    pub(crate) task: String,
    pub(crate) requested_model: String,
    pub(crate) cheap_model: String,
    pub(crate) capable_model: String,
    pub(crate) enabled: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ModelRoutingStage {
    #[default]
    Observe,
    UserApproved,
    AutomaticAllowlisted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingThresholds {
    pub(crate) minimum_sample_size: u64,
    pub(crate) maximum_success_regression_bps: u32,
    pub(crate) maximum_quality_regression_bps: u32,
    pub(crate) minimum_cost_improvement_bps: u32,
    pub(crate) maximum_rework_rate_bps: u32,
    pub(crate) maximum_latency_regression_ms: u64,
}

impl Default for ModelRoutingThresholds {
    fn default() -> Self {
        Self {
            minimum_sample_size: 100,
            maximum_success_regression_bps: 100,
            maximum_quality_regression_bps: 100,
            minimum_cost_improvement_bps: 1_000,
            maximum_rework_rate_bps: 500,
            maximum_latency_regression_ms: 50,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingExperimentPolicy {
    pub(crate) global_enabled: bool,
    pub(crate) stage: ModelRoutingStage,
    pub(crate) disabled_clients: Vec<String>,
    pub(crate) automatic_task_allowlist: Vec<String>,
    pub(crate) thresholds: ModelRoutingThresholds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingPolicyPreset {
    pub(crate) schema_version: u32,
    pub(crate) preset_id: String,
    pub(crate) label: String,
    pub(crate) description: String,
    pub(crate) policy: ModelRoutingExperimentPolicy,
    pub(crate) routing_mode: String,
    pub(crate) provider_traffic: String,
    pub(crate) writes_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingEffectiveStageReceipt {
    pub(crate) configured_stage: ModelRoutingStage,
    pub(crate) effective_stage: String,
    pub(crate) automatic_routing: String,
    pub(crate) reason: String,
}

impl Default for ModelRoutingExperimentPolicy {
    fn default() -> Self {
        Self {
            global_enabled: true,
            stage: ModelRoutingStage::Observe,
            disabled_clients: Vec::new(),
            automatic_task_allowlist: Vec::new(),
            thresholds: ModelRoutingThresholds::default(),
        }
    }
}

pub(crate) fn all_model_routing_policy_presets() -> Vec<ModelRoutingPolicyPreset> {
    let observe = ModelRoutingExperimentPolicy::default();
    let paused = ModelRoutingExperimentPolicy {
        global_enabled: false,
        ..ModelRoutingExperimentPolicy::default()
    };
    vec![
        ModelRoutingPolicyPreset {
            schema_version: 1,
            preset_id: "observe-baseline".into(),
            label: "Observe baseline".into(),
            description: "Load the default evidence-collection draft. It remains observe-only until explicitly saved.".into(),
            policy: observe,
            routing_mode: "observe_only".into(),
            provider_traffic: "none".into(),
            writes_enabled: false,
        },
        ModelRoutingPolicyPreset {
            schema_version: 1,
            preset_id: "pause-experiments".into(),
            label: "Pause experiments".into(),
            description: "Load a draft that disables routing experiments while retaining default safety thresholds. Save explicitly to persist it.".into(),
            policy: paused,
            routing_mode: "observe_only".into(),
            provider_traffic: "none".into(),
            writes_enabled: false,
        },
    ]
}

pub(crate) fn effective_stage_receipt(
    policy: &ModelRoutingExperimentPolicy,
) -> Result<ModelRoutingEffectiveStageReceipt, String> {
    validate_experiment_policy(policy)?;
    Ok(ModelRoutingEffectiveStageReceipt {
        configured_stage: policy.stage,
        effective_stage: "observe".into(),
        automatic_routing: "observe_only".into(),
        reason: if policy.stage == ModelRoutingStage::Observe {
            "Evidence collection is active; no model route is executed automatically.".into()
        } else {
            "This stage is configuration only. The current completion path remains observe-only until trusted completion evidence is wired.".into()
        },
    })
}

pub(crate) fn load_model_routing_experiment_policy() -> ModelRoutingExperimentPolicy {
    let path = config_file(&app_data_dir(), "model-routing-experiment-policy.json");
    let Ok(raw) = std::fs::read(&path) else {
        return ModelRoutingExperimentPolicy::default();
    };
    serde_json::from_slice::<ModelRoutingExperimentPolicy>(&raw)
        .ok()
        .filter(|policy| validate_experiment_policy(policy).is_ok())
        .unwrap_or_default()
}

pub(crate) fn save_model_routing_experiment_policy(
    policy: &ModelRoutingExperimentPolicy,
) -> Result<ModelRoutingExperimentPolicy, String> {
    validate_experiment_policy(policy)?;
    let path = config_file(&app_data_dir(), "model-routing-experiment-policy.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create model-routing policy directory: {error}"))?;
    }
    let bytes = serde_json::to_vec_pretty(policy)
        .map_err(|error| format!("serialize model-routing policy: {error}"))?;
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, bytes)
        .map_err(|error| format!("write model-routing policy: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("secure model-routing policy: {error}"))?;
    }
    std::fs::rename(&temporary, &path)
        .map_err(|error| format!("replace model-routing policy: {error}"))?;
    Ok(policy.clone())
}

pub(super) fn validate_experiment_policy(
    policy: &ModelRoutingExperimentPolicy,
) -> Result<(), String> {
    let thresholds = &policy.thresholds;
    if thresholds.maximum_success_regression_bps > 10_000
        || thresholds.maximum_quality_regression_bps > 10_000
        || thresholds.minimum_cost_improvement_bps > 10_000
        || thresholds.maximum_rework_rate_bps > 10_000
        || thresholds.minimum_sample_size == 0
    {
        return Err("model-routing thresholds must use a positive sample size and basis points from 0 to 10000".to_string());
    }
    for (label, values) in [
        ("disabled client", &policy.disabled_clients),
        ("automatic task class", &policy.automatic_task_allowlist),
    ] {
        if values.len() > 64
            || values
                .iter()
                .any(|value| value.trim().is_empty() || value.len() > 64)
        {
            return Err(format!(
                "{label} entries must contain 1 to 64 short identifiers"
            ));
        }
        let unique = values
            .iter()
            .map(|value| value.trim().to_ascii_lowercase())
            .collect::<BTreeSet<_>>();
        if unique.len() != values.len() {
            return Err(format!("{label} entries must be unique"));
        }
    }
    Ok(())
}

pub(super) fn validate_model_routing_policy_preset(
    preset: &ModelRoutingPolicyPreset,
) -> Result<(), String> {
    if preset.schema_version != 1
        || preset.preset_id.trim().is_empty()
        || preset.preset_id.len() > 64
        || preset.label.trim().is_empty()
        || preset.label.len() > 96
        || preset.description.trim().is_empty()
        || preset.description.len() > 256
        || preset.routing_mode != "observe_only"
        || preset.provider_traffic != "none"
        || preset.writes_enabled
        || preset.policy.stage != ModelRoutingStage::Observe
    {
        return Err(
            "model-routing policy preset violates the observe-only draft boundary".to_string(),
        );
    }
    validate_experiment_policy(&preset.policy)
}
