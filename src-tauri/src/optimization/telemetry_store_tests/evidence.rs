use super::*;

#[test]
fn model_routing_evidence_round_trips_and_exports_observe_only_artifact() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());

    reset_for_tests();
    for arm in [
        ModelRoutingEvidenceArm::Baseline,
        ModelRoutingEvidenceArm::Candidate,
    ] {
        record_model_routing_evidence(&ModelRoutingEvidenceObservation {
            run_id: "run-1".to_string(),
            captured_at: chrono::Utc::now().to_rfc3339(),
            task_class: " Formatting ".to_string(),
            arm,
            baseline_model: "frontier".to_string(),
            candidate_model: "fast/local".to_string(),
            succeeded: true,
            successful_task_cost_microunits: Some(if arm == ModelRoutingEvidenceArm::Baseline {
                1000
            } else {
                700
            }),
            quality_score_bps: 9800,
            latency_ms: if arm == ModelRoutingEvidenceArm::Baseline {
                800
            } else {
                820
            },
            follow_up_rework: false,
        });
    }

    let artifact = export_model_routing_evidence("run-1", "formatting").expect("exported evidence");
    assert_eq!(artifact.evidence_class, "local_runtime_observation");
    assert_eq!(artifact.baseline.sample_count, 1);
    assert_eq!(artifact.baseline.successful_task_count, 1);
    assert_eq!(artifact.candidate.successful_task_count, 1);
    assert_eq!(artifact.candidate.successful_task_cost_micros, 700);
    assert!(!artifact.promotion_eligible);
    assert_eq!(artifact.provenance.task_class, "formatting");
    assert_eq!(artifact.provenance.cost_attribution, "local_estimate");
    assert_eq!(artifact.provenance.provider_id, None);
    let serialized = serde_json::to_value(&artifact).expect("serialized evidence");
    assert_eq!(serialized["evidenceClass"], "local_runtime_observation");
    assert_eq!(serialized["promotionEligible"], false);
    assert!(serialized["baseline"]["successfulTaskCostMicros"].is_number());

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}

fn native_router_completion_fixture() -> (ModelRouteDecision, ModelRoutingEvidenceObservation) {
    let captured_at = chrono::Utc::now().to_rfc3339();
    (
        ModelRouteDecision {
            selected_model: "fast/local".to_string(),
            actual_model: "frontier".to_string(),
            observe_only: true,
            reason: "candidate_observed".to_string(),
            reasons: vec!["task_class=formatting".to_string()],
            stage: ModelRoutingStage::Observe,
            task_class: "formatting".to_string(),
            baseline_model: "frontier".to_string(),
            candidate_model: "fast/local".to_string(),
            evidence: None,
        },
        ModelRoutingEvidenceObservation {
            run_id: "routing-run-fixture".to_string(),
            captured_at,
            task_class: "formatting".to_string(),
            arm: ModelRoutingEvidenceArm::Baseline,
            baseline_model: "frontier".to_string(),
            candidate_model: "fast/local".to_string(),
            succeeded: true,
            successful_task_cost_microunits: Some(1_000),
            quality_score_bps: 9_800,
            latency_ms: 800,
            follow_up_rework: false,
        },
    )
}

#[test]
fn native_router_completion_creates_one_durable_content_free_reference() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());
    reset_for_tests();
    let (decision, observation) = native_router_completion_fixture();

    let reference = record_model_routing_completion(&observation, &decision)
        .expect("native completion should persist a receipt");
    assert!(reference.decision_id.starts_with("routing-decision-"));
    assert_eq!(reference.routing_mode, "observe_only");
    assert_eq!(reference.task_class, "formatting");
    assert!(reference.evidence_digest.starts_with("sha256:"));
    let serialized = serde_json::to_string(&reference).expect("serialize reference");
    assert!(!serialized.contains("candidate_observed"));
    assert!(!serialized.contains("task_class=formatting"));

    let resolved = resolve_model_routing_decision_reference(&reference.decision_id)
        .expect("durable reference should resolve after its transaction closes");
    assert_eq!(resolved, reference);
    assert_eq!(
        list_model_routing_decision_references().expect("bounded native list"),
        vec![reference]
    );

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}

#[test]
fn native_router_completion_does_not_mint_a_reference_when_evidence_insert_fails() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());
    reset_for_tests();
    let (decision, observation) = native_router_completion_fixture();
    record_model_routing_evidence(&observation)
        .expect("diagnostic evidence can exist without a receipt");

    let error = record_model_routing_completion(&observation, &decision)
        .expect_err("duplicate evidence must roll back the reference transaction");
    assert!(error.contains("duplicate"));
    assert!(list_model_routing_decision_references()
        .expect("reference list after failed transaction")
        .is_empty());

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}

#[test]
fn native_router_reference_fails_closed_when_evidence_or_digest_is_tampered() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());
    reset_for_tests();
    let (decision, observation) = native_router_completion_fixture();
    let reference = record_model_routing_completion(&observation, &decision)
        .expect("native completion should persist a receipt");

    let conn = open_connection_for_tests().expect("open telemetry database");
    conn.execute(
        "UPDATE model_routing_decision_references SET evidence_digest = ?1 WHERE decision_id = ?2",
        rusqlite::params![format!("sha256:{}", "0".repeat(64)), reference.decision_id],
    )
    .expect("tamper receipt");
    let error = resolve_model_routing_decision_reference(&reference.decision_id)
        .expect_err("tampered receipt must not resolve");
    assert!(error.contains("digest does not match"));
    conn.execute(
        "DELETE FROM model_routing_evidence_events WHERE run_id = ?1",
        rusqlite::params![reference.run_id],
    )
    .expect("remove referenced evidence");
    let missing = resolve_model_routing_decision_reference(&reference.decision_id)
        .expect_err("reference with missing evidence must not resolve");
    assert!(missing.contains("unknown or its evidence is unavailable"));

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}
