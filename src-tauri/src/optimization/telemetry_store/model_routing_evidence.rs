use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::Serialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::optimization::model_routing::{
    aggregate_model_routing_evidence, ModelRouteDecision, ModelRoutingEvidenceArm,
    ModelRoutingEvidenceObservation, ModelRoutingStage,
};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingEvidenceArtifact {
    pub(crate) schema_version: u32,
    pub(crate) evidence_class: &'static str,
    pub(crate) minimum_samples: u64,
    pub(crate) baseline: ModelRoutingEvidenceArmMetrics,
    pub(crate) candidate: ModelRoutingEvidenceArmMetrics,
    pub(crate) provenance: ModelRoutingEvidenceProvenance,
    pub(crate) promotion_eligible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingEvidenceArmMetrics {
    pub(crate) sample_count: u64,
    pub(crate) successful_task_count: u64,
    pub(crate) success_rate_bps: u32,
    pub(crate) quality_score_bps: u32,
    pub(crate) p95_latency_ms: u64,
    pub(crate) successful_task_cost_micros: u64,
    pub(crate) follow_up_rework_rate_bps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingEvidenceProvenance {
    pub(crate) task_class: String,
    pub(crate) baseline_model: String,
    pub(crate) candidate_model: String,
    pub(crate) source: &'static str,
    pub(crate) cost_attribution: &'static str,
    pub(crate) provider_id: Option<String>,
    pub(crate) run_id: String,
    pub(crate) captured_at: String,
}

/// Durable, Router-owned reference for one native completion. It contains
/// bounded metadata and an integrity digest only; raw task text, prompts,
/// responses, paths, provider payloads, and replay inputs are excluded.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelRoutingDecisionReference {
    pub(crate) schema_version: u32,
    pub(crate) decision_id: String,
    pub(crate) run_id: String,
    pub(crate) captured_at: String,
    pub(crate) task_class: String,
    pub(crate) decision_stage: String,
    pub(crate) routing_mode: String,
    pub(crate) evidence_digest: String,
}

const MAX_MODEL_ROUTING_EVIDENCE_EVENTS_PER_RUN: i64 = 10_000;
const MAX_MODEL_ROUTING_DECISION_REFERENCES: usize = 64;
const MODEL_ROUTING_DECISION_REFERENCE_SCHEMA_VERSION: u32 = 1;
const OBSERVE_ONLY_ROUTING_MODE: &str = "observe_only";

#[derive(Debug, Clone)]
struct NormalizedModelRoutingEvidenceObservation {
    run_id: String,
    captured_at: String,
    task_class: String,
    arm: String,
    baseline_model: String,
    candidate_model: String,
    succeeded: bool,
    successful_task_cost_microunits: Option<u64>,
    quality_score_bps: u32,
    latency_ms: u64,
    follow_up_rework: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CanonicalModelRoutingDecisionReceipt<'a> {
    schema_version: u32,
    decision_id: &'a str,
    run_id: &'a str,
    captured_at: &'a str,
    task_class: &'a str,
    arm: &'a str,
    baseline_model: &'a str,
    candidate_model: &'a str,
    decision_stage: &'a str,
    routing_mode: &'a str,
    succeeded: bool,
    successful_task_cost_microunits: Option<u64>,
    quality_score_bps: u32,
    latency_ms: u64,
    follow_up_rework: bool,
}

mod evidence;
mod references;

pub(crate) use evidence::*;
pub(crate) use references::*;
