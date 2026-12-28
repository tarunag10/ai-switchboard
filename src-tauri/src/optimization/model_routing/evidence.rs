use super::helpers::*;
use super::policy::*;
use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingBenchmarkEvidence {
    pub(crate) sample_size: u64,
    pub(crate) baseline_successes: u64,
    pub(crate) candidate_successes: u64,
    pub(crate) baseline_average_success_cost_microunits: u64,
    pub(crate) candidate_average_success_cost_microunits: u64,
    pub(crate) baseline_quality_score_bps: u32,
    pub(crate) candidate_quality_score_bps: u32,
    pub(crate) baseline_p95_latency_ms: u64,
    pub(crate) candidate_p95_latency_ms: u64,
    pub(crate) follow_up_rework_rate_bps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingEvidenceAssessment {
    pub(crate) success_regression_bps: i32,
    pub(crate) quality_regression_bps: i32,
    pub(crate) cost_improvement_bps: i32,
    pub(crate) latency_regression_ms: i64,
    pub(crate) follow_up_rework_rate_bps: u32,
    pub(crate) passed: bool,
    pub(crate) explanation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRouteDecision {
    /// Proposed model. `actual_model` remains requested during observation.
    pub(crate) selected_model: String,
    pub(crate) actual_model: String,
    pub(crate) observe_only: bool,
    pub(crate) reason: String,
    pub(crate) reasons: Vec<String>,
    pub(crate) stage: ModelRoutingStage,
    pub(crate) task_class: String,
    pub(crate) baseline_model: String,
    pub(crate) candidate_model: String,
    pub(crate) evidence: Option<ModelRoutingEvidenceAssessment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingTaskOutcome {
    pub(crate) succeeded: bool,
    pub(crate) successful_task_cost_microunits: Option<u64>,
    pub(crate) follow_up_rework: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingExperimentRecord {
    pub(crate) task_class: String,
    pub(crate) proposed_model: String,
    pub(crate) actual_model: String,
    pub(crate) reason: String,
    pub(crate) observe_only: bool,
    pub(crate) outcome: ModelRoutingTaskOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ModelRoutingEvidenceArm {
    Baseline,
    Candidate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelRoutingEvidenceSample {
    pub(crate) task_class: String,
    pub(crate) baseline_model: String,
    pub(crate) candidate_model: String,
    pub(crate) arm: ModelRoutingEvidenceArm,
    pub(crate) succeeded: bool,
    pub(crate) successful_task_cost_microunits: Option<u64>,
    pub(crate) quality_score_bps: u32,
    pub(crate) latency_ms: u64,
    pub(crate) follow_up_rework: bool,
}

/// Metadata-only observation captured from a completed routing run. The run
/// identifier and model identities make reconciliation deterministic without
/// retaining request or response content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingEvidenceObservation {
    pub(crate) run_id: String,
    pub(crate) captured_at: String,
    pub(crate) task_class: String,
    pub(crate) arm: ModelRoutingEvidenceArm,
    pub(crate) baseline_model: String,
    pub(crate) candidate_model: String,
    pub(crate) succeeded: bool,
    pub(crate) successful_task_cost_microunits: Option<u64>,
    pub(crate) quality_score_bps: u32,
    pub(crate) latency_ms: u64,
    pub(crate) follow_up_rework: bool,
}

/// Content-free metrics supplied by a completed route. Quality, rework, and
/// successful-task cost are intentionally caller-provided: routing code must
/// never infer them from prompts, responses, token counts, or latency alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingCompletionEvidence {
    pub(crate) run_id: String,
    pub(crate) captured_at: String,
    pub(crate) succeeded: bool,
    pub(crate) successful_task_cost_microunits: Option<u64>,
    pub(crate) quality_score_bps: Option<u32>,
    pub(crate) latency_ms: u64,
    pub(crate) follow_up_rework: Option<bool>,
}

impl ModelRoutingEvidenceObservation {
    pub(crate) fn sample(&self) -> ModelRoutingEvidenceSample {
        ModelRoutingEvidenceSample {
            task_class: self.task_class.trim().to_ascii_lowercase(),
            baseline_model: self.baseline_model.trim().to_string(),
            candidate_model: self.candidate_model.trim().to_string(),
            arm: self.arm,
            succeeded: self.succeeded,
            successful_task_cost_microunits: self.successful_task_cost_microunits,
            quality_score_bps: self.quality_score_bps,
            latency_ms: self.latency_ms,
            follow_up_rework: self.follow_up_rework,
        }
    }
}

/// Build a redacted evidence observation from a completed route. This adapter
/// does not persist data or promote routing; callers must pass the returned
/// observation through the validated telemetry-store boundary.
pub(crate) fn observation_from_completed_route(
    decision: &ModelRouteDecision,
    completion: ModelRoutingCompletionEvidence,
) -> Result<ModelRoutingEvidenceObservation, String> {
    let valid_identifier = |value: &str| {
        let trimmed = value.trim();
        !trimmed.is_empty()
            && trimmed.len() <= 128
            && trimmed.chars().all(|character| !character.is_control())
    };
    if !valid_identifier(&completion.run_id) {
        return Err("completed route requires a valid run identifier".to_string());
    }
    if !valid_identifier(&completion.captured_at) {
        return Err("completed route requires a valid capture timestamp".to_string());
    }
    if !valid_identifier(&decision.task_class) {
        return Err("completed route requires a valid task class".to_string());
    }
    if completion.latency_ms > i64::MAX as u64 {
        return Err("completed route latency is out of range".to_string());
    }
    let arm = if decision.actual_model == decision.baseline_model {
        ModelRoutingEvidenceArm::Baseline
    } else if decision.actual_model == decision.candidate_model {
        ModelRoutingEvidenceArm::Candidate
    } else {
        return Err(
            "completed route model does not match baseline or candidate identity".to_string(),
        );
    };
    let quality_score_bps = completion
        .quality_score_bps
        .ok_or_else(|| "completed route requires an explicit quality score".to_string())?;
    let follow_up_rework = completion
        .follow_up_rework
        .ok_or_else(|| "completed route requires an explicit rework result".to_string())?;
    if quality_score_bps > 10_000 {
        return Err(
            "completed route quality score must be between 0 and 10000 basis points".to_string(),
        );
    }
    if completion.succeeded != completion.successful_task_cost_microunits.is_some() {
        return Err(
            "successful-task cost is required only for successful completed routes".to_string(),
        );
    }

    Ok(ModelRoutingEvidenceObservation {
        run_id: completion.run_id,
        captured_at: completion.captured_at,
        task_class: decision.task_class.clone(),
        arm,
        baseline_model: decision.baseline_model.clone(),
        candidate_model: decision.candidate_model.clone(),
        succeeded: completion.succeeded,
        successful_task_cost_microunits: completion.successful_task_cost_microunits,
        quality_score_bps,
        latency_ms: completion.latency_ms,
        follow_up_rework,
    })
}

/// Deterministically reconciles redacted, task-class-scoped observations into
/// the benchmark shape consumed by the routing promotion gate. It never
/// accepts prompts, outputs, credentials, or mixed task classes.
pub(crate) fn aggregate_model_routing_evidence(
    samples: &[ModelRoutingEvidenceSample],
    expected_task_class: &str,
) -> Result<ModelRoutingBenchmarkEvidence, String> {
    let expected = expected_task_class.trim().to_ascii_lowercase();
    if expected.is_empty() {
        return Err("model-routing evidence requires a task class".to_string());
    }
    if samples.is_empty() {
        return Err("model-routing evidence requires baseline and candidate samples".to_string());
    }

    let mut baseline = Vec::new();
    let mut candidate = Vec::new();
    let mut model_pair: Option<(String, String)> = None;
    for sample in samples {
        let task_class = sample.task_class.trim().to_ascii_lowercase();
        if task_class != expected {
            return Err("model-routing evidence cannot mix task classes".to_string());
        }
        let baseline_model = sample.baseline_model.trim();
        let candidate_model = sample.candidate_model.trim();
        if baseline_model.is_empty()
            || candidate_model.is_empty()
            || baseline_model == candidate_model
        {
            return Err("model-routing evidence requires distinct model identities".to_string());
        }
        if let Some((expected_baseline, expected_candidate)) = model_pair.as_ref() {
            if baseline_model != expected_baseline || candidate_model != expected_candidate {
                return Err("model-routing evidence cannot mix model identities".to_string());
            }
        } else {
            model_pair = Some((baseline_model.to_string(), candidate_model.to_string()));
        }
        if sample.quality_score_bps > 10_000 {
            return Err(
                "model-routing quality scores must be at most 10000 basis points".to_string(),
            );
        }
        match sample.arm {
            ModelRoutingEvidenceArm::Baseline => baseline.push(sample),
            ModelRoutingEvidenceArm::Candidate => candidate.push(sample),
        }
    }
    if baseline.len() != candidate.len() || baseline.is_empty() {
        return Err(
            "model-routing evidence requires equal non-zero baseline and candidate samples"
                .to_string(),
        );
    }

    fn success_count(samples: &[&ModelRoutingEvidenceSample]) -> u64 {
        samples.iter().filter(|sample| sample.succeeded).count() as u64
    }
    fn average_success_cost(samples: &[&ModelRoutingEvidenceSample]) -> Result<u64, String> {
        let successful = samples
            .iter()
            .filter(|sample| sample.succeeded)
            .collect::<Vec<_>>();
        if successful.is_empty() {
            return Err(
                "model-routing evidence requires a successful task cost in each arm".to_string(),
            );
        }
        let mut total = 0u64;
        for sample in &successful {
            let cost = sample
                .successful_task_cost_microunits
                .ok_or_else(|| "successful model-routing samples require a cost".to_string())?;
            total = total
                .checked_add(cost)
                .ok_or_else(|| "model-routing evidence cost total overflowed".to_string())?;
        }
        Ok(total / successful.len() as u64)
    }
    fn average_quality(samples: &[&ModelRoutingEvidenceSample]) -> u32 {
        let total: u64 = samples
            .iter()
            .map(|sample| sample.quality_score_bps as u64)
            .sum();
        (total / samples.len() as u64) as u32
    }
    fn p95_latency(samples: &[&ModelRoutingEvidenceSample]) -> u64 {
        let mut latencies = samples
            .iter()
            .map(|sample| sample.latency_ms)
            .collect::<Vec<_>>();
        latencies.sort_unstable();
        let index = ((latencies.len() * 95).div_ceil(100)).saturating_sub(1);
        latencies[index]
    }
    fn rework_rate(samples: &[&ModelRoutingEvidenceSample]) -> u32 {
        ((samples
            .iter()
            .filter(|sample| sample.follow_up_rework)
            .count() as u64
            * 10_000)
            / samples.len() as u64) as u32
    }

    Ok(ModelRoutingBenchmarkEvidence {
        sample_size: baseline.len() as u64,
        baseline_successes: success_count(&baseline),
        candidate_successes: success_count(&candidate),
        baseline_average_success_cost_microunits: average_success_cost(&baseline)?,
        candidate_average_success_cost_microunits: average_success_cost(&candidate)?,
        baseline_quality_score_bps: average_quality(&baseline),
        candidate_quality_score_bps: average_quality(&candidate),
        baseline_p95_latency_ms: p95_latency(&baseline),
        candidate_p95_latency_ms: p95_latency(&candidate),
        follow_up_rework_rate_bps: rework_rate(&candidate),
    })
}
