use super::*;

#[test]
fn observation_record_keeps_proposal_actual_model_and_task_outcome() {
    let decision = decide_model_route(&input());
    let record = record_model_routing_outcome(
        &decision,
        ModelRoutingTaskOutcome {
            succeeded: true,
            successful_task_cost_microunits: Some(725),
            follow_up_rework: false,
        },
    );
    assert_eq!(record.proposed_model, "fast/local");
    assert_eq!(record.actual_model, "frontier");
    assert!(record.outcome.succeeded);
    assert_eq!(record.outcome.successful_task_cost_microunits, Some(725));
}

#[test]
fn evidence_aggregation_is_deterministic_and_redacted() {
    let samples = vec![
        ModelRoutingEvidenceSample {
            task_class: "low_risk".to_string(),
            baseline_model: "frontier".to_string(),
            candidate_model: "fast/local".to_string(),
            arm: ModelRoutingEvidenceArm::Baseline,
            succeeded: true,
            successful_task_cost_microunits: Some(1_000),
            quality_score_bps: 9_900,
            latency_ms: 800,
            follow_up_rework: false,
        },
        ModelRoutingEvidenceSample {
            task_class: "low_risk".to_string(),
            baseline_model: "frontier".to_string(),
            candidate_model: "fast/local".to_string(),
            arm: ModelRoutingEvidenceArm::Candidate,
            succeeded: true,
            successful_task_cost_microunits: Some(700),
            quality_score_bps: 9_850,
            latency_ms: 780,
            follow_up_rework: false,
        },
    ];
    let evidence = aggregate_model_routing_evidence(&samples, "low_risk").unwrap();
    assert_eq!(evidence.sample_size, 1);
    assert_eq!(evidence.candidate_average_success_cost_microunits, 700);
    assert_eq!(evidence.candidate_p95_latency_ms, 780);
    assert_eq!(evidence.follow_up_rework_rate_bps, 0);
}

#[test]
fn evidence_aggregation_canonicalizes_task_and_model_identity_whitespace() {
    let samples = vec![
        ModelRoutingEvidenceSample {
            task_class: " Low_Risk ".to_string(),
            baseline_model: " frontier ".to_string(),
            candidate_model: " fast/local ".to_string(),
            arm: ModelRoutingEvidenceArm::Baseline,
            succeeded: true,
            successful_task_cost_microunits: Some(1_000),
            quality_score_bps: 9_900,
            latency_ms: 800,
            follow_up_rework: false,
        },
        ModelRoutingEvidenceSample {
            task_class: "low_risk".to_string(),
            baseline_model: "frontier".to_string(),
            candidate_model: "fast/local".to_string(),
            arm: ModelRoutingEvidenceArm::Candidate,
            succeeded: true,
            successful_task_cost_microunits: Some(700),
            quality_score_bps: 9_850,
            latency_ms: 780,
            follow_up_rework: false,
        },
    ];
    assert!(aggregate_model_routing_evidence(&samples, " LOW_RISK ").is_ok());
}

#[test]
fn evidence_aggregation_rejects_mixed_or_incomplete_samples() {
    let mixed = ModelRoutingEvidenceSample {
        task_class: "high_risk".to_string(),
        baseline_model: "frontier".to_string(),
        candidate_model: "fast/local".to_string(),
        arm: ModelRoutingEvidenceArm::Candidate,
        succeeded: true,
        successful_task_cost_microunits: Some(700),
        quality_score_bps: 9_850,
        latency_ms: 780,
        follow_up_rework: false,
    };
    assert!(aggregate_model_routing_evidence(&[mixed], "low_risk").is_err());

    let incomplete = ModelRoutingEvidenceSample {
        task_class: "low_risk".to_string(),
        baseline_model: "frontier".to_string(),
        candidate_model: "fast/local".to_string(),
        arm: ModelRoutingEvidenceArm::Baseline,
        succeeded: true,
        successful_task_cost_microunits: None,
        quality_score_bps: 9_850,
        latency_ms: 780,
        follow_up_rework: false,
    };
    assert!(aggregate_model_routing_evidence(&[incomplete], "low_risk").is_err());

    let mismatched = ModelRoutingEvidenceSample {
        task_class: "low_risk".to_string(),
        baseline_model: "frontier".to_string(),
        candidate_model: "another/local".to_string(),
        arm: ModelRoutingEvidenceArm::Candidate,
        succeeded: true,
        successful_task_cost_microunits: Some(700),
        quality_score_bps: 9_850,
        latency_ms: 780,
        follow_up_rework: false,
    };
    let baseline = ModelRoutingEvidenceSample {
        task_class: "low_risk".to_string(),
        baseline_model: "frontier".to_string(),
        candidate_model: "fast/local".to_string(),
        arm: ModelRoutingEvidenceArm::Baseline,
        succeeded: true,
        successful_task_cost_microunits: Some(1_000),
        quality_score_bps: 9_900,
        latency_ms: 800,
        follow_up_rework: false,
    };
    assert!(aggregate_model_routing_evidence(&[baseline, mismatched], "low_risk").is_err());
}

#[test]
fn extreme_candidate_cost_fails_closed_instead_of_wrapping_positive() {
    let evidence = ModelRoutingBenchmarkEvidence {
        sample_size: 100,
        baseline_successes: 100,
        candidate_successes: 100,
        baseline_average_success_cost_microunits: 1,
        candidate_average_success_cost_microunits: u64::MAX,
        baseline_quality_score_bps: 10_000,
        candidate_quality_score_bps: 10_000,
        baseline_p95_latency_ms: 1,
        candidate_p95_latency_ms: 1,
        follow_up_rework_rate_bps: 0,
    };
    let assessment = assess_evidence(&evidence, &ModelRoutingThresholds::default());
    assert_eq!(assessment.cost_improvement_bps, i32::MIN);
    assert!(!assessment.passed);
}

#[test]
fn persisted_policy_validation_rejects_invalid_thresholds_and_duplicate_clients() {
    let invalid_threshold = ModelRoutingExperimentPolicy {
        thresholds: ModelRoutingThresholds {
            maximum_success_regression_bps: 10_001,
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(validate_experiment_policy(&invalid_threshold).is_err());

    let duplicate_client = ModelRoutingExperimentPolicy {
        disabled_clients: vec!["codex".to_string(), "CODEX".to_string()],
        ..Default::default()
    };
    assert!(validate_experiment_policy(&duplicate_client).is_err());
}

#[test]
fn policy_presets_are_observe_only_unsaved_drafts() {
    let presets = all_model_routing_policy_presets();
    assert_eq!(presets.len(), 2);
    assert!(presets.iter().all(|preset| {
        validate_model_routing_policy_preset(preset).is_ok()
            && preset.policy.stage == ModelRoutingStage::Observe
            && preset.routing_mode == "observe_only"
            && preset.provider_traffic == "none"
            && !preset.writes_enabled
    }));
    let receipt = effective_stage_receipt(&presets[1].policy).expect("project effective stage");
    assert_eq!(receipt.effective_stage, "observe");
    assert_eq!(receipt.automatic_routing, "observe_only");
}
