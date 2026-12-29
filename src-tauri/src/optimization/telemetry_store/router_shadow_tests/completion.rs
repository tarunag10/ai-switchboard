use super::*;

#[test]
fn every_router_shadow_table_is_append_only() {
    let mut connection = Connection::open_in_memory().expect("open database");
    let decision = insert_at(&mut connection, 1, timestamp(DECIDED_AT));
    complete_at(
        &mut connection,
        &decision,
        timestamp("2026-08-24T00:00:01.000Z"),
    )
    .expect("complete decision");

    for statement in [
        "UPDATE router_shadow_generations SET created_at = created_at WHERE generation_id = 1",
        "DELETE FROM router_shadow_generations WHERE generation_id = 1",
        "UPDATE router_shadow_decisions SET decided_at = decided_at",
        "DELETE FROM router_shadow_decisions",
        "UPDATE router_shadow_completions SET completed_at = completed_at",
        "DELETE FROM router_shadow_completions",
    ] {
        assert!(connection.execute(statement, []).is_err(), "{statement}");
    }
}

#[test]
fn incomplete_decision_survives_database_reopen() {
    let directory = tempdir().expect("temporary directory");
    let database = directory.path().join("router-shadow.sqlite");
    let decision = {
        let mut connection = Connection::open(&database).expect("open database");
        insert_at(&mut connection, 1, timestamp(DECIDED_AT))
    };
    let connection = Connection::open(&database).expect("reopen database");
    assert_eq!(
        load_router_shadow_decision(&connection, &decision.router_run_id).expect("load decision"),
        decision
    );
    assert_eq!(
        load_router_shadow_completion(&connection, &decision.router_run_id)
            .expect("load completion"),
        None
    );
    assert!(fs::metadata(database).expect("database metadata").len() > 0);
}

#[test]
fn invalid_completion_invariants_are_rejected_without_a_partial_row() {
    let cases = [
        (false, true, Some(200), RouterShadowOutcome::Completed, None),
        (true, false, Some(200), RouterShadowOutcome::Completed, None),
        (
            false,
            false,
            None,
            RouterShadowOutcome::HttpError,
            Some(RouterShadowFailureClass::HttpStatus),
        ),
    ];
    for (headers, delivery, status, outcome, failure) in cases {
        let mut connection = Connection::open_in_memory().expect("open database");
        let decision = insert_at(&mut connection, 1, timestamp(DECIDED_AT));
        let mut draft = completion_draft(&decision.router_run_id);
        draft.response_headers_received = headers;
        draft.delivery_completed = delivery;
        draft.status_code = status;
        draft.transport_outcome = outcome;
        draft.failure_class = failure;
        assert!(complete_router_shadow_run_at_for_tests(
            &mut connection,
            draft,
            timestamp("2026-08-24T00:00:01.000Z"),
            uuid(3),
        )
        .is_err());
        assert_eq!(
            load_router_shadow_completion(&connection, &decision.router_run_id)
                .expect("load absent completion"),
            None
        );
    }
}

#[test]
fn decision_semantics_require_verified_models_and_complete_proposals() {
    let now = timestamp(DECIDED_AT);

    let mut unverified_connection = Connection::open_in_memory().expect("open database");
    let mut unverified = decision_draft();
    unverified.requested_model.provenance =
        RouterShadowModelProvenance::ProviderResponseCatalogMatch;
    assert!(insert_router_shadow_decision_at_for_tests(
        &mut unverified_connection,
        unverified,
        now,
        uuid(1),
        uuid(2),
    )
    .is_err());

    let mut incomplete_connection = Connection::open_in_memory().expect("open database");
    let mut incomplete = decision_draft();
    incomplete.proposed_endpoint_identity_digest = None;
    assert!(insert_router_shadow_decision_at_for_tests(
        &mut incomplete_connection,
        incomplete,
        now,
        uuid(3),
        uuid(4),
    )
    .is_err());

    let mut classification_connection = Connection::open_in_memory().expect("open database");
    let mut classification = decision_draft();
    classification.task_class = RouterShadowTaskClass::Unclassified;
    assert!(insert_router_shadow_decision_at_for_tests(
        &mut classification_connection,
        classification,
        now,
        uuid(5),
        uuid(6),
    )
    .is_err());
}

#[test]
fn completion_rejects_transport_provenance_and_latency_drift() {
    let now = timestamp(DECIDED_AT);

    let mut transport_connection = Connection::open_in_memory().expect("open database");
    let transport_decision = insert_at(&mut transport_connection, 1, now);
    let mut wrong_transport = completion_draft(&transport_decision.router_run_id);
    wrong_transport.actual_transport = RouterShadowTransport::DirectAnthropic;
    assert!(complete_router_shadow_run_at_for_tests(
        &mut transport_connection,
        wrong_transport,
        now + Duration::seconds(1),
        uuid(3),
    )
    .is_err());

    let mut provenance_connection = Connection::open_in_memory().expect("open database");
    let provenance_decision = insert_at(&mut provenance_connection, 2, now);
    let mut wrong_provenance = completion_draft(&provenance_decision.router_run_id);
    wrong_provenance
        .provider_reported_model
        .as_mut()
        .expect("provider model")
        .provenance = RouterShadowModelProvenance::VerifiedEndpointCatalog;
    assert!(complete_router_shadow_run_at_for_tests(
        &mut provenance_connection,
        wrong_provenance,
        now + Duration::seconds(1),
        uuid(4),
    )
    .is_err());

    let mut latency_connection = Connection::open_in_memory().expect("open database");
    let latency_decision = insert_at(&mut latency_connection, 3, now);
    let mut excessive_latency = completion_draft(&latency_decision.router_run_id);
    excessive_latency.observed_monotonic_latency_ms = Some(24 * 60 * 60 * 1_000);
    assert!(complete_router_shadow_run_at_for_tests(
        &mut latency_connection,
        excessive_latency,
        now + Duration::seconds(1),
        uuid(5),
    )
    .is_err());
}

