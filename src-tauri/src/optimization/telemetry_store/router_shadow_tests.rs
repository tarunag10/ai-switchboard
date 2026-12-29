use std::{
    fs,
    sync::{Arc, Barrier},
    thread,
};

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use tempfile::tempdir;
use uuid::Uuid;

use super::router_shadow::*;

const DECIDED_AT: &str = "2026-08-24T00:00:00.000Z";
const POLICY_DIGEST: &str =
    "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const ROUTE_DIGEST: &str =
    "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const MODEL_DIGEST: &str =
    "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const CANDIDATE_MODEL_DIGEST: &str =
    "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
const ENDPOINT_DIGEST: &str =
    "sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

fn timestamp(value: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(value)
        .expect("test timestamp")
        .with_timezone(&Utc)
}

fn uuid(value: u128) -> Uuid {
    Uuid::from_u128(value)
}

fn model(identity_digest: &str) -> RouterShadowModelIdentity {
    RouterShadowModelIdentity {
        provenance: RouterShadowModelProvenance::VerifiedEndpointCatalog,
        identity_digest: identity_digest.into(),
    }
}

fn decision_draft() -> RouterShadowDecisionDraft {
    RouterShadowDecisionDraft {
        source: RouterShadowSource::NativeProxyDirect,
        client_class: RouterShadowClientClass::Codex,
        request_class: RouterShadowRequestClass::OpenAiResponses,
        policy_digest: POLICY_DIGEST.into(),
        route_plan_digest: ROUTE_DIGEST.into(),
        decision_stage: RouterShadowDecisionStage::Observe,
        routing_mode: RouterShadowMode::ObserveOnly,
        task_class: RouterShadowTaskClass::CodeGeneration,
        task_classification_source: RouterShadowTaskClassificationSource::FixedRules,
        requested_model: model(MODEL_DIGEST),
        proposed_model: Some(model(CANDIDATE_MODEL_DIGEST)),
        proposed_endpoint_identity_digest: Some(ENDPOINT_DIGEST.into()),
        required_features: vec![
            RouterShadowFeature::Vision,
            RouterShadowFeature::Streaming,
            RouterShadowFeature::Tools,
        ],
        streaming_intent: RouterShadowStreamingIntent::Streaming,
    }
}

fn completion_draft(router_run_id: &str) -> RouterShadowCompletionDraft {
    RouterShadowCompletionDraft {
        router_run_id: router_run_id.into(),
        actual_transport: RouterShadowTransport::DirectOpenAi,
        forwarded_model: model(MODEL_DIGEST),
        provider_reported_model: Some(RouterShadowModelIdentity {
            provenance: RouterShadowModelProvenance::ProviderResponseCatalogMatch,
            identity_digest: MODEL_DIGEST.into(),
        }),
        upstream_started: true,
        response_headers_received: true,
        delivery_completed: true,
        status_code: Some(200),
        transport_outcome: RouterShadowOutcome::Completed,
        observed_monotonic_latency_ms: Some(1_250),
        cost_evidence_state: RouterShadowCostEvidenceState::ProviderReported,
        provider_billed_cost_microunits: Some(42),
        failure_class: None,
    }
}

fn insert_at(
    connection: &mut Connection,
    index: u128,
    decided_at: DateTime<Utc>,
) -> RouterShadowDecisionV1 {
    insert_router_shadow_decision_at_for_tests(
        connection,
        decision_draft(),
        decided_at,
        uuid(index * 2 + 1),
        uuid(index * 2 + 2),
    )
    .expect("insert Router shadow decision")
}

fn complete_at(
    connection: &mut Connection,
    decision: &RouterShadowDecisionV1,
    completed_at: DateTime<Utc>,
) -> Result<RouterShadowCompletionV1, RouterShadowStoreError> {
    complete_router_shadow_run_at_for_tests(
        connection,
        completion_draft(&decision.router_run_id),
        completed_at,
        uuid(3),
    )
}

fn sha256(value: &str) -> String {
    format!("sha256:{:x}", Sha256::digest(value.as_bytes()))
}

mod canonical;
mod completion;
mod store;
