use super::*;

#[test]
fn canonical_json_and_sha256_vectors_are_fixed() {
    let mut connection = Connection::open_in_memory().expect("open database");
    let decision = insert_router_shadow_decision_at_for_tests(
        &mut connection,
        decision_draft(),
        timestamp(DECIDED_AT),
        uuid(1),
        uuid(2),
    )
    .expect("insert fixed decision");
    let expected_decision_json = concat!(
        r#"{"schemaVersion":1,"generationId":1,"decisionId":"router-shadow-decision-00000000-0000-0000-0000-000000000001","routerRunId":"router-run-00000000-0000-0000-0000-000000000002","decidedAt":"2026-08-24T00:00:00.000Z","source":"native_proxy_direct","clientClass":"codex","requestClass":"openai_responses","policyDigest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","routePlanDigest":"sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","decisionStage":"observe","routingMode":"observe_only","taskClass":"code_generation","taskClassificationSource":"fixed_rules","requestedModel":{"provenance":"verified_endpoint_catalog","identityDigest":"sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"},"proposedModel":{"provenance":"verified_endpoint_catalog","identityDigest":"sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd"},"proposedEndpointIdentityDigest":"sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee","requiredFeatures":["streaming","tools","vision"],"streamingIntent":"streaming","executionModelInvariant":"preserve_requested","routeMutationApplied":false,"promotionEligible":false,"privacy":{"requestBodyRetained":false,"responseBodyRetained":false,"promptRetained":false,"headersRetained":false,"credentialsRetained":false,"toolPayloadsRetained":false,"filesystemPathsRetained":false,"endpointUrlsRetained":false,"providerRequestIdsRetained":false,"requestBodyHashRetained":false}}"#,
    )
    .replace(
        "\"generationId\":1,",
        "\"generationId\":1,\"generationDigest\":\"sha256:4ca57ebabbd2d8a378a9992faccbf2a439897c45fca72af2b26021496fc10e37\",",
    );
    assert_eq!(decision.canonical_json_for_tests(), expected_decision_json);
    assert_eq!(
        decision.canonical_digest,
        "sha256:6de77d89089d90749196acea51c0edeae02db9080dee15b5101b353e00bcf51d"
    );
    assert_eq!(decision.canonical_digest, sha256(&expected_decision_json));
    let (generation_schema, generation_created_at, generation_digest): (i64, String, String) =
        connection
            .query_row(
                "SELECT schema_version, created_at, canonical_digest \
                 FROM router_shadow_generations WHERE generation_id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("load fixed generation");
    let expected_generation_json =
        r#"{"schemaVersion":1,"generationId":1,"createdAt":"2026-08-24T00:00:00.000Z"}"#;
    assert_eq!(generation_schema, 1);
    assert_eq!(generation_created_at, DECIDED_AT);
    assert_eq!(
        generation_digest,
        "sha256:4ca57ebabbd2d8a378a9992faccbf2a439897c45fca72af2b26021496fc10e37"
    );
    assert_eq!(generation_digest, sha256(expected_generation_json));

    let completion = complete_at(
        &mut connection,
        &decision,
        timestamp("2026-08-24T00:00:01.000Z"),
    )
    .expect("complete fixed decision");
    let expected_completion_json = concat!(
        r#"{"schemaVersion":1,"completionId":"router-shadow-completion-00000000-0000-0000-0000-000000000003","routerRunId":"router-run-00000000-0000-0000-0000-000000000002","completedAt":"2026-08-24T00:00:01.000Z","actualTransport":"direct_open_ai","forwardedModel":{"provenance":"verified_endpoint_catalog","identityDigest":"sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"},"providerReportedModel":{"provenance":"provider_response_catalog_match","identityDigest":"sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"},"modelPreserved":true,"upstreamStarted":true,"responseHeadersReceived":true,"deliveryCompleted":true,"statusCode":200,"transportOutcome":"completed","latencyMs":1250,"clockEvidence":"monotonic_observed","costEvidenceState":"provider_reported","providerBilledCostMicrounits":42,"qualityEvidenceState":"not_collected","reworkEvidenceState":"not_collected","failureClass":null,"decisionDigest":"DECISION_DIGEST_VECTOR","policyDigest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","routePlanDigest":"sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}"#,
    )
    .replace(
        "DECISION_DIGEST_VECTOR",
        "sha256:6de77d89089d90749196acea51c0edeae02db9080dee15b5101b353e00bcf51d",
    );
    assert_eq!(
        completion.canonical_json_for_tests(),
        expected_completion_json
    );
    assert_eq!(
        completion.canonical_digest,
        "sha256:c24c27c9f5b225df6e8417330eb16e5a68ca31d88a3bcb80547a28129652ba7f"
    );
    assert_eq!(
        completion.canonical_digest,
        sha256(&expected_completion_json)
    );
}

#[test]
fn decision_round_trip_is_content_free_and_store_identified() {
    let sentinel = "sk-live-secret prompt /Users/example/repository Authorization: Bearer";
    let mut connection = Connection::open_in_memory().expect("open database");
    let decision =
        insert_router_shadow_decision(&mut connection, decision_draft()).expect("insert decision");
    let loaded =
        load_router_shadow_decision(&connection, &decision.router_run_id).expect("load decision");

    assert_eq!(loaded, decision);
    assert!(decision.decision_id.starts_with("router-shadow-decision-"));
    assert!(decision.router_run_id.starts_with("router-run-"));
    assert_eq!(decision.route_mutation_applied, false);
    assert_eq!(decision.promotion_eligible, false);
    assert_eq!(
        decision.required_features,
        vec![
            RouterShadowFeature::Streaming,
            RouterShadowFeature::Tools,
            RouterShadowFeature::Vision,
        ]
    );
    let persisted: String = connection
        .query_row(
            "SELECT group_concat(value, '|') FROM (\
             SELECT decision_id AS value FROM router_shadow_decisions UNION ALL \
             SELECT router_run_id FROM router_shadow_decisions UNION ALL \
             SELECT requested_model_json FROM router_shadow_decisions UNION ALL \
             SELECT proposed_model_json FROM router_shadow_decisions UNION ALL \
             SELECT required_features_json FROM router_shadow_decisions UNION ALL \
             SELECT privacy_json FROM router_shadow_decisions)",
            [],
            |row| row.get(0),
        )
        .expect("read persisted text");
    assert!(!persisted.contains(sentinel));
    assert!(!persisted.contains("repository"));
    assert!(!persisted.contains("Authorization"));
    assert!(!persisted.contains("/Users/"));
}

#[test]
fn privacy_attestation_is_closed_and_all_false() {
    let mut connection = Connection::open_in_memory().expect("open database");
    let decision = insert_at(&mut connection, 1, timestamp(DECIDED_AT));
    let privacy = serde_json::to_value(&decision.privacy).expect("privacy JSON");
    let fields = privacy.as_object().expect("privacy object");
    assert_eq!(fields.len(), 10);
    assert!(fields
        .values()
        .all(|value| value == &serde_json::Value::Bool(false)));

    let with_unknown = r#"{"requestBodyRetained":false,"responseBodyRetained":false,"promptRetained":false,"headersRetained":false,"credentialsRetained":false,"toolPayloadsRetained":false,"filesystemPathsRetained":false,"endpointUrlsRetained":false,"providerRequestIdsRetained":false,"requestBodyHashRetained":false,"headroom":false}"#;
    assert!(serde_json::from_str::<RouterShadowPrivacyV1>(with_unknown).is_err());
}

#[test]
fn closed_json_types_reject_unknown_or_raw_routing_fields() {
    let model_with_name = format!(
        r#"{{"provenance":"verified_endpoint_catalog","identityDigest":"{MODEL_DIGEST}","model":"gpt-secret"}}"#
    );
    assert!(serde_json::from_str::<RouterShadowModelIdentity>(&model_with_name).is_err());
    assert!(serde_json::from_str::<RouterShadowModelIdentity>(
        r#"{"provenance":"provider_runtime","identityDigest":"sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"}"#
    )
    .is_err());
    assert!(serde_json::from_str::<RouterShadowPrivacyV1>(r#"{"cache":false}"#).is_err());
}
