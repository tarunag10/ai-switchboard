use super::*;

#[test]
fn visible_hours_only_get_attributable_tokens_sent_and_spend() {
    let mut tracker = make_tracker();

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(5),
            session_estimated_savings_usd: Some(10.0),
            session_estimated_tokens_saved: Some(10_000),
            session_savings_pct: Some(50.0),
            session_actual_cost_usd: Some(4.0),
            session_total_tokens_sent: Some(8_000),
            savings_history: vec![
                history_point_at(2026, 3, 20, 8, 7_000),
                history_point_at(2026, 3, 20, 9, 8_000),
                history_point_at(2026, 3, 20, 10, 10_000),
            ],
            ..Default::default()
        })
        .expect("snapshot");

    let hourly = tracker.hourly_savings();
    assert_eq!(hourly.len(), 2);
    assert_eq!(hourly[0].estimated_tokens_saved, 1_000);
    assert_eq!(hourly[1].estimated_tokens_saved, 2_000);
    assert_eq!(hourly[0].total_tokens_sent, 800);
    assert_eq!(hourly[1].total_tokens_sent, 1_600);
    assert!((hourly[0].actual_cost_usd - 0.4).abs() < 1e-9);
    assert!((hourly[1].actual_cost_usd - 0.8).abs() < 1e-9);
}

#[test]
fn rolling_window_does_not_dump_unattributable_remainder_into_last_hour() {
    let mut tracker = make_tracker();

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(5),
            session_estimated_savings_usd: Some(10.0),
            session_estimated_tokens_saved: Some(10_000),
            session_savings_pct: Some(50.0),
            session_actual_cost_usd: Some(4.0),
            session_total_tokens_sent: Some(8_000),
            savings_history: vec![
                history_point_at(2026, 3, 20, 8, 0),
                history_point_at(2026, 3, 20, 9, 4_000),
                history_point_at(2026, 3, 20, 10, 7_000),
            ],
            ..Default::default()
        })
        .expect("first snapshot");

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(6),
            session_estimated_savings_usd: Some(10.0),
            session_estimated_tokens_saved: Some(10_000),
            session_savings_pct: Some(50.0),
            session_actual_cost_usd: Some(4.0),
            session_total_tokens_sent: Some(8_000),
            savings_history: vec![
                history_point_at(2026, 3, 20, 10, 7_000),
                history_point_at(2026, 3, 20, 11, 10_000),
            ],
            ..Default::default()
        })
        .expect("second snapshot");

    let hourly = tracker.hourly_savings();
    assert_eq!(hourly.len(), 3);
    assert_eq!(hourly[2].estimated_tokens_saved, 3_000);
    assert_eq!(hourly[2].total_tokens_sent, 2_400);
    assert!((hourly[2].actual_cost_usd - 1.2).abs() < 1e-9);
}

#[test]
fn missing_optional_spend_fields_do_not_trigger_session_reset() {
    let mut tracker = make_tracker();

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(10),
            session_estimated_savings_usd: Some(1.0),
            session_estimated_tokens_saved: Some(1_000),
            session_savings_pct: Some(20.0),
            session_actual_cost_usd: Some(4.0),
            session_total_tokens_sent: Some(4_000),
            savings_history: Vec::new(),
            ..Default::default()
        })
        .expect("first snapshot");

    let second = tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(11),
            session_estimated_savings_usd: Some(1.2),
            session_estimated_tokens_saved: Some(1_200),
            session_savings_pct: Some(20.0),
            session_actual_cost_usd: None,
            session_total_tokens_sent: None,
            savings_history: Vec::new(),
            ..Default::default()
        })
        .expect("second snapshot");

    assert!((second.lifetime_estimated_savings_usd - 1.2).abs() < 1e-9);
    assert_eq!(second.lifetime_estimated_tokens_saved, 1_200);
    assert_eq!(second.lifetime_requests, 11);
}

