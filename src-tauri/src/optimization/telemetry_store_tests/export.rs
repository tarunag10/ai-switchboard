use super::*;

#[test]
fn model_routing_evidence_exports_per_arm_success_rates() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());

    reset_for_tests();
    for (arm, outcomes) in [
        (ModelRoutingEvidenceArm::Baseline, [true, false]),
        (ModelRoutingEvidenceArm::Candidate, [true, true]),
    ] {
        for (index, succeeded) in outcomes.into_iter().enumerate() {
            record_model_routing_evidence(&ModelRoutingEvidenceObservation {
                run_id: "run-2".to_string(),
                captured_at: (chrono::Utc::now() + chrono::Duration::milliseconds(index as i64))
                    .to_rfc3339(),
                task_class: "formatting".to_string(),
                arm,
                baseline_model: "frontier".to_string(),
                candidate_model: "fast/local".to_string(),
                succeeded,
                successful_task_cost_microunits: succeeded.then_some(
                    if arm == ModelRoutingEvidenceArm::Baseline {
                        1000
                    } else {
                        700
                    },
                ),
                quality_score_bps: 9800,
                latency_ms: 800,
                follow_up_rework: false,
            })
            .expect("record routing evidence");
        }
    }

    let artifact = export_model_routing_evidence("run-2", "formatting").expect("exported evidence");
    assert_eq!(artifact.baseline.sample_count, 2);
    assert_eq!(artifact.baseline.successful_task_count, 1);
    assert_eq!(artifact.baseline.success_rate_bps, 5_000);
    assert_eq!(artifact.candidate.sample_count, 2);
    assert_eq!(artifact.candidate.successful_task_count, 2);
    assert_eq!(artifact.candidate.success_rate_bps, 10_000);

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}

#[test]
fn model_routing_evidence_export_uses_latest_timestamp_instant() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());

    reset_for_tests();
    let day = chrono::Utc::now().date_naive();
    let base = day.and_hms_opt(12, 0, 0).expect("valid noon").and_utc() - chrono::Duration::days(1);
    let earlier = base
        .with_timezone(&chrono::FixedOffset::east_opt(14 * 60 * 60).expect("valid offset"))
        .to_rfc3339();
    let later = (base + chrono::Duration::hours(1))
        .with_timezone(&chrono::FixedOffset::west_opt(12 * 60 * 60).expect("valid offset"))
        .to_rfc3339();
    for (arm, captured_at) in [
        (ModelRoutingEvidenceArm::Baseline, earlier),
        (ModelRoutingEvidenceArm::Candidate, later.clone()),
    ] {
        record_model_routing_evidence(&ModelRoutingEvidenceObservation {
            run_id: "run-offsets".to_string(),
            captured_at,
            task_class: "formatting".to_string(),
            arm,
            baseline_model: "frontier".to_string(),
            candidate_model: "fast/local".to_string(),
            succeeded: true,
            successful_task_cost_microunits: Some(700),
            quality_score_bps: 9800,
            latency_ms: 800,
            follow_up_rework: false,
        })
        .expect("record offset timestamp");
    }

    let artifact =
        export_model_routing_evidence("run-offsets", "formatting").expect("export offset evidence");
    assert_eq!(
        artifact.provenance.captured_at,
        chrono::DateTime::parse_from_rfc3339(&later)
            .expect("valid latest timestamp")
            .with_timezone(&chrono::Utc)
            .to_rfc3339()
    );

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}

#[test]
fn model_routing_evidence_export_rejects_corrupt_persisted_rows() {
    let _guard = crate::optimization::telemetry::test_guard();
    let cases = [
        (
            "stale timestamp",
            (chrono::Utc::now() - chrono::Duration::days(8)).to_rfc3339(),
            1,
            Some(100_i64),
            9000_i64,
            10_i64,
            0_i64,
        ),
        (
            "future timestamp",
            (chrono::Utc::now() + chrono::Duration::minutes(10)).to_rfc3339(),
            1,
            Some(100),
            9000,
            10,
            0,
        ),
        (
            "malformed timestamp",
            "not-a-timestamp".to_string(),
            1,
            Some(100),
            9000,
            10,
            0,
        ),
        (
            "negative cost",
            chrono::Utc::now().to_rfc3339(),
            1,
            Some(-1),
            9000,
            10,
            0,
        ),
        (
            "quality overflow",
            chrono::Utc::now().to_rfc3339(),
            1,
            Some(100),
            10001,
            10,
            0,
        ),
        (
            "negative latency",
            chrono::Utc::now().to_rfc3339(),
            1,
            Some(100),
            9000,
            -1,
            0,
        ),
        (
            "invalid success flag",
            chrono::Utc::now().to_rfc3339(),
            2,
            Some(100),
            9000,
            10,
            0,
        ),
        (
            "invalid rework flag",
            chrono::Utc::now().to_rfc3339(),
            1,
            Some(100),
            9000,
            10,
            2,
        ),
        (
            "missing successful cost",
            chrono::Utc::now().to_rfc3339(),
            1,
            None,
            9000,
            10,
            0,
        ),
    ];
    for (label, captured_at, succeeded, cost, quality, latency, rework) in cases {
        let home = tempdir().expect("temp home");
        let previous_home = std::env::var_os("HOME");
        std::env::set_var("HOME", home.path());
        reset_for_tests();
        let conn = open_connection_for_tests().expect("open telemetry database");
        conn.execute(
            "INSERT INTO model_routing_evidence_events (
                run_id, captured_at, task_class, arm, baseline_model, candidate_model,
                succeeded, successful_task_cost_microunits, quality_score_bps, latency_ms,
                follow_up_rework
            ) VALUES (?1, ?2, 'formatting', 'baseline', 'frontier', 'fast/local', ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params!["corrupt-export", captured_at, succeeded, cost, quality, latency, rework],
        )
        .expect("insert corrupt row");
        let error = export_model_routing_evidence("corrupt-export", "formatting").expect_err(label);
        assert!(
            error.contains("invalid persisted model-routing evidence row"),
            "{label}: {error}"
        );
        match previous_home {
            Some(value) => std::env::set_var("HOME", value),
            None => std::env::remove_var("HOME"),
        }
    }
}

