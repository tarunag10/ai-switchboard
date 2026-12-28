use super::*;

fn input() -> ModelRouteInput {
    ModelRouteInput {
        client: "codex".to_string(),
        task: "format imports and lint".to_string(),
        requested_model: "frontier".to_string(),
        cheap_model: "fast/local".to_string(),
        capable_model: "frontier".to_string(),
        enabled: true,
    }
}

#[test]
fn defaults_to_observation_and_records_proposal_separately_from_actual() {
    let decision = decide_model_route(&input());
    assert_eq!(decision.selected_model, "fast/local");
    assert_eq!(decision.actual_model, "frontier");
    assert!(decision.observe_only);
    assert_eq!(decision.stage, ModelRoutingStage::Observe);
    assert!(decision
        .reasons
        .iter()
        .any(|reason| reason == "task_class=formatting"));
    assert_eq!(decision.baseline_model, "frontier");
    assert_eq!(decision.candidate_model, "fast/local");
    assert_eq!(
        ModelRoutingExperimentPolicy::default()
            .thresholds
            .minimum_sample_size,
        100
    );
}

#[test]
fn completion_handle_input_rejects_invalid_or_ambiguous_route_identity() {
    let mut invalid = input();
    invalid.client = " \n".to_string();
    assert!(validate_completion_handle_input(&invalid).is_err());

    let mut ambiguous = input();
    ambiguous.capable_model = ambiguous.cheap_model.clone();
    let error = validate_completion_handle_input(&ambiguous)
        .expect_err("identical experiment models must be rejected");
    assert!(error.contains("distinct cheap and capable models"));
}

#[test]
fn completion_handles_are_unique_and_use_monotonic_expiry() {
    let now = chrono::Utc::now();
    let (first, pending) = new_completion_handle(decide_model_route(&input()), now);
    let (second, _) = new_completion_handle(decide_model_route(&input()), now);
    assert_ne!(first.handle_id, second.handle_id);
    assert!(pending.expires_monotonic > std::time::Instant::now());
    assert_eq!(first.decision.actual_model, input().requested_model);
    assert!(chrono::DateTime::parse_from_rfc3339(&first.expires_at).is_ok());
}

fn completion() -> ModelRoutingCompletionEvidence {
    ModelRoutingCompletionEvidence {
        run_id: "run-1".to_string(),
        captured_at: "2026-08-21T00:00:00Z".to_string(),
        succeeded: true,
        successful_task_cost_microunits: Some(100),
        quality_score_bps: Some(9_500),
        latency_ms: 120,
        follow_up_rework: Some(false),
    }
}

#[test]
fn completed_route_adapter_builds_redacted_baseline_observation() {
    let decision = decide_model_route(&input());
    let observation = observation_from_completed_route(&decision, completion()).unwrap();
    assert_eq!(observation.arm, ModelRoutingEvidenceArm::Baseline);
    assert_eq!(observation.task_class, "formatting");
    assert_eq!(observation.baseline_model, "frontier");
    assert_eq!(observation.candidate_model, "fast/local");
    assert_eq!(observation.successful_task_cost_microunits, Some(100));
}

#[test]
fn completed_route_adapter_requires_explicit_quality_rework_and_cost_contract() {
    let decision = decide_model_route(&input());

    let mut missing_quality = completion();
    missing_quality.quality_score_bps = None;
    assert!(observation_from_completed_route(&decision, missing_quality)
        .unwrap_err()
        .contains("explicit quality"));

    let mut missing_rework = completion();
    missing_rework.follow_up_rework = None;
    assert!(observation_from_completed_route(&decision, missing_rework)
        .unwrap_err()
        .contains("explicit rework"));

    let mut missing_cost = completion();
    missing_cost.successful_task_cost_microunits = None;
    assert!(observation_from_completed_route(&decision, missing_cost).is_err());

    let mut failed_with_cost = completion();
    failed_with_cost.succeeded = false;
    assert!(observation_from_completed_route(&decision, failed_with_cost).is_err());

    let mut invalid_quality = completion();
    invalid_quality.quality_score_bps = Some(10_001);
    assert!(observation_from_completed_route(&decision, invalid_quality)
        .unwrap_err()
        .contains("basis points"));
}

#[test]
fn completed_route_adapter_rejects_unknown_actual_model() {
    let mut decision = decide_model_route(&input());
    decision.actual_model = "unregistered-model".to_string();
    assert!(observation_from_completed_route(&decision, completion())
        .unwrap_err()
        .contains("baseline or candidate"));
}

