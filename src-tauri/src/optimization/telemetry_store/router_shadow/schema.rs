use super::support::*;
use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CanonicalRouterShadowGeneration<'a> {
    schema_version: u32,
    generation_id: u64,
    created_at: &'a str,
}

pub(super) fn router_shadow_generation_digest(
    generation_id: u64,
    created_at: &str,
) -> Result<String, RouterShadowStoreError> {
    canonical_sha256(&CanonicalRouterShadowGeneration {
        schema_version: ROUTER_SHADOW_SCHEMA_VERSION,
        generation_id,
        created_at,
    })
}

pub(super) fn insert_router_shadow_generation(
    connection: &Connection,
    generation_id: i64,
    now: DateTime<Utc>,
) -> Result<String, RouterShadowStoreError> {
    let generation_id_u64 = to_u64(generation_id, "generation ID")?;
    let created_at = canonical_timestamp(now);
    let canonical_digest = router_shadow_generation_digest(generation_id_u64, &created_at)?;
    connection.execute(
        "INSERT INTO router_shadow_generations (\
            schema_version, generation_id, created_at, canonical_digest\
         ) VALUES (?1, ?2, ?3, ?4)",
        params![
            ROUTER_SHADOW_SCHEMA_VERSION as i64,
            generation_id,
            created_at,
            &canonical_digest,
        ],
    )?;
    Ok(canonical_digest)
}

