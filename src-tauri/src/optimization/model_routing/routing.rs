use super::evidence::*;
use super::helpers::*;
use super::policy::*;
use super::*;

pub(crate) fn record_model_routing_outcome(
    decision: &ModelRouteDecision,
    outcome: ModelRoutingTaskOutcome,
) -> ModelRoutingExperimentRecord {
    ModelRoutingExperimentRecord {
        task_class: decision.task_class.clone(),
        proposed_model: decision.selected_model.clone(),
        actual_model: decision.actual_model.clone(),
        reason: decision.reason.clone(),
        observe_only: decision.observe_only,
        outcome,
    }
}

pub(crate) fn decide_model_route(input: &ModelRouteInput) -> ModelRouteDecision {
    decide_model_route_experiment(input, &ModelRoutingExperimentPolicy::default(), false, None)
}

/// Deterministic routing promotion gate. It consumes no request content, model
/// output, or learned classifier: task classes and thresholds stay auditable.
pub(crate) fn decide_model_route_experiment(
    input: &ModelRouteInput,
    policy: &ModelRoutingExperimentPolicy,
    user_approved: bool,
    evidence: Option<&ModelRoutingBenchmarkEvidence>,
) -> ModelRouteDecision {
    let task_class = bounded_task_class(&input.task).to_string();
    let proposed_model = if is_low_risk_task_class(&task_class) {
        input.cheap_model.clone()
    } else {
        input.capable_model.clone()
    };
    let mut reasons = vec![format!("task_class={task_class}")];

    if !input.enabled || !policy.global_enabled {
        reasons.push("routing_disabled_globally".to_string());
        return decision(
            input,
            input.requested_model.clone(),
            true,
            "routing_disabled",
            reasons,
            policy,
            task_class,
            None,
        );
    }
    if policy
        .disabled_clients
        .iter()
        .any(|client| client.trim().eq_ignore_ascii_case(&input.client))
    {
        reasons.push(format!("routing_disabled_for_client={}", input.client));
        return decision(
            input,
            input.requested_model.clone(),
            true,
            "client_routing_disabled",
            reasons,
            policy,
            task_class,
            None,
        );
    }

    match policy.stage {
        ModelRoutingStage::Observe => {
            reasons.push(format!("proposed_model={proposed_model}"));
            reasons.push(format!("actual_model={}", input.requested_model));
            decision(
                input,
                proposed_model,
                true,
                candidate_reason(&task_class),
                reasons,
                policy,
                task_class,
                None,
            )
        }
        ModelRoutingStage::UserApproved => {
            if !user_approved {
                reasons.push("user_approval_required".to_string());
                return decision(
                    input,
                    proposed_model,
                    true,
                    "awaiting_user_approval",
                    reasons,
                    policy,
                    task_class,
                    None,
                );
            }
            reasons.push("user_approved_route".to_string());
            decision(
                input,
                proposed_model,
                false,
                "user_approved",
                reasons,
                policy,
                task_class,
                None,
            )
        }
        ModelRoutingStage::AutomaticAllowlisted => {
            if !policy
                .automatic_task_allowlist
                .iter()
                .any(|allowed| allowed.trim().eq_ignore_ascii_case(&task_class))
            {
                reasons.push("task_class_not_allowlisted".to_string());
                return decision(
                    input,
                    proposed_model,
                    true,
                    "automatic_task_not_allowlisted",
                    reasons,
                    policy,
                    task_class,
                    None,
                );
            }
            let Some(evidence) = evidence else {
                reasons.push("benchmark_evidence_missing".to_string());
                return decision(
                    input,
                    proposed_model,
                    true,
                    "automatic_evidence_missing",
                    reasons,
                    policy,
                    task_class,
                    None,
                );
            };
            if let Err(reason) = validate_benchmark_evidence(evidence) {
                reasons.push(reason);
                return decision(
                    input,
                    proposed_model,
                    true,
                    "automatic_evidence_invalid",
                    reasons,
                    policy,
                    task_class,
                    None,
                );
            }
            let assessment = assess_evidence(evidence, &policy.thresholds);
            reasons.push(assessment.explanation.clone());
            if !assessment.passed {
                return decision(
                    input,
                    proposed_model,
                    true,
                    "automatic_thresholds_failed",
                    reasons,
                    policy,
                    task_class,
                    Some(assessment),
                );
            }
            reasons.push("automatic_route_benchmark_gate_passed".to_string());
            decision(
                input,
                proposed_model,
                false,
                "automatic_allowlisted",
                reasons,
                policy,
                task_class,
                Some(assessment),
            )
        }
    }
}

pub(super) fn decision(
    input: &ModelRouteInput,
    proposed_model: String,
    observe_only: bool,
    reason: &str,
    reasons: Vec<String>,
    policy: &ModelRoutingExperimentPolicy,
    task_class: String,
    evidence: Option<ModelRoutingEvidenceAssessment>,
) -> ModelRouteDecision {
    ModelRouteDecision {
        actual_model: if observe_only {
            input.requested_model.clone()
        } else {
            proposed_model.clone()
        },
        selected_model: proposed_model.clone(),
        observe_only,
        reason: reason.to_string(),
        reasons,
        stage: policy.stage,
        task_class,
        baseline_model: input.requested_model.clone(),
        candidate_model: proposed_model.clone(),
        evidence,
    }
}
