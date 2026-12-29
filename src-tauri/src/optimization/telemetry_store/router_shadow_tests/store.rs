use super::*;

#[test]
fn generations_rotate_without_evicting_old_receipts() {
    let mut connection = Connection::open_in_memory().expect("open database");
    let now = timestamp(DECIDED_AT);
    let mut first = None;
    let mut last = None;
    for index in 0..257 {
        let decision = insert_at(&mut connection, index + 10, now);
        first.get_or_insert_with(|| decision.clone());
        last = Some(decision);
    }

    assert_eq!(first.expect("first decision").generation_id, 1);
    assert_eq!(last.expect("last decision").generation_id, 2);
    let counts: Vec<(i64, i64)> = {
        let mut statement = connection
            .prepare(
                "SELECT generation_id, COUNT(*) FROM router_shadow_decisions \
                 GROUP BY generation_id ORDER BY generation_id",
            )
            .expect("prepare counts");
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query counts")
            .collect::<Result<_, _>>()
            .expect("collect counts")
    };
    assert_eq!(counts, vec![(1, 256), (2, 1)]);
}

#[test]
fn concurrent_generation_boundary_is_atomic_and_survives_reopen() {
    let directory = tempdir().expect("temporary directory");
    let database = directory.path().join("router-shadow.sqlite");
    {
        let mut connection = Connection::open(&database).expect("open database");
        let now = timestamp(DECIDED_AT);
        for index in 0..255 {
            insert_at(&mut connection, index + 1_000, now);
        }
    }
    let barrier = Arc::new(Barrier::new(3));
    let handles: Vec<_> = (0..2)
        .map(|worker| {
            let database = database.clone();
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                let mut connection = Connection::open(database).expect("open worker database");
                barrier.wait();
                insert_router_shadow_decision_at_for_tests(
                    &mut connection,
                    decision_draft(),
                    timestamp(DECIDED_AT),
                    uuid(10_000 + worker * 2),
                    uuid(10_001 + worker * 2),
                )
            })
        })
        .collect();
    barrier.wait();
    for handle in handles {
        handle
            .join()
            .expect("join worker")
            .expect("insert worker decision");
    }

    let connection = Connection::open(&database).expect("reopen database");
    let generations: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM router_shadow_generations",
            [],
            |row| row.get(0),
        )
        .expect("count generations");
    let first: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM router_shadow_decisions WHERE generation_id = 1",
            [],
            |row| row.get(0),
        )
        .expect("count first generation");
    let second: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM router_shadow_decisions WHERE generation_id = 2",
            [],
            |row| row.get(0),
        )
        .expect("count second generation");
    assert_eq!((generations, first, second), (2, 256, 1));
}

#[test]
fn completion_can_target_an_older_generation() {
    let mut connection = Connection::open_in_memory().expect("open database");
    let now = timestamp(DECIDED_AT);
    let first = insert_at(&mut connection, 1, now);
    for index in 1..257 {
        insert_at(&mut connection, index + 1, now);
    }
    assert_eq!(first.generation_id, 1);
    let completion = complete_at(&mut connection, &first, now + Duration::milliseconds(1))
        .expect("complete old generation");
    assert_eq!(completion.router_run_id, first.router_run_id);
}

#[test]
fn exactly_one_concurrent_completion_wins() {
    let directory = tempdir().expect("temporary directory");
    let database = directory.path().join("router-shadow.sqlite");
    let decision = {
        let mut connection = Connection::open(&database).expect("open database");
        insert_at(&mut connection, 1, timestamp(DECIDED_AT))
    };
    let barrier = Arc::new(Barrier::new(3));
    let handles: Vec<_> = (0..2)
        .map(|worker| {
            let database = database.clone();
            let barrier = Arc::clone(&barrier);
            let run_id = decision.router_run_id.clone();
            thread::spawn(move || {
                let mut connection = Connection::open(database).expect("open worker database");
                barrier.wait();
                complete_router_shadow_run_at_for_tests(
                    &mut connection,
                    completion_draft(&run_id),
                    timestamp("2026-08-24T00:00:01.000Z"),
                    uuid(20_000 + worker),
                )
            })
        })
        .collect();
    barrier.wait();
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().expect("join worker"))
        .collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|result| matches!(result, Err(RouterShadowStoreError::DuplicateCompletion)))
            .count(),
        1
    );
}

#[test]
fn model_mismatch_persists_an_unverified_integrity_terminal() {
    let mut connection = Connection::open_in_memory().expect("open database");
    let decision = insert_at(&mut connection, 1, timestamp(DECIDED_AT));
    let mut draft = completion_draft(&decision.router_run_id);
    draft.forwarded_model = model(CANDIDATE_MODEL_DIGEST);
    let completion = complete_router_shadow_run_at_for_tests(
        &mut connection,
        draft,
        timestamp("2026-08-24T00:00:01.000Z"),
        uuid(3),
    )
    .expect("persist integrity terminal");

    assert_eq!(completion.model_preserved, false);
    assert_eq!(
        completion.transport_outcome,
        RouterShadowOutcome::IntegrityFailure
    );
    assert_eq!(
        completion.failure_class,
        Some(RouterShadowFailureClass::Integrity)
    );
    assert!(!completion.integrity_verified());
    assert_eq!(
        load_router_shadow_completion(&connection, &decision.router_run_id)
            .expect("load completion"),
        Some(completion)
    );
}

