use super::*;

pub(super) fn validate_export_row(
    captured_at: &str,
    succeeded: i64,
    successful_task_cost_microunits: Option<i64>,
    quality_score_bps: i64,
    latency_ms: i64,
    follow_up_rework: i64,
) -> rusqlite::Result<()> {
    let parsed = DateTime::parse_from_rfc3339(captured_at.trim())
        .ok()
        .map(|value| value.with_timezone(&Utc));
    let now = Utc::now();
    let timestamp_invalid = parsed.is_none()
        || parsed.is_some_and(|value| {
            value > now + chrono::Duration::minutes(5) || value < now - chrono::Duration::days(7)
        });
    let cost_invalid = successful_task_cost_microunits.is_some_and(|value| value < 0);
    let contract_invalid = timestamp_invalid
        || !matches!(succeeded, 0 | 1)
        || !matches!(follow_up_rework, 0 | 1)
        || quality_score_bps < 0
        || quality_score_bps > 10_000
        || latency_ms < 0
        || cost_invalid
        || (succeeded == 1) != successful_task_cost_microunits.is_some();
    if contract_invalid {
        return Err(rusqlite::Error::InvalidParameterName(
            "invalid persisted model-routing evidence row".to_string(),
        ));
    }
    Ok(())
}

/// Persist only redacted routing outcome metrics. Request and response bodies
/// are intentionally not represented by this schema.
pub(crate) fn record_model_routing_evidence(
    observation: &ModelRoutingEvidenceObservation,
) -> Result<(), String> {
    let normalized = normalize_model_routing_evidence(observation, true)
        .map_err(|error| format!("model-routing evidence persist failed: {error}"))?;
    let conn = super::super::open_connection()
        .map_err(|error| format!("model-routing evidence persist failed: {error}"))?;
    try_record_model_routing_evidence(&conn, &normalized)
        .map_err(|error| format!("model-routing evidence persist failed: {error}"))
}

pub(super) fn normalize_model_routing_evidence(
    observation: &ModelRoutingEvidenceObservation,
    require_recent_capture: bool,
) -> rusqlite::Result<NormalizedModelRoutingEvidenceObservation> {
    let valid_identifier = |value: &str| {
        let trimmed = value.trim();
        !trimmed.is_empty()
            && trimmed.len() <= 128
            && trimmed.chars().all(|character| !character.is_control())
    };
    let captured_at = DateTime::parse_from_rfc3339(observation.captured_at.trim())
        .ok()
        .map(|value| value.with_timezone(&Utc));
    let now = Utc::now();
    let invalid = !valid_identifier(&observation.run_id)
        || captured_at.is_none()
        || captured_at.is_some_and(|value| value > now + chrono::Duration::minutes(5))
        || (require_recent_capture
            && captured_at.is_some_and(|value| value < now - chrono::Duration::days(7)))
        || !valid_identifier(&observation.captured_at)
        || !valid_identifier(&observation.task_class)
        || !valid_identifier(&observation.baseline_model)
        || !valid_identifier(&observation.candidate_model)
        || observation
            .baseline_model
            .trim()
            .eq_ignore_ascii_case(observation.candidate_model.trim())
        || observation.quality_score_bps > 10_000
        || observation.latency_ms > i64::MAX as u64
        || observation
            .successful_task_cost_microunits
            .is_some_and(|value| value > i64::MAX as u64);
    if invalid {
        return Err(rusqlite::Error::InvalidParameterName(
            "invalid redacted model-routing evidence observation".to_string(),
        ));
    }
    let captured_at = captured_at
        .expect("validated model-routing evidence timestamp")
        .to_rfc3339();
    if observation.succeeded && observation.successful_task_cost_microunits.is_none() {
        return Err(rusqlite::Error::InvalidParameterName(
            "successful model-routing observations require cost evidence".to_string(),
        ));
    }
    let arm = match observation.arm {
        ModelRoutingEvidenceArm::Baseline => "baseline".to_string(),
        ModelRoutingEvidenceArm::Candidate => "candidate".to_string(),
    };
    Ok(NormalizedModelRoutingEvidenceObservation {
        run_id: observation.run_id.trim().to_string(),
        captured_at,
        task_class: observation.task_class.trim().to_ascii_lowercase(),
        arm,
        baseline_model: observation.baseline_model.trim().to_string(),
        candidate_model: observation.candidate_model.trim().to_string(),
        succeeded: observation.succeeded,
        successful_task_cost_microunits: observation.successful_task_cost_microunits,
        quality_score_bps: observation.quality_score_bps,
        latency_ms: observation.latency_ms,
        follow_up_rework: observation.follow_up_rework,
    })
}

