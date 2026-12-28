use super::evidence::*;
use super::policy::*;
use super::*;

pub(crate) fn bounded_task_class(task: &str) -> &'static str {
    let task = task.to_ascii_lowercase();
    if task.contains("format") || task.contains("lint") {
        "formatting"
    } else if task == "commit_message" || task.contains("commit message") {
        "commit_message"
    } else if task.contains("rename") || task.contains("typo") {
        "rename"
    } else if task == "diff_summary"
        || task.contains("summarize diff")
        || task.contains("diff summary")
    {
        "diff_summary"
    } else {
        "general"
    }
}

pub(super) fn is_low_risk_task_class(task_class: &str) -> bool {
    matches!(
        task_class,
        "formatting" | "commit_message" | "rename" | "diff_summary"
    )
}

pub(super) fn candidate_reason(task_class: &str) -> &'static str {
    if is_low_risk_task_class(task_class) {
        "trivial_task_candidate"
    } else {
        "capable_model_candidate"
    }
}

pub(crate) fn assess_evidence(
    evidence: &ModelRoutingBenchmarkEvidence,
    thresholds: &ModelRoutingThresholds,
) -> ModelRoutingEvidenceAssessment {
    let baseline_success_bps = rate_bps(evidence.baseline_successes, evidence.sample_size);
    let candidate_success_bps = rate_bps(evidence.candidate_successes, evidence.sample_size);
    let success_regression_bps = baseline_success_bps.saturating_sub(candidate_success_bps);
    let quality_regression_bps = evidence
        .baseline_quality_score_bps
        .saturating_sub(evidence.candidate_quality_score_bps)
        as i32;
    let cost_improvement_bps = if evidence.baseline_average_success_cost_microunits == 0 {
        0
    } else {
        let delta = evidence.baseline_average_success_cost_microunits as i128
            - evidence.candidate_average_success_cost_microunits as i128;
        ((delta * 10_000) / evidence.baseline_average_success_cost_microunits as i128)
            .clamp(i32::MIN as i128, i32::MAX as i128) as i32
    };
    let enough_samples = evidence.sample_size >= thresholds.minimum_sample_size;
    let success_ok = success_regression_bps <= thresholds.maximum_success_regression_bps as i32;
    let quality_ok = quality_regression_bps <= thresholds.maximum_quality_regression_bps as i32;
    let cost_ok = cost_improvement_bps >= thresholds.minimum_cost_improvement_bps as i32;
    let latency_regression_ms =
        if evidence.candidate_p95_latency_ms >= evidence.baseline_p95_latency_ms {
            (evidence.candidate_p95_latency_ms - evidence.baseline_p95_latency_ms)
                .min(i64::MAX as u64) as i64
        } else {
            -(evidence
                .baseline_p95_latency_ms
                .saturating_sub(evidence.candidate_p95_latency_ms)
                .min(i64::MAX as u64) as i64)
        };
    let latency_ok = latency_regression_ms <= thresholds.maximum_latency_regression_ms as i64;
    let rework_ok = evidence.follow_up_rework_rate_bps <= thresholds.maximum_rework_rate_bps;
    let passed = enough_samples && success_ok && quality_ok && cost_ok && latency_ok && rework_ok;
    let explanation = format!(
        "benchmark_gate: samples={}/{} success_regression_bps={}/{} quality_regression_bps={}/{} cost_improvement_bps={}/{} latency_regression_ms={}/{} rework_bps={}/{} passed={passed}",
        evidence.sample_size,
        thresholds.minimum_sample_size,
        success_regression_bps,
        thresholds.maximum_success_regression_bps,
        quality_regression_bps,
        thresholds.maximum_quality_regression_bps,
        cost_improvement_bps,
        thresholds.minimum_cost_improvement_bps,
        latency_regression_ms,
        thresholds.maximum_latency_regression_ms,
        evidence.follow_up_rework_rate_bps,
        thresholds.maximum_rework_rate_bps,
    );
    ModelRoutingEvidenceAssessment {
        success_regression_bps,
        quality_regression_bps,
        cost_improvement_bps,
        latency_regression_ms,
        follow_up_rework_rate_bps: evidence.follow_up_rework_rate_bps,
        passed,
        explanation,
    }
}

pub(super) fn validate_benchmark_evidence(
    evidence: &ModelRoutingBenchmarkEvidence,
) -> Result<(), String> {
    if evidence.sample_size == 0 {
        return Err("benchmark_evidence_invalid: sample_size must be positive".to_string());
    }
    if evidence.baseline_successes > evidence.sample_size
        || evidence.candidate_successes > evidence.sample_size
    {
        return Err("benchmark_evidence_invalid: successes cannot exceed sample_size".to_string());
    }
    if evidence.baseline_successes == 0 || evidence.candidate_successes == 0 {
        return Err(
            "benchmark_evidence_invalid: each arm requires at least one successful task"
                .to_string(),
        );
    }
    if evidence.baseline_quality_score_bps > 10_000
        || evidence.candidate_quality_score_bps > 10_000
        || evidence.follow_up_rework_rate_bps > 10_000
    {
        return Err(
            "benchmark_evidence_invalid: basis-point metrics must be at most 10000".to_string(),
        );
    }
    Ok(())
}

pub(super) fn rate_bps(successes: u64, sample_size: u64) -> i32 {
    if sample_size == 0 {
        0
    } else {
        ((successes.min(sample_size) as u128 * 10_000) / sample_size as u128) as i32
    }
}