#[test]
fn overnight_inactivity_rolls_only_the_display_session() {
    let mut tracker = make_tracker();
    let now = Utc::now();
    let prior_activity = (now - chrono::Duration::hours(2))
        .with_timezone(&Local)
        .date_naive()
        .pred_opt()
        .expect("prior day")
        .and_hms_opt(23, 0, 0)
        .expect("valid time")
        .and_local_timezone(Local)
        .single()
        .expect("local timestamp")
        .with_timezone(&Utc);

    tracker.last_observation = Some(SavingsObservation {
        observed_at: now - chrono::Duration::minutes(5),
        last_activity_at: Some(prior_activity),
        session_requests: 10,
        session_estimated_savings_usd: 5.0,
        session_estimated_tokens_saved: 1_000,
        session_actual_cost_usd: 2.0,
        session_total_tokens_sent: 4_000,
    });
    tracker.session_requests = 10;
    tracker.session_estimated_savings_usd = 5.0;
    tracker.session_estimated_tokens_saved = 1_000;
    tracker.session_savings_pct = 20.0;
    tracker.lifetime_requests = 10;
    tracker.lifetime_estimated_savings_usd = 5.0;
    tracker.lifetime_estimated_tokens_saved = 1_000;

    let snapshot = tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(11),
            session_estimated_savings_usd: Some(5.5),
            session_estimated_tokens_saved: Some(1_100),
            session_savings_pct: Some(21.57),
            session_actual_cost_usd: Some(2.4),
            session_total_tokens_sent: Some(4_400),
            savings_history: Vec::new(),
            ..Default::default()
        })
        .expect("snapshot");

    assert_eq!(snapshot.session_requests, 1);
    assert_eq!(snapshot.session_estimated_tokens_saved, 100);
    assert!((snapshot.session_estimated_savings_usd - 0.5).abs() < 1e-9);
    assert!((snapshot.session_savings_pct - 20.0).abs() < 1e-9);
    assert_eq!(snapshot.lifetime_requests, 11);
    assert_eq!(snapshot.lifetime_estimated_tokens_saved, 1_100);
}

#[test]
fn load_or_create_ignores_old_persisted_snapshot_schema() {
    let base_dir = std::env::temp_dir().join(format!(
        "headroom-savings-state-test-{}",
        uuid::Uuid::new_v4()
    ));
    ensure_data_dirs(&base_dir).expect("create temp dirs");

    std::fs::write(telemetry_file(&base_dir, "savings-records.jsonl"), "")
        .expect("write empty journal");
    let persisted = PersistedSavingsState {
        schema_version: 1,
        session_requests: 5,
        session_estimated_savings_usd: 0.9,
        session_estimated_tokens_saved: 900,
        session_savings_pct: 18.0,
        lifetime_requests: 12,
        lifetime_estimated_savings_usd: 2.4,
        lifetime_estimated_tokens_saved: 2_400,
        last_observation: Some(SavingsObservation {
            observed_at: Utc::now(),
            last_activity_at: Some(Utc::now()),
            session_requests: 5,
            session_estimated_savings_usd: 0.9,
            session_estimated_tokens_saved: 900,
            session_actual_cost_usd: 0.0,
            session_total_tokens_sent: 0,
        }),
        last_rtk_observation: None,
        display_session_baseline: None,
        session_savings_history: Vec::new(),
        session_hourly_buckets: std::collections::BTreeMap::new(),
        daily_savings: std::collections::BTreeMap::new(),
        hourly_savings: std::collections::BTreeMap::new(),
    };
    std::fs::write(
        config_file(&base_dir, "savings-state.json"),
        serde_json::to_vec_pretty(&persisted).expect("serialize persisted state"),
    )
    .expect("write persisted state");

    let tracker = SavingsTracker::load_or_create(&base_dir).expect("load tracker");
    assert!((tracker.lifetime_estimated_savings_usd - 0.0).abs() < 1e-9);
    assert_eq!(tracker.lifetime_estimated_tokens_saved, 0);
    assert_eq!(tracker.lifetime_requests, 0);

    let _ = std::fs::remove_dir_all(base_dir);
}

#[test]
fn ingest_native_rollups_writes_settled_days_only_and_is_idempotent() {
    let mut tracker = make_tracker();
    let cutoff = "2026-06-02";
    let today = "2026-06-16";
    let native_daily = vec![
        daily("2026-06-01", 999, 9.99), // pre-cutoff -> skipped
        daily("2026-06-10", 100, 1.0),  // settled -> ingested
        daily("2026-06-16", 500, 5.0),  // today -> left to observe
    ];
    let native_hourly = vec![
        hourly("2026-06-10T09:00", 40), // settled day -> ingested
        hourly("2026-06-16T09:00", 60), // today -> skipped
    ];

    assert!(tracker.ingest_native_rollups(&native_daily, &native_hourly, cutoff, today));

    let daily_dates: Vec<String> = tracker
        .daily_savings()
        .into_iter()
        .map(|p| p.date)
        .collect();
    assert_eq!(daily_dates, vec!["2026-06-10"]);
    let hourly_keys: Vec<String> = tracker
        .hourly_savings()
        .into_iter()
        .map(|p| p.hour)
        .collect();
    assert_eq!(hourly_keys, vec!["2026-06-10T09:00"]);

    // Re-ingesting identical data must not report a change (no needless persist).
    assert!(!tracker.ingest_native_rollups(&native_daily, &native_hourly, cutoff, today));
}

#[test]
fn ingest_native_rollups_overwrites_stale_tracker_value_with_authoritative() {
    let mut tracker = make_tracker();
    // A prior, approximate self-observed value for a settled day.
    assert!(tracker.ingest_native_rollups(
        &[daily("2026-06-10", 50, 0.5)],
        &[],
        "2026-06-02",
        "2026-06-16",
    ));
    // Backend reports the authoritative (different) value -> overwrite + change.
    assert!(tracker.ingest_native_rollups(
        &[daily("2026-06-10", 100, 1.0)],
        &[],
        "2026-06-02",
        "2026-06-16",
    ));
    let point = tracker
        .daily_savings()
        .into_iter()
        .find(|p| p.date == "2026-06-10")
        .expect("settled day present");
    assert_eq!(point.estimated_tokens_saved, 100);
}