#[test]
fn monotonic_latency_survives_backward_and_forward_wall_clock_jumps() {
    let now = timestamp(DECIDED_AT);

    let mut backward_connection = Connection::open_in_memory().expect("open database");
    let backward_decision = insert_at(&mut backward_connection, 1, now);
    let backward = complete_router_shadow_run_at_for_tests(
        &mut backward_connection,
        completion_draft(&backward_decision.router_run_id),
        now - Duration::hours(2),
        uuid(3),
    )
    .expect("complete across backward wall jump");
    assert_eq!(backward.transport_outcome, RouterShadowOutcome::Completed);
    assert_eq!(backward.latency_ms, 1_250);
    assert_eq!(
        backward.clock_evidence,
        RouterShadowClockEvidence::MonotonicObserved
    );

    let mut forward_connection = Connection::open_in_memory().expect("open database");
    let forward_decision = insert_at(&mut forward_connection, 2, now);
    let forward = complete_router_shadow_run_at_for_tests(
        &mut forward_connection,
        completion_draft(&forward_decision.router_run_id),
        now + Duration::hours(48),
        uuid(4),
    )
    .expect("complete across forward wall jump");
    assert_eq!(forward.transport_outcome, RouterShadowOutcome::Completed);
    assert_eq!(forward.latency_ms, 1_250);
    assert_eq!(
        forward.clock_evidence,
        RouterShadowClockEvidence::MonotonicObserved
    );
}

#[test]
fn delivered_redirect_statuses_are_non_success_http_terminals() {
    for (index, status) in [301, 307, 308].into_iter().enumerate() {
        let mut connection = Connection::open_in_memory().expect("open database");
        let now = timestamp(DECIDED_AT);
        let decision = insert_at(&mut connection, index as u128 + 1, now);
        let mut redirect = completion_draft(&decision.router_run_id);
        redirect.status_code = Some(status);
        redirect.delivery_completed = true;
        redirect.transport_outcome = RouterShadowOutcome::HttpError;
        redirect.failure_class = Some(RouterShadowFailureClass::HttpStatus);
        let completion = complete_router_shadow_run_at_for_tests(
            &mut connection,
            redirect,
            now + Duration::seconds(1),
            uuid(index as u128 + 100),
        )
        .expect("persist redirect terminal");
        assert_eq!(completion.status_code, Some(status));
        assert_eq!(completion.transport_outcome, RouterShadowOutcome::HttpError);
        assert!(completion.integrity_verified());
    }
}

#[test]
fn generation_corruption_or_orphaning_fails_closed() {
    let now = timestamp(DECIDED_AT);

    let mut corrupt_connection = Connection::open_in_memory().expect("open database");
    let corrupt_decision = insert_at(&mut corrupt_connection, 1, now);
    corrupt_connection
        .execute_batch("DROP TRIGGER router_shadow_generations_no_update")
        .expect("drop generation update trigger");
    corrupt_connection
        .execute(
            "UPDATE router_shadow_generations SET created_at = ?1 WHERE generation_id = 1",
            params!["2026-08-24T00:00:01.000Z"],
        )
        .expect("corrupt generation timestamp");
    assert!(
        load_router_shadow_decision(&corrupt_connection, &corrupt_decision.router_run_id).is_err()
    );
    assert!(insert_router_shadow_decision_at_for_tests(
        &mut corrupt_connection,
        decision_draft(),
        now + Duration::seconds(2),
        uuid(20),
        uuid(21),
    )
    .is_err());
    assert!(
        load_router_shadow_decision(&corrupt_connection, &corrupt_decision.router_run_id).is_err()
    );

    let mut orphan_connection = Connection::open_in_memory().expect("open database");
    let orphan_decision = insert_at(&mut orphan_connection, 2, now);
    orphan_connection
        .execute_batch(
            "DROP TRIGGER router_shadow_generations_no_delete; PRAGMA foreign_keys = OFF;",
        )
        .expect("disable test-only generation protections");
    orphan_connection
        .execute(
            "DELETE FROM router_shadow_generations WHERE generation_id = 1",
            [],
        )
        .expect("orphan decision");
    assert!(
        load_router_shadow_decision(&orphan_connection, &orphan_decision.router_run_id).is_err()
    );
    assert!(insert_router_shadow_decision_at_for_tests(
        &mut orphan_connection,
        decision_draft(),
        now + Duration::seconds(2),
        uuid(22),
        uuid(23),
    )
    .is_err());
    assert!(
        load_router_shadow_decision(&orphan_connection, &orphan_decision.router_run_id).is_err()
    );
}