#[test]
fn model_routing_evidence_rejects_duplicate_instants_with_different_offsets() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());
    reset_for_tests();
    let captured_at = chrono::Utc::now();
    let base = ModelRoutingEvidenceObservation {
        run_id: "run-equivalent-instant".to_string(),
        captured_at: captured_at.to_rfc3339(),
        task_class: "formatting".to_string(),
        arm: ModelRoutingEvidenceArm::Baseline,
        baseline_model: "base-model".to_string(),
        candidate_model: "candidate-model".to_string(),
        succeeded: true,
        successful_task_cost_microunits: Some(100),
        quality_score_bps: 9_000,
        latency_ms: 100,
        follow_up_rework: false,
    };
    record_model_routing_evidence(&base).expect("first instant should persist");

    let mut equivalent = base;
    let offset = chrono::FixedOffset::east_opt(3600).expect("fixed offset");
    equivalent.captured_at = captured_at.with_timezone(&offset).to_rfc3339();
    let error = record_model_routing_evidence(&equivalent)
        .expect_err("equivalent timestamp instant must be treated as duplicate");
    assert!(error.to_string().contains("duplicate"));

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}

#[test]
fn model_routing_evidence_rejects_overflow_and_invalid_timestamps() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());
    reset_for_tests();

    let mut observation = ModelRoutingEvidenceObservation {
        run_id: "run-1".to_string(),
        captured_at: chrono::Utc::now().to_rfc3339(),
        task_class: "formatting".to_string(),
        arm: ModelRoutingEvidenceArm::Baseline,
        baseline_model: "frontier".to_string(),
        candidate_model: "fast/local".to_string(),
        succeeded: true,
        successful_task_cost_microunits: Some(i64::MAX as u64 + 1),
        quality_score_bps: 9000,
        latency_ms: 10,
        follow_up_rework: false,
    };
    assert!(record_model_routing_evidence(&observation).is_err());
    observation.successful_task_cost_microunits = Some(10);
    observation.captured_at = "not-a-timestamp".to_string();
    assert!(record_model_routing_evidence(&observation).is_err());
    observation.captured_at = (chrono::Utc::now() - chrono::Duration::days(8)).to_rfc3339();
    assert!(record_model_routing_evidence(&observation).is_err());
    observation.captured_at = chrono::Utc::now().to_rfc3339();
    observation.successful_task_cost_microunits = None;
    assert!(record_model_routing_evidence(&observation)
        .expect_err("successful observations without cost must fail closed")
        .to_string()
        .contains("require cost evidence"));

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}

#[test]
fn model_routing_evidence_rejects_exact_duplicate_callbacks() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());
    reset_for_tests();

    let observation = ModelRoutingEvidenceObservation {
        run_id: "run-duplicate".to_string(),
        captured_at: chrono::Utc::now().to_rfc3339(),
        task_class: "formatting".to_string(),
        arm: ModelRoutingEvidenceArm::Baseline,
        baseline_model: "frontier".to_string(),
        candidate_model: "fast/local".to_string(),
        succeeded: true,
        successful_task_cost_microunits: Some(1000),
        quality_score_bps: 9800,
        latency_ms: 800,
        follow_up_rework: false,
    };
    record_model_routing_evidence(&observation).expect("first callback should persist");
    let error = record_model_routing_evidence(&observation)
        .expect_err("exact duplicate callback must fail closed");
    assert!(error.contains("duplicate"));

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}

#[test]
fn model_routing_evidence_rejects_cross_task_or_model_reuse_of_a_run() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());
    reset_for_tests();

    let base = ModelRoutingEvidenceObservation {
        run_id: "run-boundary".to_string(),
        captured_at: chrono::Utc::now().to_rfc3339(),
        task_class: "formatting".to_string(),
        arm: ModelRoutingEvidenceArm::Baseline,
        baseline_model: "frontier".to_string(),
        candidate_model: "fast/local".to_string(),
        succeeded: true,
        successful_task_cost_microunits: Some(1000),
        quality_score_bps: 9800,
        latency_ms: 800,
        follow_up_rework: false,
    };
    record_model_routing_evidence(&base).expect("first bound observation should persist");

    let mut changed_task = base.clone();
    changed_task.task_class = "general".to_string();
    changed_task.captured_at = (chrono::Utc::now() + chrono::Duration::seconds(1)).to_rfc3339();
    assert!(record_model_routing_evidence(&changed_task)
        .expect_err("run cannot mix task classes")
        .contains("cannot mix task or model identities"));

    let mut changed_model = base;
    changed_model.candidate_model = "other-model".to_string();
    changed_model.captured_at = (chrono::Utc::now() + chrono::Duration::seconds(2)).to_rfc3339();
    assert!(record_model_routing_evidence(&changed_model)
        .expect_err("run cannot mix model identities")
        .contains("cannot mix task or model identities"));

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}