#[test]
fn ingest_native_rollups_leaves_days_absent_from_native_untouched() {
    // Guards the integrity property: once the trimmed boundary bucket is
    // dropped by the parser it is absent from `native`, so ingestion must
    // never clobber the good value archived on the prior render.
    let mut tracker = make_tracker();
    assert!(tracker.ingest_native_rollups(
        &[daily("2026-06-10", 100, 1.0)],
        &[],
        "2026-06-02",
        "2026-06-16",
    ));
    // Next render: June 10 is now the dropped boundary (absent); only the
    // newer settled day arrives.
    assert!(tracker.ingest_native_rollups(
        &[daily("2026-06-11", 70, 0.7)],
        &[],
        "2026-06-02",
        "2026-06-16",
    ));
    let by_date: std::collections::BTreeMap<String, u64> = tracker
        .daily_savings()
        .into_iter()
        .map(|p| (p.date, p.estimated_tokens_saved))
        .collect();
    assert_eq!(by_date.get("2026-06-10"), Some(&100)); // preserved
    assert_eq!(by_date.get("2026-06-11"), Some(&70)); // newly archived
}

// merge_daily_savings

#[test]
fn merge_daily_tracker_preferred_before_cutoff() {
    let tracker = vec![daily("2026-04-13", 500, 1.0)];
    let history = vec![daily("2026-04-13", 999, 2.0)];
    let result = merge_daily_savings(tracker, history, "2026-04-20");
    assert_eq!(result.len(), 1);
    // tracker wins pre-cutoff
    assert_eq!(result[0].estimated_tokens_saved, 500);
}

#[test]
fn merge_daily_history_preferred_on_and_after_cutoff() {
    let tracker = vec![daily("2026-04-20", 100, 0.5)];
    let history = vec![daily("2026-04-20", 800, 2.0)];
    let result = merge_daily_savings(tracker, history, "2026-04-20");
    assert_eq!(result.len(), 1);
    // history wins on cutoff date
    assert_eq!(result[0].estimated_tokens_saved, 800);
}

#[test]
fn merge_daily_fallback_when_only_tracker_has_post_cutoff_day() {
    let tracker = vec![daily("2026-04-21", 300, 1.2)];
    let result = merge_daily_savings(tracker, vec![], "2026-04-20");
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].estimated_tokens_saved, 300);
}

#[test]
fn merge_daily_drops_history_pre_cutoff() {
    // Pre-cutoff is tracker-only: empty tracker + pre-cutoff history => no entry.
    // This protects against pre-v6 schema drift leaking into the graph.
    let history = vec![daily("2026-04-10", 400, 1.5)];
    let result = merge_daily_savings(vec![], history, "2026-04-20");
    assert!(result.is_empty());
}

#[test]
fn merge_daily_combines_days_from_both_sources() {
    let tracker = vec![daily("2026-04-10", 200, 0.8), daily("2026-04-13", 300, 1.0)];
    let history = vec![daily("2026-04-20", 500, 2.0), daily("2026-04-21", 600, 2.5)];
    let mut result = merge_daily_savings(tracker, history, "2026-04-20");
    result.sort_by(|a, b| a.date.cmp(&b.date));
    assert_eq!(result.len(), 4);
    assert_eq!(result[0].date, "2026-04-10");
    assert_eq!(result[3].date, "2026-04-21");
}

// merge_hourly_savings

#[test]
fn merge_hourly_tracker_preferred_before_cutoff() {
    let tracker = vec![hourly("2026-04-13T10:00", 500)];
    let history = vec![hourly("2026-04-13T10:00", 999)];
    let result = merge_hourly_savings(tracker, history, "2026-04-20T00:00");
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].estimated_tokens_saved, 500);
}

#[test]
fn merge_hourly_history_preferred_on_and_after_cutoff() {
    let tracker = vec![hourly("2026-04-20T09:00", 100)];
    let history = vec![hourly("2026-04-20T09:00", 800)];
    let result = merge_hourly_savings(tracker, history, "2026-04-20T00:00");
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].estimated_tokens_saved, 800);
}

#[test]
fn merge_hourly_drops_history_pre_cutoff() {
    // Pre-cutoff is tracker-only: empty tracker + pre-cutoff history => no entries.
    let tracker: Vec<HourlySavingsPoint> = vec![];
    let history = vec![
        hourly("2026-04-13T09:00", 400),
        hourly("2026-04-13T10:00", 600),
    ];
    let result = merge_hourly_savings(tracker, history, "2026-04-20T00:00");
    assert!(result.is_empty());
}
