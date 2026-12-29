use super::support::*;
use super::*;

pub(crate) fn load_router_shadow_decision(
    connection: &Connection,
    router_run_id: &str,
) -> Result<RouterShadowDecisionV1, RouterShadowStoreError> {
    initialize_router_shadow_schema(connection)?;
    validate_prefixed_uuid(router_run_id, RUN_ID_PREFIX, "router run ID")?;
    load_router_shadow_decision_from_connection(connection, router_run_id)?
        .ok_or(RouterShadowStoreError::UnknownDecision)
}

pub(crate) fn load_router_shadow_completion(
    connection: &Connection,
    router_run_id: &str,
) -> Result<Option<RouterShadowCompletionV1>, RouterShadowStoreError> {
    initialize_router_shadow_schema(connection)?;
    validate_prefixed_uuid(router_run_id, RUN_ID_PREFIX, "router run ID")?;
    let completion = load_router_shadow_completion_from_connection(connection, router_run_id)?;
    if let Some(completion) = completion {
        let decision = load_router_shadow_decision_from_connection(connection, router_run_id)?
            .ok_or_else(|| {
                RouterShadowStoreError::Corrupt(
                    "completion is missing its immutable decision".into(),
                )
            })?;
        validate_completion_binding(&decision, &completion)?;
        Ok(Some(completion))
    } else {
        Ok(None)
    }
}

#[allow(clippy::type_complexity)]
pub(super) fn load_router_shadow_decision_from_connection(
    connection: &Connection,
    router_run_id: &str,
) -> Result<Option<RouterShadowDecisionV1>, RouterShadowStoreError> {
    let row = connection
        .query_row(
            "SELECT schema_version, generation_id, generation_digest, decision_id, router_run_id, decided_at,
                    source, client_class, request_class, policy_digest, route_plan_digest,
                    decision_stage, routing_mode, task_class, task_classification_source,
                    requested_model_json, proposed_model_json,
                    proposed_endpoint_identity_digest, required_features_json,
                    streaming_intent, execution_model_invariant, route_mutation_applied,
                    promotion_eligible, privacy_json, canonical_digest
             FROM router_shadow_decisions WHERE router_run_id = ?1",
            params![router_run_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, String>(11)?,
                    row.get::<_, String>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, String>(14)?,
                    row.get::<_, String>(15)?,
                    row.get::<_, Option<String>>(16)?,
                    row.get::<_, Option<String>>(17)?,
                    row.get::<_, String>(18)?,
                    row.get::<_, String>(19)?,
                    row.get::<_, String>(20)?,
                    row.get::<_, i64>(21)?,
                    row.get::<_, i64>(22)?,
                    row.get::<_, String>(23)?,
                    row.get::<_, String>(24)?,
                ))
            },
        )
        .optional()?;
    let Some(row) = row else { return Ok(None) };
    let decision = RouterShadowDecisionV1 {
        schema_version: to_u32(row.0, "decision schema")?,
        generation_id: to_u64(row.1, "generation ID")?,
        generation_digest: row.2,
        decision_id: row.3,
        router_run_id: row.4,
        decided_at: row.5,
        source: RouterShadowSource::from_db(&row.6)?,
        client_class: RouterShadowClientClass::from_db(&row.7)?,
        request_class: RouterShadowRequestClass::from_db(&row.8)?,
        policy_digest: row.9,
        route_plan_digest: row.10,
        decision_stage: RouterShadowDecisionStage::from_db(&row.11)?,
        routing_mode: RouterShadowMode::from_db(&row.12)?,
        task_class: RouterShadowTaskClass::from_db(&row.13)?,
        task_classification_source: RouterShadowTaskClassificationSource::from_db(&row.14)?,
        requested_model: parse_json(&row.15, "requested model identity")?,
        proposed_model: row
            .16
            .as_deref()
            .map(|value| parse_json(value, "proposed model identity"))
            .transpose()?,
        proposed_endpoint_identity_digest: row.17,
        required_features: parse_json(&row.18, "required features")?,
        streaming_intent: RouterShadowStreamingIntent::from_db(&row.19)?,
        execution_model_invariant: RouterShadowExecutionModelInvariant::from_db(&row.20)?,
        route_mutation_applied: to_bool(row.21, "route mutation")?,
        promotion_eligible: to_bool(row.22, "promotion eligibility")?,
        privacy: parse_json(&row.23, "privacy attestations")?,
        canonical_digest: row.24,
    };
    decision.validate()?;
    let generation_digest = validate_router_shadow_generation(connection, decision.generation_id)?;
    if decision.generation_digest != generation_digest {
        return Err(RouterShadowStoreError::Corrupt(
            "decision generation binding mismatch".into(),
        ));
    }
    Ok(Some(decision))
}