#[test]
fn clock_rollback_is_an_explicit_unverified_terminal() {
    let mut connection = Connection::open_in_memory().expect("open database");
    let decided_at = timestamp(DECIDED_AT);
    let decision = insert_at(&mut connection, 1, decided_at);
    let mut draft = completion_draft(&decision.router_run_id);
    draft.observed_monotonic_latency_ms = None;
    let completion = complete_router_shadow_run_at_for_tests(
        &mut connection,
        draft,
        decided_at - Duration::milliseconds(1),
        uuid(3),
    )
    .expect("persist clock anomaly");

    assert_eq!(
        completion.transport_outcome,
        RouterShadowOutcome::ClockAnomaly
    );
    assert_eq!(
        completion.clock_evidence,
        RouterShadowClockEvidence::ClockRollbackDetected
    );
    assert_eq!(completion.latency_ms, 0);
    assert_eq!(completion.upstream_started, false);
    assert!(!completion.integrity_verified());
}

#[test]
fn clock_rollback_and_model_mismatch_remain_explicit() {
    let mut connection = Connection::open_in_memory().expect("open database");
    let decided_at = timestamp(DECIDED_AT);
    let decision = insert_at(&mut connection, 1, decided_at);
    let mut draft = completion_draft(&decision.router_run_id);
    draft.forwarded_model = model(CANDIDATE_MODEL_DIGEST);
    draft.observed_monotonic_latency_ms = None;
    let completion = complete_router_shadow_run_at_for_tests(
        &mut connection,
        draft,
        decided_at - Duration::milliseconds(1),
        uuid(3),
    )
    .expect("persist combined anomaly");
    assert_eq!(completion.model_preserved, false);
    assert_eq!(
        completion.transport_outcome,
        RouterShadowOutcome::ClockAnomaly
    );
    assert!(!completion.integrity_verified());
}

#[test]
fn completion_window_is_exclusive_at_twenty_four_hours() {
    let now = timestamp(DECIDED_AT);
    let mut accepted_connection = Connection::open_in_memory().expect("open database");
    let accepted = insert_at(&mut accepted_connection, 1, now);
    let mut accepted_draft = completion_draft(&accepted.router_run_id);
    accepted_draft.observed_monotonic_latency_ms = None;
    assert!(complete_router_shadow_run_at_for_tests(
        &mut accepted_connection,
        accepted_draft,
        now + Duration::hours(24) - Duration::milliseconds(1),
        uuid(3),
    )
    .is_ok());

    let mut expired_connection = Connection::open_in_memory().expect("open database");
    let expired = insert_at(&mut expired_connection, 2, now);
    let mut expired_draft = completion_draft(&expired.router_run_id);
    expired_draft.observed_monotonic_latency_ms = None;
    assert!(matches!(
        complete_router_shadow_run_at_for_tests(
            &mut expired_connection,
            expired_draft,
            now + Duration::hours(24),
            uuid(4),
        ),
        Err(RouterShadowStoreError::Expired)
    ));
    assert_eq!(
        load_router_shadow_completion(&expired_connection, &expired.router_run_id)
            .expect("load absent completion"),
        None
    );
}

#[test]
fn latency_uses_monotonic_evidence_or_bounded_wall_fallback() {
    let now = timestamp(DECIDED_AT);
    let mut monotonic_connection = Connection::open_in_memory().expect("open database");
    let monotonic = insert_at(&mut monotonic_connection, 1, now);
    let completion = complete_at(
        &mut monotonic_connection,
        &monotonic,
        now + Duration::seconds(10),
    )
    .expect("complete monotonic run");
    assert_eq!(completion.latency_ms, 1_250);
    assert_eq!(
        completion.clock_evidence,
        RouterShadowClockEvidence::MonotonicObserved
    );

    let mut wall_connection = Connection::open_in_memory().expect("open database");
    let wall = insert_at(&mut wall_connection, 2, now);
    let mut draft = completion_draft(&wall.router_run_id);
    draft.observed_monotonic_latency_ms = None;
    let completion = complete_router_shadow_run_at_for_tests(
        &mut wall_connection,
        draft,
        now + Duration::milliseconds(1_234),
        uuid(4),
    )
    .expect("complete wall-clock run");
    assert_eq!(completion.latency_ms, 1_234);
    assert_eq!(
        completion.clock_evidence,
        RouterShadowClockEvidence::WallClockObserved
    );
}

#[test]
fn corrupt_or_unknown_decision_fields_fail_closed() {
    for (column, replacement) in [
        ("source", "unknown_source"),
        ("canonical_digest", POLICY_DIGEST),
        (
            "requested_model_json",
            r#"{"provenance":"verified_endpoint_catalog","identityDigest":"sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc","raw":"secret"}"#,
        ),
    ] {
        let mut connection = Connection::open_in_memory().expect("open database");
        let decision = insert_at(&mut connection, 1, timestamp(DECIDED_AT));
        connection
            .execute_batch("DROP TRIGGER router_shadow_decisions_no_update")
            .expect("drop test trigger");
        let statement =
            format!("UPDATE router_shadow_decisions SET {column} = ?1 WHERE router_run_id = ?2");
        connection
            .execute(&statement, params![replacement, decision.router_run_id])
            .expect("corrupt decision");
        assert!(load_router_shadow_decision(&connection, &decision.router_run_id).is_err());
    }
}

#[test]
fn corrupt_completion_binding_fails_closed() {
    let mut connection = Connection::open_in_memory().expect("open database");
    let decision = insert_at(&mut connection, 1, timestamp(DECIDED_AT));
    complete_at(
        &mut connection,
        &decision,
        timestamp("2026-08-24T00:00:01.000Z"),
    )
    .expect("complete decision");
    connection
        .execute_batch("DROP TRIGGER router_shadow_completions_no_update")
        .expect("drop test trigger");
    connection
        .execute(
            "UPDATE router_shadow_completions SET decision_digest = ?1 WHERE router_run_id = ?2",
            params![POLICY_DIGEST, decision.router_run_id],
        )
        .expect("corrupt completion");
    assert!(load_router_shadow_completion(&connection, &decision.router_run_id).is_err());
}
