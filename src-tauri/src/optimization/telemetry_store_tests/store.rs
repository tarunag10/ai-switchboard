use super::*;

#[test]
fn prompt_cache_metrics_round_trip_through_sqlite() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());

    let first = CacheTokenMetrics {
        prompt_tokens: 100,
        completion_tokens: 20,
        cache_read_tokens: 40,
        cache_creation_tokens: 10,
    };
    let second = CacheTokenMetrics {
        prompt_tokens: 50,
        completion_tokens: 10,
        cache_read_tokens: 25,
        cache_creation_tokens: 5,
    };

    record_prompt_cache_metrics(&first);
    record_prompt_cache_metrics(&second);

    assert_eq!(
        prompt_cache_totals(),
        CacheTokenMetrics {
            prompt_tokens: 150,
            completion_tokens: 30,
            cache_read_tokens: 65,
            cache_creation_tokens: 15,
        }
    );
    let evidence = prompt_cache_totals_evidence_result()
        .expect("cache evidence query")
        .expect("recorded rows have evidence");
    assert_eq!(evidence.metrics.cache_read_tokens, 65);

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}

#[test]
fn absent_cache_rows_are_unavailable_evidence_not_measured_zero() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());

    assert!(prompt_cache_totals_evidence_result()
        .expect("empty cache evidence query")
        .is_none());

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}
#[test]
fn routing_decisions_round_trip_through_sqlite() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());

    reset_for_tests();
    record_routing_decision(&RoutingDecisionRecord {
        task_class: "commit message".to_string(),
        current_model: "gpt-5".to_string(),
        selected_model: "gpt-5-mini".to_string(),
        fallback_model: "gpt-5".to_string(),
        reason: "trivial task".to_string(),
        estimated_savings_percent: 42,
    });

    let decisions = recent_routing_decisions(8);
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].task_class, "commit_message");
    assert_eq!(decisions[0].selected_model, "gpt-5-mini");
    assert_eq!(decisions[0].estimated_savings_percent, 42);

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}

#[test]
fn legacy_free_form_routing_tasks_are_scrubbed_on_open() {
    let _guard = crate::optimization::telemetry::test_guard();
    let home = tempdir().expect("temp home");
    let previous_home = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());

    reset_for_tests();
    let conn = open_connection_for_tests().expect("open telemetry database");
    conn.execute(
        "INSERT INTO routing_decisions (task, current_model, selected_model, fallback_model, reason, estimated_savings_percent)
         VALUES (?1, 'gpt-5', 'gpt-5-mini', 'gpt-5', 'legacy', 0)",
        rusqlite::params!["secret prompt text"],
    )
    .expect("insert legacy row");
    drop(conn);

    let decisions = recent_routing_decisions(8);
    assert_eq!(decisions[0].task_class, "general");
    let conn = open_connection_for_tests().expect("reopen telemetry database");
    let stored: String = conn
        .query_row("SELECT task FROM routing_decisions LIMIT 1", [], |row| {
            row.get(0)
        })
        .expect("read scrubbed row");
    assert_eq!(stored, "general");

    match previous_home {
        Some(value) => std::env::set_var("HOME", value),
        None => std::env::remove_var("HOME"),
    }
}