#[test]
fn completed_route_adapter_rejects_invalid_context_identity_and_latency() {
    let decision = decide_model_route(&input());

    let mut missing_run_id = completion();
    missing_run_id.run_id = "  ".to_string();
    assert!(observation_from_completed_route(&decision, missing_run_id)
        .unwrap_err()
        .contains("run identifier"));

    let mut invalid_timestamp = completion();
    invalid_timestamp.captured_at = "\u{0000}".to_string();
    assert!(
        observation_from_completed_route(&decision, invalid_timestamp)
            .unwrap_err()
            .contains("capture timestamp")
    );

    let mut invalid_task_class = completion();
    let mut invalid_decision = decision.clone();
    invalid_decision.task_class = "\n".to_string();
    assert!(
        observation_from_completed_route(&invalid_decision, invalid_task_class)
            .unwrap_err()
            .contains("task class")
    );

    let mut oversized_latency = completion();
    oversized_latency.latency_ms = i64::MAX as u64 + 1;
    assert!(
        observation_from_completed_route(&decision, oversized_latency)
            .unwrap_err()
            .contains("latency")
    );
}

#[test]
fn user_approved_stage_never_routes_without_current_approval() {
    let policy = ModelRoutingExperimentPolicy {
        stage: ModelRoutingStage::UserApproved,
        ..Default::default()
    };
    assert!(decide_model_route_experiment(&input(), &policy, false, None).observe_only);
    let approved = decide_model_route_experiment(&input(), &policy, true, None);
    assert!(!approved.observe_only);
    assert_eq!(approved.actual_model, "fast/local");
}

#[test]
fn automatic_stage_requires_allowlist_and_all_benchmark_thresholds() {
    let policy = ModelRoutingExperimentPolicy {
        stage: ModelRoutingStage::AutomaticAllowlisted,
        automatic_task_allowlist: vec!["formatting".to_string()],
        ..Default::default()
    };
    let passing = ModelRoutingBenchmarkEvidence {
        sample_size: 100,
        baseline_successes: 98,
        candidate_successes: 98,
        baseline_average_success_cost_microunits: 1_000,
        candidate_average_success_cost_microunits: 700,
        baseline_quality_score_bps: 9_800,
        candidate_quality_score_bps: 9_800,
        baseline_p95_latency_ms: 800,
        candidate_p95_latency_ms: 820,
        follow_up_rework_rate_bps: 300,
    };
    let decision = decide_model_route_experiment(&input(), &policy, false, Some(&passing));
    assert!(!decision.observe_only);
    assert!(decision.evidence.as_ref().unwrap().passed);

    let failing = ModelRoutingBenchmarkEvidence {
        candidate_successes: 80,
        ..passing
    };
    let decision = decide_model_route_experiment(&input(), &policy, false, Some(&failing));
    assert!(decision.observe_only);
    assert_eq!(decision.reason, "automatic_thresholds_failed");
}

#[test]
fn automatic_allowlist_normalizes_case_and_whitespace() {
    let policy = ModelRoutingExperimentPolicy {
        stage: ModelRoutingStage::AutomaticAllowlisted,
        automatic_task_allowlist: vec!["  FoRmAtTiNg  ".to_string()],
        ..Default::default()
    };
    let evidence = ModelRoutingBenchmarkEvidence {
        sample_size: 100,
        baseline_successes: 98,
        candidate_successes: 98,
        baseline_average_success_cost_microunits: 1_000,
        candidate_average_success_cost_microunits: 700,
        baseline_quality_score_bps: 9_800,
        candidate_quality_score_bps: 9_800,
        baseline_p95_latency_ms: 800,
        candidate_p95_latency_ms: 820,
        follow_up_rework_rate_bps: 300,
    };
    let decision = decide_model_route_experiment(&input(), &policy, false, Some(&evidence));
    assert!(!decision.observe_only);
    assert_eq!(decision.reason, "automatic_allowlisted");
}

#[test]
fn global_and_per_client_kill_switches_preserve_requested_model() {
    let global = ModelRoutingExperimentPolicy {
        global_enabled: false,
        stage: ModelRoutingStage::AutomaticAllowlisted,
        ..Default::default()
    };
    assert_eq!(
        decide_model_route_experiment(&input(), &global, true, None).actual_model,
        "frontier"
    );
    let client = ModelRoutingExperimentPolicy {
        disabled_clients: vec!["CODEX".to_string()],
        stage: ModelRoutingStage::UserApproved,
        ..Default::default()
    };
    assert_eq!(
        decide_model_route_experiment(&input(), &client, true, None).reason,
        "client_routing_disabled"
    );

    let whitespace_client = ModelRoutingExperimentPolicy {
        disabled_clients: vec!["  codex  ".to_string()],
        stage: ModelRoutingStage::UserApproved,
        ..Default::default()
    };
    assert_eq!(
        decide_model_route_experiment(&input(), &whitespace_client, true, None).reason,
        "client_routing_disabled"
    );
}

