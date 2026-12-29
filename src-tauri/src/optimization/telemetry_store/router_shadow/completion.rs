use super::support::*;
use super::*;

#[derive(Debug, Clone)]
pub(crate) struct RouterShadowCompletionDraft {
    pub(crate) router_run_id: String,
    pub(crate) actual_transport: RouterShadowTransport,
    pub(crate) forwarded_model: RouterShadowModelIdentity,
    pub(crate) provider_reported_model: Option<RouterShadowModelIdentity>,
    pub(crate) upstream_started: bool,
    pub(crate) response_headers_received: bool,
    pub(crate) delivery_completed: bool,
    pub(crate) status_code: Option<u16>,
    pub(crate) transport_outcome: RouterShadowOutcome,
    pub(crate) observed_monotonic_latency_ms: Option<u64>,
    pub(crate) cost_evidence_state: RouterShadowCostEvidenceState,
    pub(crate) provider_billed_cost_microunits: Option<u64>,
    pub(crate) failure_class: Option<RouterShadowFailureClass>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RouterShadowCompletionV1 {
    pub(crate) schema_version: u32,
    pub(crate) completion_id: String,
    pub(crate) router_run_id: String,
    pub(crate) completed_at: String,
    pub(crate) actual_transport: RouterShadowTransport,
    pub(crate) forwarded_model: RouterShadowModelIdentity,
    pub(crate) provider_reported_model: Option<RouterShadowModelIdentity>,
    pub(crate) model_preserved: bool,
    pub(crate) upstream_started: bool,
    pub(crate) response_headers_received: bool,
    pub(crate) delivery_completed: bool,
    pub(crate) status_code: Option<u16>,
    pub(crate) transport_outcome: RouterShadowOutcome,
    pub(crate) latency_ms: u64,
    pub(crate) clock_evidence: RouterShadowClockEvidence,
    pub(crate) cost_evidence_state: RouterShadowCostEvidenceState,
    pub(crate) provider_billed_cost_microunits: Option<u64>,
    pub(crate) quality_evidence_state: RouterShadowQualityEvidenceState,
    pub(crate) rework_evidence_state: RouterShadowReworkEvidenceState,
    pub(crate) failure_class: Option<RouterShadowFailureClass>,
    pub(crate) decision_digest: String,
    pub(crate) policy_digest: String,
    pub(crate) route_plan_digest: String,
    pub(crate) canonical_digest: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CanonicalRouterShadowCompletion<'a> {
    schema_version: u32,
    completion_id: &'a str,
    router_run_id: &'a str,
    completed_at: &'a str,
    actual_transport: RouterShadowTransport,
    forwarded_model: &'a RouterShadowModelIdentity,
    provider_reported_model: Option<&'a RouterShadowModelIdentity>,
    model_preserved: bool,
    upstream_started: bool,
    response_headers_received: bool,
    delivery_completed: bool,
    status_code: Option<u16>,
    transport_outcome: RouterShadowOutcome,
    latency_ms: u64,
    clock_evidence: RouterShadowClockEvidence,
    cost_evidence_state: RouterShadowCostEvidenceState,
    provider_billed_cost_microunits: Option<u64>,
    quality_evidence_state: RouterShadowQualityEvidenceState,
    rework_evidence_state: RouterShadowReworkEvidenceState,
    failure_class: Option<RouterShadowFailureClass>,
    decision_digest: &'a str,
    policy_digest: &'a str,
    route_plan_digest: &'a str,
}

impl RouterShadowCompletionV1 {
    pub(super) fn from_draft(
        mut draft: RouterShadowCompletionDraft,
        decision: &RouterShadowDecisionV1,
        completion_id: String,
        completed_at: DateTime<Utc>,
    ) -> Result<Self, RouterShadowStoreError> {
        let decided_at = parse_timestamp(&decision.decided_at, "decision timestamp")?;
        let elapsed = completed_at.signed_duration_since(decided_at);
        let model_preserved = draft.forwarded_model == decision.requested_model;
        let (latency_ms, clock_evidence) = match draft.observed_monotonic_latency_ms {
            Some(value) => {
                if value >= ROUTER_SHADOW_COMPLETION_WINDOW_MS {
                    return Err(RouterShadowStoreError::Expired);
                }
                (value, RouterShadowClockEvidence::MonotonicObserved)
            }
            None if elapsed < Duration::zero() => {
                draft.transport_outcome = RouterShadowOutcome::ClockAnomaly;
                draft.failure_class = Some(RouterShadowFailureClass::ClockRollback);
                draft.upstream_started = false;
                draft.response_headers_received = false;
                draft.delivery_completed = false;
                draft.status_code = None;
                draft.provider_reported_model = None;
                draft.cost_evidence_state = RouterShadowCostEvidenceState::Unavailable;
                draft.provider_billed_cost_microunits = None;
                (0, RouterShadowClockEvidence::ClockRollbackDetected)
            }
            None => {
                if elapsed >= Duration::hours(ROUTER_SHADOW_COMPLETION_WINDOW_HOURS) {
                    return Err(RouterShadowStoreError::Expired);
                }
                (
                    elapsed.num_milliseconds() as u64,
                    RouterShadowClockEvidence::WallClockObserved,
                )
            }
        };
        if clock_evidence != RouterShadowClockEvidence::ClockRollbackDetected && !model_preserved {
            draft.transport_outcome = RouterShadowOutcome::IntegrityFailure;
            draft.failure_class = Some(RouterShadowFailureClass::Integrity);
        }
        let mut completion = Self {
            schema_version: ROUTER_SHADOW_SCHEMA_VERSION,
            completion_id,
            router_run_id: draft.router_run_id,
            completed_at: canonical_timestamp(completed_at),
            actual_transport: draft.actual_transport,
            forwarded_model: draft.forwarded_model,
            provider_reported_model: draft.provider_reported_model,
            model_preserved,
            upstream_started: draft.upstream_started,
            response_headers_received: draft.response_headers_received,
            delivery_completed: draft.delivery_completed,
            status_code: draft.status_code,
            transport_outcome: draft.transport_outcome,
            latency_ms,
            clock_evidence,
            cost_evidence_state: draft.cost_evidence_state,
            provider_billed_cost_microunits: draft.provider_billed_cost_microunits,
            quality_evidence_state: RouterShadowQualityEvidenceState::NotCollected,
            rework_evidence_state: RouterShadowReworkEvidenceState::NotCollected,
            failure_class: draft.failure_class,
            decision_digest: decision.canonical_digest.clone(),
            policy_digest: decision.policy_digest.clone(),
            route_plan_digest: decision.route_plan_digest.clone(),
            canonical_digest: String::new(),
        };
        completion.validate_content()?;
        completion.canonical_digest = completion.expected_digest()?;
        Ok(completion)
    }

