use super::evidence::*;
use super::*;

/// Atomically stores one native completion's existing redacted observation and
/// a durable reference receipt. Diagnostic evidence recording deliberately
/// cannot call this function and therefore cannot mint Workbench references.
pub(crate) fn record_model_routing_completion(
    observation: &ModelRoutingEvidenceObservation,
    decision: &ModelRouteDecision,
) -> Result<ModelRoutingDecisionReference, String> {
    let normalized = normalize_model_routing_evidence(observation, true)
        .map_err(|error| format!("model-routing completion persist failed: {error}"))?;
    validate_completion_observation(decision, &normalized)?;
    let decision_id = format!("routing-decision-{}", Uuid::new_v4());
    let decision_stage = decision_stage_name(decision.stage).to_string();
    let reference = reference_from_observation(decision_id, decision_stage, &normalized)?;
    let mut conn = super::super::open_connection()
        .map_err(|error| format!("model-routing completion persist failed: {error}"))?;
    let transaction = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| format!("begin model-routing completion transaction: {error}"))?;
    try_record_model_routing_evidence(&transaction, &normalized)
        .map_err(|error| format!("model-routing completion persist failed: {error}"))?;
    transaction
        .execute(
            "INSERT INTO model_routing_decision_references (
                decision_id, run_id, captured_at, task_class, arm, decision_stage,
                routing_mode, evidence_digest
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                reference.decision_id,
                reference.run_id,
                reference.captured_at,
                reference.task_class,
                normalized.arm,
                reference.decision_stage,
                reference.routing_mode,
                reference.evidence_digest,
            ],
        )
        .map_err(|error| format!("model-routing decision reference persist failed: {error}"))?;
    transaction
        .commit()
        .map_err(|error| format!("commit model-routing completion transaction: {error}"))?;
    Ok(reference)
}

pub(super) fn resolve_model_routing_decision_reference_from_connection(
    conn: &Connection,
    decision_id: &str,
) -> Result<ModelRoutingDecisionReference, String> {
    if !valid_decision_reference_id(decision_id) {
        return Err("Router decision reference ID is invalid".to_string());
    }
    let mut statement = conn
        .prepare(
            "SELECT r.decision_id, r.run_id, r.captured_at, r.task_class, r.arm,
                    r.decision_stage, r.routing_mode, r.evidence_digest,
                    e.baseline_model, e.candidate_model, e.succeeded,
                    e.successful_task_cost_microunits, e.quality_score_bps,
                    e.latency_ms, e.follow_up_rework
             FROM model_routing_decision_references r
             JOIN model_routing_evidence_events e
               ON e.run_id = r.run_id
              AND e.captured_at = r.captured_at
              AND e.task_class = r.task_class
              AND e.arm = r.arm
             WHERE r.decision_id = ?1",
        )
        .map_err(|error| format!("prepare Router decision reference resolve: {error}"))?;
    let rows = statement
        .query_map(params![decision_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, String>(9)?,
                row.get::<_, i64>(10)?,
                row.get::<_, Option<i64>>(11)?,
                row.get::<_, i64>(12)?,
                row.get::<_, i64>(13)?,
                row.get::<_, i64>(14)?,
            ))
        })
        .map_err(|error| format!("query Router decision reference: {error}"))?;
    let rows = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| format!("read Router decision reference: {error}"))?;
    let [row] = rows.as_slice() else {
        return Err(if rows.is_empty() {
            "Router decision reference is unknown or its evidence is unavailable".to_string()
        } else {
            "Router decision reference is ambiguous and was not resolved".to_string()
        });
    };
    let (
        stored_decision_id,
        run_id,
        captured_at,
        task_class,
        arm,
        decision_stage,
        routing_mode,
        stored_digest,
        baseline_model,
        candidate_model,
        succeeded,
        successful_task_cost_microunits,
        quality_score_bps,
        latency_ms,
        follow_up_rework,
    ) = row;
    if !matches!(
        decision_stage.as_str(),
        "observe" | "userApproved" | "automaticAllowlisted"
    ) || routing_mode != OBSERVE_ONLY_ROUTING_MODE
    {
        return Err("Router decision reference has an unsupported routing policy".to_string());
    }
    let observation = ModelRoutingEvidenceObservation {
        run_id: run_id.clone(),
        captured_at: captured_at.clone(),
        task_class: task_class.clone(),
        arm: match arm.as_str() {
            "baseline" => ModelRoutingEvidenceArm::Baseline,
            "candidate" => ModelRoutingEvidenceArm::Candidate,
            _ => return Err("Router decision reference has an invalid evidence arm".to_string()),
        },
        baseline_model: baseline_model.clone(),
        candidate_model: candidate_model.clone(),
        succeeded: *succeeded == 1,
        successful_task_cost_microunits: successful_task_cost_microunits.map(|value| value as u64),
        quality_score_bps: u32::try_from(*quality_score_bps)
            .map_err(|_| "Router decision reference has an invalid quality score".to_string())?,
        latency_ms: u64::try_from(*latency_ms)
            .map_err(|_| "Router decision reference has an invalid latency".to_string())?,
        follow_up_rework: *follow_up_rework == 1,
    };
    let normalized = normalize_model_routing_evidence(&observation, false)
        .map_err(|_| "Router decision reference has invalid persisted evidence".to_string())?;
    if stored_decision_id != decision_id
        || normalized.captured_at != *captured_at
        || normalized.task_class != *task_class
        || normalized.arm != *arm
        || !(matches!(*succeeded, 0 | 1) && matches!(*follow_up_rework, 0 | 1))
    {
        return Err("Router decision reference evidence did not validate".to_string());
    }
    let reference = reference_from_observation(
        stored_decision_id.clone(),
        decision_stage.clone(),
        &normalized,
    )?;
    if reference.routing_mode != *routing_mode || reference.evidence_digest != *stored_digest {
        return Err("Router decision reference digest does not match its evidence".to_string());
    }
    Ok(reference)
}