pub(super) fn try_record_model_routing_evidence(
    conn: &Connection,
    observation: &NormalizedModelRoutingEvidenceObservation,
) -> rusqlite::Result<()> {
    let existing: i64 = conn.query_row(
        "SELECT COUNT(*) FROM model_routing_evidence_events WHERE run_id = ?1",
        params![observation.run_id],
        |row| row.get(0),
    )?;
    if existing >= MAX_MODEL_ROUTING_EVIDENCE_EVENTS_PER_RUN {
        return Err(rusqlite::Error::InvalidParameterName(
            "model-routing evidence run exceeds its bounded event limit".to_string(),
        ));
    }
    let mut run_rows = conn.prepare(
        "SELECT task_class, baseline_model, candidate_model
         FROM model_routing_evidence_events WHERE run_id = ?1",
    )?;
    let mut rows = run_rows.query(params![observation.run_id.trim()])?;
    while let Some(row) = rows.next()? {
        let existing_task: String = row.get(0)?;
        let existing_baseline: String = row.get(1)?;
        let existing_candidate: String = row.get(2)?;
        if existing_task != observation.task_class
            || existing_baseline != observation.baseline_model
            || existing_candidate != observation.candidate_model
        {
            return Err(rusqlite::Error::InvalidParameterName(
                "model-routing evidence run cannot mix task or model identities".to_string(),
            ));
        }
    }
    let duplicate: i64 = conn.query_row(
        "SELECT COUNT(*) FROM model_routing_evidence_events
         WHERE run_id = ?1 AND captured_at = ?2 AND task_class = ?3 AND arm = ?4",
        params![
            observation.run_id,
            observation.captured_at,
            observation.task_class,
            observation.arm,
        ],
        |row| row.get(0),
    )?;
    if duplicate > 0 {
        return Err(rusqlite::Error::InvalidParameterName(
            "duplicate model-routing evidence observation".to_string(),
        ));
    }
    conn.execute(
        "INSERT INTO model_routing_evidence_events (
            run_id, captured_at, task_class, arm, baseline_model, candidate_model,
            succeeded, successful_task_cost_microunits, quality_score_bps, latency_ms,
            follow_up_rework
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            observation.run_id,
            observation.captured_at,
            observation.task_class,
            observation.arm,
            observation.baseline_model,
            observation.candidate_model,
            i64::from(observation.succeeded),
            observation
                .successful_task_cost_microunits
                .map(|value| value as i64),
            observation.quality_score_bps as i64,
            observation.latency_ms as i64,
            i64::from(observation.follow_up_rework),
        ],
    )?;
    Ok(())
}

pub(super) fn decision_stage_name(stage: ModelRoutingStage) -> &'static str {
    match stage {
        ModelRoutingStage::Observe => "observe",
        ModelRoutingStage::UserApproved => "userApproved",
        ModelRoutingStage::AutomaticAllowlisted => "automaticAllowlisted",
    }
}

pub(super) fn valid_decision_reference_id(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.starts_with("routing-decision-")
        && trimmed.len() <= 128
        && trimmed
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
}

pub(super) fn evidence_digest(
    decision_id: &str,
    decision_stage: &str,
    observation: &NormalizedModelRoutingEvidenceObservation,
) -> Result<String, String> {
    let receipt = CanonicalModelRoutingDecisionReceipt {
        schema_version: MODEL_ROUTING_DECISION_REFERENCE_SCHEMA_VERSION,
        decision_id,
        run_id: &observation.run_id,
        captured_at: &observation.captured_at,
        task_class: &observation.task_class,
        arm: &observation.arm,
        baseline_model: &observation.baseline_model,
        candidate_model: &observation.candidate_model,
        decision_stage,
        routing_mode: OBSERVE_ONLY_ROUTING_MODE,
        succeeded: observation.succeeded,
        successful_task_cost_microunits: observation.successful_task_cost_microunits,
        quality_score_bps: observation.quality_score_bps,
        latency_ms: observation.latency_ms,
        follow_up_rework: observation.follow_up_rework,
    };
    let canonical = serde_json::to_vec(&receipt)
        .map_err(|error| format!("canonicalizing Router decision receipt: {error}"))?;
    Ok(format!("sha256:{:x}", Sha256::digest(canonical)))
}

pub(super) fn reference_from_observation(
    decision_id: String,
    decision_stage: String,
    observation: &NormalizedModelRoutingEvidenceObservation,
) -> Result<ModelRoutingDecisionReference, String> {
    let evidence_digest = evidence_digest(&decision_id, &decision_stage, observation)?;
    Ok(ModelRoutingDecisionReference {
        schema_version: MODEL_ROUTING_DECISION_REFERENCE_SCHEMA_VERSION,
        decision_id,
        run_id: observation.run_id.clone(),
        captured_at: observation.captured_at.clone(),
        task_class: observation.task_class.clone(),
        decision_stage,
        routing_mode: OBSERVE_ONLY_ROUTING_MODE.to_string(),
        evidence_digest,
    })
}

pub(super) fn validate_completion_observation(
    decision: &ModelRouteDecision,
    observation: &NormalizedModelRoutingEvidenceObservation,
) -> Result<(), String> {
    if !decision.observe_only {
        return Err("Router decision references require observe-only routing".to_string());
    }
    if decision.task_class.trim() != observation.task_class
        || decision.baseline_model.trim() != observation.baseline_model
        || decision.candidate_model.trim() != observation.candidate_model
    {
        return Err("Router completion evidence does not match its native decision".to_string());
    }
    Ok(())
}