    pub(crate) fn validate(&self) -> Result<(), RouterShadowStoreError> {
        self.validate_content()?;
        validate_digest(&self.canonical_digest, "completion digest")?;
        if self.canonical_digest != self.expected_digest()? {
            return Err(RouterShadowStoreError::Corrupt(
                "completion canonical digest mismatch".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn integrity_verified(&self) -> bool {
        self.model_preserved
            && !matches!(
                self.transport_outcome,
                RouterShadowOutcome::IntegrityFailure | RouterShadowOutcome::ClockAnomaly
            )
    }

    pub(super) fn validate_content(&self) -> Result<(), RouterShadowStoreError> {
        if self.schema_version != ROUTER_SHADOW_SCHEMA_VERSION {
            return Err(RouterShadowStoreError::Validation(
                "unsupported completion schema".into(),
            ));
        }
        validate_prefixed_uuid(&self.completion_id, COMPLETION_ID_PREFIX, "completion ID")?;
        validate_prefixed_uuid(&self.router_run_id, RUN_ID_PREFIX, "router run ID")?;
        require_canonical_timestamp(&self.completed_at, "completion timestamp")?;
        self.forwarded_model.validate()?;
        if self.forwarded_model.provenance != RouterShadowModelProvenance::VerifiedEndpointCatalog {
            return Err(RouterShadowStoreError::Validation(
                "forwarded model identity requires the verified endpoint catalog".into(),
            ));
        }
        if let Some(model) = &self.provider_reported_model {
            model.validate()?;
            if model.provenance != RouterShadowModelProvenance::ProviderResponseCatalogMatch {
                return Err(RouterShadowStoreError::Validation(
                    "provider-reported model identity requires a catalog-matched response".into(),
                ));
            }
        }
        validate_digest(&self.decision_digest, "decision digest")?;
        validate_digest(&self.policy_digest, "policy digest")?;
        validate_digest(&self.route_plan_digest, "route-plan digest")?;
        if self.latency_ms > i64::MAX as u64
            || self
                .provider_billed_cost_microunits
                .is_some_and(|value| value > i64::MAX as u64)
        {
            return Err(RouterShadowStoreError::Validation(
                "latency or provider cost exceeds SQLite range".into(),
            ));
        }
        match self.cost_evidence_state {
            RouterShadowCostEvidenceState::Unavailable
                if self.provider_billed_cost_microunits.is_some() =>
            {
                return Err(RouterShadowStoreError::Validation(
                    "unavailable cost evidence cannot contain a value".into(),
                ));
            }
            RouterShadowCostEvidenceState::ProviderReported
                if self.provider_billed_cost_microunits.is_none() || !self.upstream_started =>
            {
                return Err(RouterShadowStoreError::Validation(
                    "provider cost requires an upstream request and value".into(),
                ));
            }
            _ => {}
        }
        if self.provider_reported_model.is_some() && !self.upstream_started {
            return Err(RouterShadowStoreError::Validation(
                "provider model identity requires an upstream request".into(),
            ));
        }
        if self.response_headers_received && !self.upstream_started {
            return Err(RouterShadowStoreError::Validation(
                "response headers require an upstream request".into(),
            ));
        }
        if self.response_headers_received != self.status_code.is_some() {
            return Err(RouterShadowStoreError::Validation(
                "status and response-header evidence must agree".into(),
            ));
        }
        if self
            .status_code
            .is_some_and(|status| !(100..=599).contains(&status))
        {
            return Err(RouterShadowStoreError::Validation(
                "status code is outside the HTTP range".into(),
            ));
        }
        if self.delivery_completed && !self.response_headers_received {
            return Err(RouterShadowStoreError::Validation(
                "completed delivery requires response headers".into(),
            ));
        }
        if self.clock_evidence != RouterShadowClockEvidence::ClockRollbackDetected
            && self.latency_ms >= ROUTER_SHADOW_COMPLETION_WINDOW_MS
        {
            return Err(RouterShadowStoreError::Validation(
                "latency is outside the exclusive completion window".into(),
            ));
        }
        match self.transport_outcome {
            RouterShadowOutcome::Completed => {
                if !self.model_preserved
                    || !self.delivery_completed
                    || !self
                        .status_code
                        .is_some_and(|status| (200..=299).contains(&status))
                    || self.failure_class.is_some()
                {
                    return Err(RouterShadowStoreError::Validation(
                        "completed transport requires preserved model, delivered 2xx, and no failure"
                            .into(),
                    ));
                }
            }
            RouterShadowOutcome::HttpError => {
                if !self.model_preserved
                    || !self
                        .status_code
                        .is_some_and(|status| (300..=599).contains(&status))
                    || self.failure_class != Some(RouterShadowFailureClass::HttpStatus)
                {
                    return Err(RouterShadowStoreError::Validation(
                        "HTTP error evidence is inconsistent".into(),
                    ));
                }
            }
            RouterShadowOutcome::ConnectFailure => {
                if !self.model_preserved
                    || self.upstream_started
                    || self.response_headers_received
                    || self.delivery_completed
                    || self.failure_class != Some(RouterShadowFailureClass::Connect)
                {
                    return Err(RouterShadowStoreError::Validation(
                        "connection failure evidence is inconsistent".into(),
                    ));
                }
            }
            RouterShadowOutcome::Timeout => {
                if !self.model_preserved
                    || self.delivery_completed
                    || self.failure_class != Some(RouterShadowFailureClass::Timeout)
                {
                    return Err(RouterShadowStoreError::Validation(
                        "timeout evidence is inconsistent".into(),
                    ));
                }
            }
            RouterShadowOutcome::StreamFailure => {
                if !self.model_preserved
                    || !self.upstream_started
                    || self.delivery_completed
                    || !matches!(
                        self.failure_class,
                        Some(RouterShadowFailureClass::UpstreamRead)
                            | Some(RouterShadowFailureClass::DownstreamWrite)
                    )
                {
                    return Err(RouterShadowStoreError::Validation(
                        "stream failure evidence is inconsistent".into(),
                    ));
                }
            }
            RouterShadowOutcome::ClientDisconnected => {
                if !self.model_preserved
                    || self.delivery_completed
                    || self.failure_class != Some(RouterShadowFailureClass::ClientDisconnect)
                {
                    return Err(RouterShadowStoreError::Validation(
                        "client disconnect evidence is inconsistent".into(),
                    ));
                }
            }
            RouterShadowOutcome::IntegrityFailure => {
                if self.model_preserved
                    || self.failure_class != Some(RouterShadowFailureClass::Integrity)
                {
                    return Err(RouterShadowStoreError::Validation(
                        "integrity failure requires a model mismatch".into(),
                    ));
                }
            }
            RouterShadowOutcome::ClockAnomaly => {
                if self.clock_evidence != RouterShadowClockEvidence::ClockRollbackDetected
                    || self.latency_ms != 0
                    || self.upstream_started
                    || self.response_headers_received
                    || self.delivery_completed
                    || self.failure_class != Some(RouterShadowFailureClass::ClockRollback)
                {
                    return Err(RouterShadowStoreError::Validation(
                        "clock anomaly evidence is inconsistent".into(),
                    ));
                }
            }
        }
        if self.clock_evidence == RouterShadowClockEvidence::ClockRollbackDetected
            && self.transport_outcome != RouterShadowOutcome::ClockAnomaly
        {
            return Err(RouterShadowStoreError::Validation(
                "clock rollback evidence requires the clock-anomaly terminal".into(),
            ));
        }
        Ok(())
    }

    pub(super) fn expected_digest(&self) -> Result<String, RouterShadowStoreError> {
        canonical_sha256(&CanonicalRouterShadowCompletion {
            schema_version: self.schema_version,
            completion_id: &self.completion_id,
            router_run_id: &self.router_run_id,
            completed_at: &self.completed_at,
            actual_transport: self.actual_transport,
            forwarded_model: &self.forwarded_model,
            provider_reported_model: self.provider_reported_model.as_ref(),
            model_preserved: self.model_preserved,
            upstream_started: self.upstream_started,
            response_headers_received: self.response_headers_received,
            delivery_completed: self.delivery_completed,
            status_code: self.status_code,
            transport_outcome: self.transport_outcome,
            latency_ms: self.latency_ms,
            clock_evidence: self.clock_evidence,
            cost_evidence_state: self.cost_evidence_state,
            provider_billed_cost_microunits: self.provider_billed_cost_microunits,
            quality_evidence_state: self.quality_evidence_state,
            rework_evidence_state: self.rework_evidence_state,
            failure_class: self.failure_class,
            decision_digest: &self.decision_digest,
            policy_digest: &self.policy_digest,
            route_plan_digest: &self.route_plan_digest,
        })
    }

    #[cfg(test)]
    pub(crate) fn canonical_json_for_tests(&self) -> String {
        serde_json::to_string(&CanonicalRouterShadowCompletion {
            schema_version: self.schema_version,
            completion_id: &self.completion_id,
            router_run_id: &self.router_run_id,
            completed_at: &self.completed_at,
            actual_transport: self.actual_transport,
            forwarded_model: &self.forwarded_model,
            provider_reported_model: self.provider_reported_model.as_ref(),
            model_preserved: self.model_preserved,
            upstream_started: self.upstream_started,
            response_headers_received: self.response_headers_received,
            delivery_completed: self.delivery_completed,
            status_code: self.status_code,
            transport_outcome: self.transport_outcome,
            latency_ms: self.latency_ms,
            clock_evidence: self.clock_evidence,
            cost_evidence_state: self.cost_evidence_state,
            provider_billed_cost_microunits: self.provider_billed_cost_microunits,
            quality_evidence_state: self.quality_evidence_state,
            rework_evidence_state: self.rework_evidence_state,
            failure_class: self.failure_class,
            decision_digest: &self.decision_digest,
            policy_digest: &self.policy_digest,
            route_plan_digest: &self.route_plan_digest,
        })
        .expect("canonical Router shadow completion JSON")
    }
}