pub(crate) fn resolve_model_routing_decision_reference(
    decision_id: &str,
) -> Result<ModelRoutingDecisionReference, String> {
    let conn = super::super::open_connection()
        .map_err(|error| format!("open Router decision references: {error}"))?;
    resolve_model_routing_decision_reference_from_connection(&conn, decision_id.trim())
}

pub(crate) fn list_model_routing_decision_references(
) -> Result<Vec<ModelRoutingDecisionReference>, String> {
    let conn = super::super::open_connection()
        .map_err(|error| format!("open Router decision references: {error}"))?;
    let mut statement = conn
        .prepare(
            "SELECT decision_id FROM model_routing_decision_references
             ORDER BY captured_at DESC, decision_id ASC
             LIMIT ?1",
        )
        .map_err(|error| format!("prepare Router decision reference list: {error}"))?;
    let ids = statement
        .query_map(
            params![MAX_MODEL_ROUTING_DECISION_REFERENCES as i64],
            |row| row.get::<_, String>(0),
        )
        .map_err(|error| format!("query Router decision references: {error}"))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| format!("read Router decision references: {error}"))?;
    ids.into_iter()
        .map(|id| resolve_model_routing_decision_reference_from_connection(&conn, &id))
        .collect()
}

/// Reconcile one complete run into the machine-readable evidence shape used
/// by the repository checker. Local runtime evidence is permanently
/// observe-only; it cannot turn on automatic routing by itself.
pub(crate) fn export_model_routing_evidence(
    run_id: &str,
    task_class: &str,
) -> Result<ModelRoutingEvidenceArtifact, String> {
    let run_id = run_id.trim();
    let task_class = task_class.trim().to_ascii_lowercase();
    if run_id.is_empty() || task_class.is_empty() {
        return Err("model-routing evidence export requires run_id and task_class".to_string());
    }
    let conn = super::super::open_connection()
        .map_err(|error| format!("open model-routing evidence: {error}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT captured_at, arm, baseline_model, candidate_model, succeeded,
                    successful_task_cost_microunits, quality_score_bps, latency_ms,
                    follow_up_rework
             FROM model_routing_evidence_events
             WHERE run_id = ?1 AND task_class = ?2
             ORDER BY id ASC",
        )
        .map_err(|error| format!("prepare model-routing evidence export: {error}"))?;
    let rows = stmt
        .query_map(params![run_id, task_class], |row| {
            let captured_at: String = row.get(0)?;
            let succeeded: i64 = row.get(4)?;
            let successful_task_cost_microunits: Option<i64> = row.get(5)?;
            let quality_score_bps: i64 = row.get(6)?;
            let latency_ms: i64 = row.get(7)?;
            let follow_up_rework: i64 = row.get(8)?;
            validate_export_row(
                &captured_at,
                succeeded,
                successful_task_cost_microunits,
                quality_score_bps,
                latency_ms,
                follow_up_rework,
            )?;
            let arm: String = row.get(1)?;
            let arm = match arm.as_str() {
                "baseline" => ModelRoutingEvidenceArm::Baseline,
                "candidate" => ModelRoutingEvidenceArm::Candidate,
                _ => return Err(rusqlite::Error::InvalidQuery),
            };
            Ok(ModelRoutingEvidenceObservation {
                run_id: run_id.to_string(),
                captured_at,
                task_class: task_class.clone(),
                arm,
                baseline_model: row.get(2)?,
                candidate_model: row.get(3)?,
                succeeded: succeeded != 0,
                successful_task_cost_microunits: successful_task_cost_microunits.map(|v| v as u64),
                quality_score_bps: quality_score_bps as u32,
                latency_ms: latency_ms as u64,
                follow_up_rework: follow_up_rework != 0,
            })
        })
        .map_err(|error| format!("query model-routing evidence export: {error}"))?;
    let observations = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| format!("read model-routing evidence export: {error}"))?;
    if observations.is_empty() {
        return Err("model-routing evidence export has no observations".to_string());
    }
    let baseline_model = observations[0].baseline_model.clone();
    let candidate_model = observations[0].candidate_model.clone();
    if observations.iter().any(|observation| {
        observation.baseline_model != baseline_model
            || observation.candidate_model != candidate_model
    }) {
        return Err("model-routing evidence export mixes model identities".to_string());
    }
    let captured_at = observations
        .iter()
        .filter_map(|observation| {
            DateTime::parse_from_rfc3339(observation.captured_at.trim())
                .ok()
                .map(|parsed| (parsed.with_timezone(&Utc), observation.captured_at.clone()))
        })
        .max_by(|left, right| left.0.cmp(&right.0))
        .map(|(_, captured_at)| captured_at)
        .ok_or_else(|| "model-routing evidence export contains no valid timestamps".to_string())?;
    let samples = observations
        .iter()
        .map(|observation| observation.sample())
        .collect::<Vec<_>>();
    let evidence = aggregate_model_routing_evidence(&samples, &task_class)?;
    let minimum_samples =
        crate::optimization::model_routing::load_model_routing_experiment_policy()
            .thresholds
            .minimum_sample_size;
    let rate = |successes: u64| -> u32 {
        ((successes.saturating_mul(10_000)) / evidence.sample_size.max(1)) as u32
    };
    let rework = |arm: ModelRoutingEvidenceArm| -> u32 {
        let selected = samples
            .iter()
            .filter(|sample| sample.arm == arm)
            .collect::<Vec<_>>();
        ((selected
            .iter()
            .filter(|sample| sample.follow_up_rework)
            .count() as u64
            * 10_000)
            / selected.len().max(1) as u64) as u32
    };
    let quality = |arm: ModelRoutingEvidenceArm| -> u32 {
        let selected = samples
            .iter()
            .filter(|sample| sample.arm == arm)
            .collect::<Vec<_>>();
        (selected
            .iter()
            .map(|sample| sample.quality_score_bps as u64)
            .sum::<u64>()
            / selected.len().max(1) as u64) as u32
    };
    let baseline_count = samples
        .iter()
        .filter(|sample| sample.arm == ModelRoutingEvidenceArm::Baseline)
        .count() as u64;
    let candidate_count = samples
        .iter()
        .filter(|sample| sample.arm == ModelRoutingEvidenceArm::Candidate)
        .count() as u64;
    Ok(ModelRoutingEvidenceArtifact {
        schema_version: 1,
        evidence_class: "local_runtime_observation",
        minimum_samples,
        baseline: ModelRoutingEvidenceArmMetrics {
            sample_count: baseline_count,
            successful_task_count: evidence.baseline_successes,
            success_rate_bps: rate(evidence.baseline_successes),
            quality_score_bps: quality(ModelRoutingEvidenceArm::Baseline),
            p95_latency_ms: evidence.baseline_p95_latency_ms,
            successful_task_cost_micros: evidence.baseline_average_success_cost_microunits,
            follow_up_rework_rate_bps: rework(ModelRoutingEvidenceArm::Baseline),
        },
        candidate: ModelRoutingEvidenceArmMetrics {
            sample_count: candidate_count,
            successful_task_count: evidence.candidate_successes,
            success_rate_bps: rate(evidence.candidate_successes),
            quality_score_bps: quality(ModelRoutingEvidenceArm::Candidate),
            p95_latency_ms: evidence.candidate_p95_latency_ms,
            successful_task_cost_micros: evidence.candidate_average_success_cost_microunits,
            follow_up_rework_rate_bps: evidence.follow_up_rework_rate_bps,
        },
        provenance: ModelRoutingEvidenceProvenance {
            task_class,
            baseline_model,
            candidate_model,
            source: "local_runtime_observation",
            cost_attribution: "local_estimate",
            provider_id: None,
            run_id: run_id.to_string(),
            captured_at,
        },
        promotion_eligible: false,
    })
}