#[allow(clippy::type_complexity)]
pub(super) fn load_router_shadow_completion_from_connection(
    connection: &Connection,
    router_run_id: &str,
) -> Result<Option<RouterShadowCompletionV1>, RouterShadowStoreError> {
    let row = connection
        .query_row(
            "SELECT schema_version, completion_id, router_run_id, completed_at,
                    actual_transport, forwarded_model_json, provider_reported_model_json,
                    model_preserved, upstream_started, response_headers_received,
                    delivery_completed, status_code, transport_outcome, latency_ms,
                    clock_evidence, cost_evidence_state, provider_billed_cost_microunits,
                    quality_evidence_state, rework_evidence_state, failure_class,
                    decision_digest, policy_digest, route_plan_digest, canonical_digest
             FROM router_shadow_completions WHERE router_run_id = ?1",
            params![router_run_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, i64>(10)?,
                    row.get::<_, Option<i64>>(11)?,
                    row.get::<_, String>(12)?,
                    row.get::<_, i64>(13)?,
                    row.get::<_, String>(14)?,
                    row.get::<_, String>(15)?,
                    row.get::<_, Option<i64>>(16)?,
                    row.get::<_, String>(17)?,
                    row.get::<_, String>(18)?,
                    row.get::<_, Option<String>>(19)?,
                    row.get::<_, String>(20)?,
                    row.get::<_, String>(21)?,
                    row.get::<_, String>(22)?,
                    row.get::<_, String>(23)?,
                ))
            },
        )
        .optional()?;
    let Some(row) = row else { return Ok(None) };
    let completion = RouterShadowCompletionV1 {
        schema_version: to_u32(row.0, "completion schema")?,
        completion_id: row.1,
        router_run_id: row.2,
        completed_at: row.3,
        actual_transport: RouterShadowTransport::from_db(&row.4)?,
        forwarded_model: parse_json(&row.5, "forwarded model identity")?,
        provider_reported_model: row
            .6
            .as_deref()
            .map(|value| parse_json(value, "provider model identity"))
            .transpose()?,
        model_preserved: to_bool(row.7, "model preserved")?,
        upstream_started: to_bool(row.8, "upstream started")?,
        response_headers_received: to_bool(row.9, "response headers")?,
        delivery_completed: to_bool(row.10, "delivery completed")?,
        status_code: row
            .11
            .map(|value| to_u16(value, "status code"))
            .transpose()?,
        transport_outcome: RouterShadowOutcome::from_db(&row.12)?,
        latency_ms: to_u64(row.13, "latency")?,
        clock_evidence: RouterShadowClockEvidence::from_db(&row.14)?,
        cost_evidence_state: RouterShadowCostEvidenceState::from_db(&row.15)?,
        provider_billed_cost_microunits: row
            .16
            .map(|value| to_u64(value, "provider cost"))
            .transpose()?,
        quality_evidence_state: RouterShadowQualityEvidenceState::from_db(&row.17)?,
        rework_evidence_state: RouterShadowReworkEvidenceState::from_db(&row.18)?,
        failure_class: row
            .19
            .as_deref()
            .map(RouterShadowFailureClass::from_db)
            .transpose()?,
        decision_digest: row.20,
        policy_digest: row.21,
        route_plan_digest: row.22,
        canonical_digest: row.23,
    };
    completion.validate()?;
    Ok(Some(completion))
}

pub(super) fn validate_completion_binding(
    decision: &RouterShadowDecisionV1,
    completion: &RouterShadowCompletionV1,
) -> Result<(), RouterShadowStoreError> {
    if completion.router_run_id != decision.router_run_id
        || completion.decision_digest != decision.canonical_digest
        || completion.policy_digest != decision.policy_digest
        || completion.route_plan_digest != decision.route_plan_digest
    {
        return Err(RouterShadowStoreError::Validation(
            "completion does not match its immutable decision".into(),
        ));
    }
    let identities_match = completion.forwarded_model == decision.requested_model;
    if completion.model_preserved != identities_match {
        return Err(RouterShadowStoreError::Validation(
            "model-preserved flag does not match identity evidence".into(),
        ));
    }
    let expected_transport = match decision.request_class {
        RouterShadowRequestClass::OpenAiResponses
        | RouterShadowRequestClass::OpenAiChatCompletions => RouterShadowTransport::DirectOpenAi,
        RouterShadowRequestClass::AnthropicMessages => RouterShadowTransport::DirectAnthropic,
    };
    if completion.actual_transport != expected_transport {
        return Err(RouterShadowStoreError::Validation(
            "completion transport does not match the immutable request class".into(),
        ));
    }
    let mismatch_is_explicit = matches!(
        (completion.transport_outcome, completion.failure_class),
        (
            RouterShadowOutcome::IntegrityFailure,
            Some(RouterShadowFailureClass::Integrity)
        ) | (
            RouterShadowOutcome::ClockAnomaly,
            Some(RouterShadowFailureClass::ClockRollback)
        )
    );
    if !identities_match && !mismatch_is_explicit {
        return Err(RouterShadowStoreError::Validation(
            "model mismatch lacks an integrity-failure terminal".into(),
        ));
    }
    Ok(())
}
