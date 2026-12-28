use super::support::*;
use super::*;

pub(crate) fn insert_router_shadow_decision(
    connection: &mut Connection,
    draft: RouterShadowDecisionDraft,
) -> Result<RouterShadowDecisionV1, RouterShadowStoreError> {
    insert_router_shadow_decision_internal(connection, draft, None, Uuid::new_v4(), Uuid::new_v4())
}

pub(super) fn insert_router_shadow_decision_at(
    connection: &mut Connection,
    draft: RouterShadowDecisionDraft,
    now: DateTime<Utc>,
    decision_uuid: Uuid,
    run_uuid: Uuid,
) -> Result<RouterShadowDecisionV1, RouterShadowStoreError> {
    insert_router_shadow_decision_internal(connection, draft, Some(now), decision_uuid, run_uuid)
}

pub(super) fn insert_router_shadow_decision_internal(
    connection: &mut Connection,
    draft: RouterShadowDecisionDraft,
    injected_now: Option<DateTime<Utc>>,
    decision_uuid: Uuid,
    run_uuid: Uuid,
) -> Result<RouterShadowDecisionV1, RouterShadowStoreError> {
    initialize_router_shadow_schema(connection)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let now = injected_now.unwrap_or_else(Utc::now);
    let orphaned_decisions: i64 = transaction.query_row(
        "SELECT COUNT(*) FROM router_shadow_decisions AS decisions \
         LEFT JOIN router_shadow_generations AS generations \
           ON generations.generation_id = decisions.generation_id \
         WHERE generations.generation_id IS NULL",
        [],
        |row| row.get(0),
    )?;
    if orphaned_decisions != 0 {
        return Err(RouterShadowStoreError::Corrupt(
            "Router shadow decisions have orphaned generation lineage".into(),
        ));
    }
    let latest_generation: Option<i64> = transaction.query_row(
        "SELECT MAX(generation_id) FROM router_shadow_generations",
        [],
        |row| row.get(0),
    )?;
    let mut generation_id = latest_generation.unwrap_or(0);
    let mut generation_digest = if generation_id == 0 {
        generation_id = 1;
        insert_router_shadow_generation(&transaction, generation_id, now)?
    } else {
        validate_router_shadow_generation(&transaction, generation_id as u64)?
    };
    let generation_count: i64 = transaction.query_row(
        "SELECT COUNT(*) FROM router_shadow_decisions WHERE generation_id = ?1",
        params![generation_id],
        |row| row.get(0),
    )?;
    if generation_count > MAX_ROUTER_SHADOW_RUNS_PER_GENERATION {
        return Err(RouterShadowStoreError::Corrupt(
            "Router shadow generation exceeds its immutable capacity".into(),
        ));
    }
    if generation_count == MAX_ROUTER_SHADOW_RUNS_PER_GENERATION {
        generation_id = generation_id.checked_add(1).ok_or_else(|| {
            RouterShadowStoreError::Corrupt("generation identifier overflow".into())
        })?;
        generation_digest = insert_router_shadow_generation(&transaction, generation_id, now)?;
    }
    let decision = RouterShadowDecisionV1::from_draft(
        draft,
        generation_id as u64,
        generation_digest,
        format!("{DECISION_ID_PREFIX}{decision_uuid}"),
        format!("{RUN_ID_PREFIX}{run_uuid}"),
        now,
    )?;
    let duplicate: i64 = transaction.query_row(
        "SELECT COUNT(*) FROM router_shadow_decisions
         WHERE decision_id = ?1 OR router_run_id = ?2",
        params![decision.decision_id, decision.router_run_id],
        |row| row.get(0),
    )?;
    if duplicate != 0 {
        return Err(RouterShadowStoreError::DuplicateDecision);
    }
    let requested_model = serde_json::to_string(&decision.requested_model).map_err(json_error)?;
    let proposed_model = decision
        .proposed_model
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(json_error)?;
    let features = serde_json::to_string(&decision.required_features).map_err(json_error)?;
    let privacy = serde_json::to_string(&decision.privacy).map_err(json_error)?;
    transaction.execute(
        "INSERT INTO router_shadow_decisions (
            schema_version, generation_id, generation_digest, decision_id, router_run_id, decided_at, source,
            client_class, request_class, policy_digest, route_plan_digest, decision_stage,
            routing_mode, task_class, task_classification_source, requested_model_json,
            proposed_model_json, proposed_endpoint_identity_digest, required_features_json,
            streaming_intent, execution_model_invariant, route_mutation_applied,
            promotion_eligible, privacy_json, canonical_digest
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
            ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25
         )",
        params![
            decision.schema_version as i64,
            decision.generation_id as i64,
            decision.generation_digest,
            decision.decision_id,
            decision.router_run_id,
            decision.decided_at,
            decision.source.as_db(),
            decision.client_class.as_db(),
            decision.request_class.as_db(),
            decision.policy_digest,
            decision.route_plan_digest,
            decision.decision_stage.as_db(),
            decision.routing_mode.as_db(),
            decision.task_class.as_db(),
            decision.task_classification_source.as_db(),
            requested_model,
            proposed_model,
            decision.proposed_endpoint_identity_digest,
            features,
            decision.streaming_intent.as_db(),
            decision.execution_model_invariant.as_db(),
            i64::from(decision.route_mutation_applied),
            i64::from(decision.promotion_eligible),
            privacy,
            decision.canonical_digest,
        ],
    )?;
    transaction.commit()?;
    Ok(decision)
}

