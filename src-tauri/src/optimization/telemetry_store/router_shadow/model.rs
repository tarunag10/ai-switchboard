use super::support::*;
use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RouterShadowModelIdentity {
    pub(crate) provenance: RouterShadowModelProvenance,
    pub(crate) identity_digest: String,
}

impl RouterShadowModelIdentity {
    pub(super) fn validate(&self) -> Result<(), RouterShadowStoreError> {
        validate_digest(&self.identity_digest, "model identity digest")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RouterShadowPrivacyV1 {
    pub(crate) request_body_retained: bool,
    pub(crate) response_body_retained: bool,
    pub(crate) prompt_retained: bool,
    pub(crate) headers_retained: bool,
    pub(crate) credentials_retained: bool,
    pub(crate) tool_payloads_retained: bool,
    pub(crate) filesystem_paths_retained: bool,
    pub(crate) endpoint_urls_retained: bool,
    pub(crate) provider_request_ids_retained: bool,
    pub(crate) request_body_hash_retained: bool,
}

impl RouterShadowPrivacyV1 {
    pub(super) fn validate(&self) -> Result<(), RouterShadowStoreError> {
        if self.request_body_retained
            || self.response_body_retained
            || self.prompt_retained
            || self.headers_retained
            || self.credentials_retained
            || self.tool_payloads_retained
            || self.filesystem_paths_retained
            || self.endpoint_urls_retained
            || self.provider_request_ids_retained
            || self.request_body_hash_retained
        {
            return Err(RouterShadowStoreError::Validation(
                "privacy attestations must declare every content category unretained".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RouterShadowDecisionDraft {
    pub(crate) source: RouterShadowSource,
    pub(crate) client_class: RouterShadowClientClass,
    pub(crate) request_class: RouterShadowRequestClass,
    pub(crate) policy_digest: String,
    pub(crate) route_plan_digest: String,
    pub(crate) decision_stage: RouterShadowDecisionStage,
    pub(crate) routing_mode: RouterShadowMode,
    pub(crate) task_class: RouterShadowTaskClass,
    pub(crate) task_classification_source: RouterShadowTaskClassificationSource,
    pub(crate) requested_model: RouterShadowModelIdentity,
    pub(crate) proposed_model: Option<RouterShadowModelIdentity>,
    pub(crate) proposed_endpoint_identity_digest: Option<String>,
    pub(crate) required_features: Vec<RouterShadowFeature>,
    pub(crate) streaming_intent: RouterShadowStreamingIntent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RouterShadowDecisionV1 {
    pub(crate) schema_version: u32,
    pub(crate) generation_id: u64,
    pub(crate) generation_digest: String,
    pub(crate) decision_id: String,
    pub(crate) router_run_id: String,
    pub(crate) decided_at: String,
    pub(crate) source: RouterShadowSource,
    pub(crate) client_class: RouterShadowClientClass,
    pub(crate) request_class: RouterShadowRequestClass,
    pub(crate) policy_digest: String,
    pub(crate) route_plan_digest: String,
    pub(crate) decision_stage: RouterShadowDecisionStage,
    pub(crate) routing_mode: RouterShadowMode,
    pub(crate) task_class: RouterShadowTaskClass,
    pub(crate) task_classification_source: RouterShadowTaskClassificationSource,
    pub(crate) requested_model: RouterShadowModelIdentity,
    pub(crate) proposed_model: Option<RouterShadowModelIdentity>,
    pub(crate) proposed_endpoint_identity_digest: Option<String>,
    pub(crate) required_features: Vec<RouterShadowFeature>,
    pub(crate) streaming_intent: RouterShadowStreamingIntent,
    pub(crate) execution_model_invariant: RouterShadowExecutionModelInvariant,
    pub(crate) route_mutation_applied: bool,
    pub(crate) promotion_eligible: bool,
    pub(crate) privacy: RouterShadowPrivacyV1,
    pub(crate) canonical_digest: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CanonicalRouterShadowDecision<'a> {
    schema_version: u32,
    generation_id: u64,
    generation_digest: &'a str,
    decision_id: &'a str,
    router_run_id: &'a str,
    decided_at: &'a str,
    source: RouterShadowSource,
    client_class: RouterShadowClientClass,
    request_class: RouterShadowRequestClass,
    policy_digest: &'a str,
    route_plan_digest: &'a str,
    decision_stage: RouterShadowDecisionStage,
    routing_mode: RouterShadowMode,
    task_class: RouterShadowTaskClass,
    task_classification_source: RouterShadowTaskClassificationSource,
    requested_model: &'a RouterShadowModelIdentity,
    proposed_model: Option<&'a RouterShadowModelIdentity>,
    proposed_endpoint_identity_digest: Option<&'a str>,
    required_features: &'a [RouterShadowFeature],
    streaming_intent: RouterShadowStreamingIntent,
    execution_model_invariant: RouterShadowExecutionModelInvariant,
    route_mutation_applied: bool,
    promotion_eligible: bool,
    privacy: &'a RouterShadowPrivacyV1,
}

impl RouterShadowDecisionV1 {
    pub(super) fn from_draft(
        mut draft: RouterShadowDecisionDraft,
        generation_id: u64,
        generation_digest: String,
        decision_id: String,
        router_run_id: String,
        decided_at: DateTime<Utc>,
    ) -> Result<Self, RouterShadowStoreError> {
        draft
            .required_features
            .sort_by_key(|feature| feature.canonical_rank());
        let mut decision = Self {
            schema_version: ROUTER_SHADOW_SCHEMA_VERSION,
            generation_id,
            generation_digest,
            decision_id,
            router_run_id,
            decided_at: canonical_timestamp(decided_at),
            source: draft.source,
            client_class: draft.client_class,
            request_class: draft.request_class,
            policy_digest: draft.policy_digest,
            route_plan_digest: draft.route_plan_digest,
            decision_stage: draft.decision_stage,
            routing_mode: draft.routing_mode,
            task_class: draft.task_class,
            task_classification_source: draft.task_classification_source,
            requested_model: draft.requested_model,
            proposed_model: draft.proposed_model,
            proposed_endpoint_identity_digest: draft.proposed_endpoint_identity_digest,
            required_features: draft.required_features,
            streaming_intent: draft.streaming_intent,
            execution_model_invariant: RouterShadowExecutionModelInvariant::PreserveRequested,
            route_mutation_applied: false,
            promotion_eligible: false,
            privacy: RouterShadowPrivacyV1::default(),
            canonical_digest: String::new(),
        };
        decision.validate_content()?;
        decision.canonical_digest = decision.expected_digest()?;
        Ok(decision)
    }

    pub(crate) fn validate(&self) -> Result<(), RouterShadowStoreError> {
        self.validate_content()?;
        validate_digest(&self.canonical_digest, "decision digest")?;
        if self.canonical_digest != self.expected_digest()? {
            return Err(RouterShadowStoreError::Corrupt(
                "decision canonical digest mismatch".into(),
            ));
        }
        Ok(())
    }

    pub(super) fn validate_content(&self) -> Result<(), RouterShadowStoreError> {
        if self.schema_version != ROUTER_SHADOW_SCHEMA_VERSION || self.generation_id == 0 {
            return Err(RouterShadowStoreError::Validation(
                "unsupported decision schema or generation".into(),
            ));
        }
        validate_prefixed_uuid(&self.decision_id, DECISION_ID_PREFIX, "decision ID")?;
        validate_prefixed_uuid(&self.router_run_id, RUN_ID_PREFIX, "router run ID")?;
        require_canonical_timestamp(&self.decided_at, "decision timestamp")?;
        validate_digest(&self.generation_digest, "generation digest")?;
        validate_digest(&self.policy_digest, "policy digest")?;
        validate_digest(&self.route_plan_digest, "route-plan digest")?;
        self.requested_model.validate()?;
        if self.requested_model.provenance != RouterShadowModelProvenance::VerifiedEndpointCatalog {
            return Err(RouterShadowStoreError::Validation(
                "requested model identity requires the verified endpoint catalog".into(),
            ));
        }
        if let Some(model) = &self.proposed_model {
            model.validate()?;
            if model.provenance != RouterShadowModelProvenance::VerifiedEndpointCatalog {
                return Err(RouterShadowStoreError::Validation(
                    "proposed model identity requires the verified endpoint catalog".into(),
                ));
            }
        }
        if let Some(digest) = &self.proposed_endpoint_identity_digest {
            validate_digest(digest, "endpoint identity digest")?;
        }
        if self.proposed_model.is_some() != self.proposed_endpoint_identity_digest.is_some() {
            return Err(RouterShadowStoreError::Validation(
                "proposed model and endpoint identity must be present together".into(),
            ));
        }
        if (self.task_class == RouterShadowTaskClass::Unclassified)
            != (self.task_classification_source
                == RouterShadowTaskClassificationSource::Unclassified)
        {
            return Err(RouterShadowStoreError::Validation(
                "unclassified task and classification source must agree".into(),
            ));
        }
        if self.required_features.len() > 5
            || !self
                .required_features
                .windows(2)
                .all(|values| values[0].canonical_rank() < values[1].canonical_rank())
        {
            return Err(RouterShadowStoreError::Validation(
                "required features must be canonical, unique, and bounded".into(),
            ));
        }
        if self.route_mutation_applied || self.promotion_eligible {
            return Err(RouterShadowStoreError::Validation(
                "shadow decisions cannot mutate routes or become promotion evidence".into(),
            ));
        }
        self.privacy.validate()
    }

    pub(super) fn expected_digest(&self) -> Result<String, RouterShadowStoreError> {
        canonical_sha256(&CanonicalRouterShadowDecision {
            schema_version: self.schema_version,
            generation_id: self.generation_id,
            generation_digest: &self.generation_digest,
            decision_id: &self.decision_id,
            router_run_id: &self.router_run_id,
            decided_at: &self.decided_at,
            source: self.source,
            client_class: self.client_class,
            request_class: self.request_class,
            policy_digest: &self.policy_digest,
            route_plan_digest: &self.route_plan_digest,
            decision_stage: self.decision_stage,
            routing_mode: self.routing_mode,
            task_class: self.task_class,
            task_classification_source: self.task_classification_source,
            requested_model: &self.requested_model,
            proposed_model: self.proposed_model.as_ref(),
            proposed_endpoint_identity_digest: self.proposed_endpoint_identity_digest.as_deref(),
            required_features: &self.required_features,
            streaming_intent: self.streaming_intent,
            execution_model_invariant: self.execution_model_invariant,
            route_mutation_applied: self.route_mutation_applied,
            promotion_eligible: self.promotion_eligible,
            privacy: &self.privacy,
        })
    }

    #[cfg(test)]
    pub(crate) fn canonical_json_for_tests(&self) -> String {
        serde_json::to_string(&CanonicalRouterShadowDecision {
            schema_version: self.schema_version,
            generation_id: self.generation_id,
            generation_digest: &self.generation_digest,
            decision_id: &self.decision_id,
            router_run_id: &self.router_run_id,
            decided_at: &self.decided_at,
            source: self.source,
            client_class: self.client_class,
            request_class: self.request_class,
            policy_digest: &self.policy_digest,
            route_plan_digest: &self.route_plan_digest,
            decision_stage: self.decision_stage,
            routing_mode: self.routing_mode,
            task_class: self.task_class,
            task_classification_source: self.task_classification_source,
            requested_model: &self.requested_model,
            proposed_model: self.proposed_model.as_ref(),
            proposed_endpoint_identity_digest: self.proposed_endpoint_identity_digest.as_deref(),
            required_features: &self.required_features,
            streaming_intent: self.streaming_intent,
            execution_model_invariant: self.execution_model_invariant,
            route_mutation_applied: self.route_mutation_applied,
            promotion_eligible: self.promotion_eligible,
            privacy: &self.privacy,
        })
        .expect("canonical Router shadow decision JSON")
    }
}