#[test]
fn rework_can_erase_savings_and_block_automatic_routing() {
    let evidence = ModelRoutingBenchmarkEvidence {
        sample_size: 100,
        baseline_successes: 98,
        candidate_successes: 98,
        baseline_average_success_cost_microunits: 1_000,
        candidate_average_success_cost_microunits: 500,
        baseline_quality_score_bps: 9_800,
        candidate_quality_score_bps: 9_800,
        baseline_p95_latency_ms: 800,
        candidate_p95_latency_ms: 820,
        follow_up_rework_rate_bps: 900,
    };
    let assessment = assess_evidence(&evidence, &ModelRoutingThresholds::default());
    assert_eq!(assessment.cost_improvement_bps, 5_000);
    assert!(!assessment.passed);
    assert!(assessment.explanation.contains("rework_bps=900/500"));
}

#[test]
fn quality_and_latency_regressions_block_automatic_routing() {
    let evidence = ModelRoutingBenchmarkEvidence {
        sample_size: 100,
        baseline_successes: 100,
        candidate_successes: 100,
        baseline_average_success_cost_microunits: 1_000,
        candidate_average_success_cost_microunits: 500,
        baseline_quality_score_bps: 10_000,
        candidate_quality_score_bps: 9_700,
        baseline_p95_latency_ms: 800,
        candidate_p95_latency_ms: 900,
        follow_up_rework_rate_bps: 0,
    };
    let assessment = assess_evidence(&evidence, &ModelRoutingThresholds::default());
    assert_eq!(assessment.quality_regression_bps, 300);
    assert_eq!(assessment.latency_regression_ms, 100);
    assert!(!assessment.passed);
    assert!(assessment
        .explanation
        .contains("quality_regression_bps=300/100"));
    assert!(assessment
        .explanation
        .contains("latency_regression_ms=100/50"));
}

#[test]
fn automatic_routing_rejects_impossible_benchmark_counts() {
    let policy = ModelRoutingExperimentPolicy {
        stage: ModelRoutingStage::AutomaticAllowlisted,
        automatic_task_allowlist: vec!["formatting".to_string()],
        ..Default::default()
    };
    let evidence = ModelRoutingBenchmarkEvidence {
        sample_size: 10,
        baseline_successes: 11,
        candidate_successes: 10,
        baseline_average_success_cost_microunits: 1,
        candidate_average_success_cost_microunits: 1,
        baseline_quality_score_bps: 10_000,
        candidate_quality_score_bps: 10_000,
        baseline_p95_latency_ms: 1,
        candidate_p95_latency_ms: 1,
        follow_up_rework_rate_bps: 0,
    };
    let decision = decide_model_route_experiment(&input(), &policy, false, Some(&evidence));
    assert!(decision.observe_only);
    assert_eq!(decision.reason, "automatic_evidence_invalid");
    assert!(decision.evidence.is_none());
}

#[test]
fn automatic_routing_rejects_zero_success_arms_even_with_costs() {
    let policy = ModelRoutingExperimentPolicy {
        stage: ModelRoutingStage::AutomaticAllowlisted,
        automatic_task_allowlist: vec!["formatting".to_string()],
        ..Default::default()
    };
    let evidence = ModelRoutingBenchmarkEvidence {
        sample_size: 100,
        baseline_successes: 0,
        candidate_successes: 0,
        baseline_average_success_cost_microunits: 1_000,
        candidate_average_success_cost_microunits: 500,
        baseline_quality_score_bps: 10_000,
        candidate_quality_score_bps: 10_000,
        baseline_p95_latency_ms: 800,
        candidate_p95_latency_ms: 800,
        follow_up_rework_rate_bps: 0,
    };
    let decision = decide_model_route_experiment(&input(), &policy, false, Some(&evidence));
    assert!(decision.observe_only);
    assert_eq!(decision.reason, "automatic_evidence_invalid");
}

#[test]
fn latency_regression_does_not_wrap_for_large_unsigned_values() {
    let evidence = ModelRoutingBenchmarkEvidence {
        sample_size: 1,
        baseline_successes: 1,
        candidate_successes: 1,
        baseline_average_success_cost_microunits: 1,
        candidate_average_success_cost_microunits: 1,
        baseline_quality_score_bps: 10_000,
        candidate_quality_score_bps: 10_000,
        baseline_p95_latency_ms: u64::MAX,
        candidate_p95_latency_ms: 0,
        follow_up_rework_rate_bps: 0,
    };
    let assessment = assess_evidence(&evidence, &ModelRoutingThresholds::default());
    assert_eq!(assessment.latency_regression_ms, -i64::MAX);
}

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