pub(crate) fn complete_router_shadow_run(
    connection: &mut Connection,
    draft: RouterShadowCompletionDraft,
) -> Result<RouterShadowCompletionV1, RouterShadowStoreError> {
    complete_router_shadow_run_internal(connection, draft, None, Uuid::new_v4())
}

pub(super) fn complete_router_shadow_run_at(
    connection: &mut Connection,
    draft: RouterShadowCompletionDraft,
    now: DateTime<Utc>,
    completion_uuid: Uuid,
) -> Result<RouterShadowCompletionV1, RouterShadowStoreError> {
    complete_router_shadow_run_internal(connection, draft, Some(now), completion_uuid)
}

pub(super) fn complete_router_shadow_run_internal(
    connection: &mut Connection,
    draft: RouterShadowCompletionDraft,
    injected_now: Option<DateTime<Utc>>,
    completion_uuid: Uuid,
) -> Result<RouterShadowCompletionV1, RouterShadowStoreError> {
    initialize_router_shadow_schema(connection)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let now = injected_now.unwrap_or_else(Utc::now);
    let duplicate: i64 = transaction.query_row(
        "SELECT COUNT(*) FROM router_shadow_completions WHERE router_run_id = ?1",
        params![draft.router_run_id],
        |row| row.get(0),
    )?;
    if duplicate != 0 {
        return Err(RouterShadowStoreError::DuplicateCompletion);
    }
    let decision = load_router_shadow_decision_from_connection(&transaction, &draft.router_run_id)?
        .ok_or(RouterShadowStoreError::UnknownDecision)?;
    let completion = RouterShadowCompletionV1::from_draft(
        draft,
        &decision,
        format!("{COMPLETION_ID_PREFIX}{completion_uuid}"),
        now,
    )?;
    validate_completion_binding(&decision, &completion)?;
    let forwarded_model = serde_json::to_string(&completion.forwarded_model).map_err(json_error)?;
    let provider_model = completion
        .provider_reported_model
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(json_error)?;
    transaction.execute(
        "INSERT INTO router_shadow_completions (
            schema_version, completion_id, router_run_id, completed_at, actual_transport,
            forwarded_model_json, provider_reported_model_json, model_preserved,
            upstream_started, response_headers_received, delivery_completed, status_code,
            transport_outcome, latency_ms, clock_evidence, cost_evidence_state,
            provider_billed_cost_microunits, quality_evidence_state, rework_evidence_state,
            failure_class, decision_digest, policy_digest, route_plan_digest, canonical_digest
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
            ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24
         )",
        params![
            completion.schema_version as i64,
            completion.completion_id,
            completion.router_run_id,
            completion.completed_at,
            completion.actual_transport.as_db(),
            forwarded_model,
            provider_model,
            i64::from(completion.model_preserved),
            i64::from(completion.upstream_started),
            i64::from(completion.response_headers_received),
            i64::from(completion.delivery_completed),
            completion.status_code.map(i64::from),
            completion.transport_outcome.as_db(),
            completion.latency_ms as i64,
            completion.clock_evidence.as_db(),
            completion.cost_evidence_state.as_db(),
            completion
                .provider_billed_cost_microunits
                .map(|value| value as i64),
            completion.quality_evidence_state.as_db(),
            completion.rework_evidence_state.as_db(),
            completion
                .failure_class
                .map(RouterShadowFailureClass::as_db),
            completion.decision_digest,
            completion.policy_digest,
            completion.route_plan_digest,
            completion.canonical_digest,
        ],
    )?;
    transaction.commit()?;
    Ok(completion)
}

#[cfg(test)]
pub(crate) fn insert_router_shadow_decision_at_for_tests(
    connection: &mut Connection,
    draft: RouterShadowDecisionDraft,
    now: DateTime<Utc>,
    decision_uuid: Uuid,
    run_uuid: Uuid,
) -> Result<RouterShadowDecisionV1, RouterShadowStoreError> {
    insert_router_shadow_decision_at(connection, draft, now, decision_uuid, run_uuid)
}

#[cfg(test)]
pub(crate) fn complete_router_shadow_run_at_for_tests(
    connection: &mut Connection,
    draft: RouterShadowCompletionDraft,
    now: DateTime<Utc>,
    completion_uuid: Uuid,
) -> Result<RouterShadowCompletionV1, RouterShadowStoreError> {
    complete_router_shadow_run_at(connection, draft, now, completion_uuid)
}