pub(super) fn validate_router_shadow_generation(
    connection: &Connection,
    generation_id: u64,
) -> Result<String, RouterShadowStoreError> {
    let row = connection
        .query_row(
            "SELECT schema_version, created_at, canonical_digest \
             FROM router_shadow_generations WHERE generation_id = ?1",
            params![generation_id as i64],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((schema_version, created_at, canonical_digest)) = row else {
        return Err(RouterShadowStoreError::Corrupt(
            "decision references a missing generation".into(),
        ));
    };
    if to_u32(schema_version, "generation schema")? != ROUTER_SHADOW_SCHEMA_VERSION {
        return Err(RouterShadowStoreError::Corrupt(
            "unsupported generation schema".into(),
        ));
    }
    require_canonical_timestamp(&created_at, "generation timestamp")?;
    validate_digest(&canonical_digest, "generation digest")?;
    if canonical_digest != router_shadow_generation_digest(generation_id, &created_at)? {
        return Err(RouterShadowStoreError::Corrupt(
            "generation canonical digest mismatch".into(),
        ));
    }
    Ok(canonical_digest)
}

pub(crate) fn initialize_router_shadow_schema(
    connection: &Connection,
) -> Result<(), RouterShadowStoreError> {
    connection.busy_timeout(StdDuration::from_secs(SQLITE_BUSY_TIMEOUT_SECONDS))?;
    connection.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS router_shadow_generations (
            schema_version INTEGER NOT NULL,
            generation_id INTEGER PRIMARY KEY,
            created_at TEXT NOT NULL,
            canonical_digest TEXT NOT NULL UNIQUE,
            CHECK (schema_version = 1),
            CHECK (generation_id > 0)
         );
         CREATE TABLE IF NOT EXISTS router_shadow_decisions (
            schema_version INTEGER NOT NULL,
            generation_id INTEGER NOT NULL,
            generation_digest TEXT NOT NULL,
            decision_id TEXT PRIMARY KEY,
            router_run_id TEXT NOT NULL UNIQUE,
            decided_at TEXT NOT NULL,
            source TEXT NOT NULL,
            client_class TEXT NOT NULL,
            request_class TEXT NOT NULL,
            policy_digest TEXT NOT NULL,
            route_plan_digest TEXT NOT NULL,
            decision_stage TEXT NOT NULL,
            routing_mode TEXT NOT NULL,
            task_class TEXT NOT NULL,
            task_classification_source TEXT NOT NULL,
            requested_model_json TEXT NOT NULL,
            proposed_model_json TEXT,
            proposed_endpoint_identity_digest TEXT,
            required_features_json TEXT NOT NULL,
            streaming_intent TEXT NOT NULL,
            execution_model_invariant TEXT NOT NULL,
            route_mutation_applied INTEGER NOT NULL CHECK (route_mutation_applied = 0),
            promotion_eligible INTEGER NOT NULL CHECK (promotion_eligible = 0),
            privacy_json TEXT NOT NULL,
            canonical_digest TEXT NOT NULL UNIQUE,
            CHECK (schema_version = 1),
            FOREIGN KEY (generation_id) REFERENCES router_shadow_generations(generation_id)
                ON UPDATE RESTRICT ON DELETE RESTRICT
         );
         CREATE TABLE IF NOT EXISTS router_shadow_completions (
            schema_version INTEGER NOT NULL,
            completion_id TEXT PRIMARY KEY,
            router_run_id TEXT NOT NULL UNIQUE,
            completed_at TEXT NOT NULL,
            actual_transport TEXT NOT NULL,
            forwarded_model_json TEXT NOT NULL,
            provider_reported_model_json TEXT,
            model_preserved INTEGER NOT NULL CHECK (model_preserved IN (0, 1)),
            upstream_started INTEGER NOT NULL CHECK (upstream_started IN (0, 1)),
            response_headers_received INTEGER NOT NULL CHECK (response_headers_received IN (0, 1)),
            delivery_completed INTEGER NOT NULL CHECK (delivery_completed IN (0, 1)),
            status_code INTEGER,
            transport_outcome TEXT NOT NULL,
            latency_ms INTEGER NOT NULL,
            clock_evidence TEXT NOT NULL,
            cost_evidence_state TEXT NOT NULL,
            provider_billed_cost_microunits INTEGER,
            quality_evidence_state TEXT NOT NULL,
            rework_evidence_state TEXT NOT NULL,
            failure_class TEXT,
            decision_digest TEXT NOT NULL,
            policy_digest TEXT NOT NULL,
            route_plan_digest TEXT NOT NULL,
            canonical_digest TEXT NOT NULL UNIQUE,
            CHECK (schema_version = 1),
            FOREIGN KEY (router_run_id) REFERENCES router_shadow_decisions(router_run_id)
                ON UPDATE RESTRICT ON DELETE RESTRICT
         );
         CREATE TRIGGER IF NOT EXISTS router_shadow_generations_no_update
         BEFORE UPDATE ON router_shadow_generations BEGIN
            SELECT RAISE(ABORT, 'router_shadow_generations is append-only');
         END;
         CREATE TRIGGER IF NOT EXISTS router_shadow_generations_no_delete
         BEFORE DELETE ON router_shadow_generations BEGIN
            SELECT RAISE(ABORT, 'router_shadow_generations is append-only');
         END;
         CREATE TRIGGER IF NOT EXISTS router_shadow_decisions_no_update
         BEFORE UPDATE ON router_shadow_decisions BEGIN
            SELECT RAISE(ABORT, 'router_shadow_decisions is append-only');
         END;
         CREATE TRIGGER IF NOT EXISTS router_shadow_decisions_no_delete
         BEFORE DELETE ON router_shadow_decisions BEGIN
            SELECT RAISE(ABORT, 'router_shadow_decisions is append-only');
         END;
         CREATE TRIGGER IF NOT EXISTS router_shadow_completions_no_update
         BEFORE UPDATE ON router_shadow_completions BEGIN
            SELECT RAISE(ABORT, 'router_shadow_completions is append-only');
         END;
         CREATE TRIGGER IF NOT EXISTS router_shadow_completions_no_delete
         BEFORE DELETE ON router_shadow_completions BEGIN
            SELECT RAISE(ABORT, 'router_shadow_completions is append-only');
         END;",
    )?;
    Ok(())
}
