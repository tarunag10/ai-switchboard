use super::*;

#[test]
fn parse_headroom_stats_history_attributes_hourly_by_provider() {
    let parsed = parse_headroom_stats_history_from_json(
        r#"{
            "series": {
                "hourly": [
                    {
                        "timestamp": "2026-03-27T09:00:00Z",
                        "tokens_saved": 140,
                        "compression_savings_usd_delta": 0.14,
                        "total_input_tokens_delta": 200,
                        "total_input_cost_usd_delta": 0.40,
                        "by_provider": {
                            "openai": {
                                "tokens_saved": 40,
                                "compression_savings_usd_delta": 0.04,
                                "total_input_tokens_delta": 80,
                                "total_input_cost_usd_delta": 0.16
                            },
                            "anthropic": {
                                "tokens_saved": 100,
                                "compression_savings_usd_delta": 0.10,
                                "total_input_tokens_delta": 120,
                                "total_input_cost_usd_delta": 0.24
                            }
                        }
                    }
                ]
            }
        }"#,
    )
    .expect("parsed history");

    // Parsed rollup keeps every provider, sorted by name for stable display.
    let providers = &parsed.hourly[0].by_provider;
    assert_eq!(providers.len(), 2);
    assert_eq!(providers[0].provider, "anthropic");
    assert_eq!(providers[1].provider, "openai");

    // hourly_savings() maps the delta fields onto the display point.
    let hourly_points = parsed.hourly_savings();
    let by_provider = &hourly_points[0].by_provider;
    assert_eq!(by_provider.len(), 2);
    let anthropic = &by_provider[0];
    assert_eq!(anthropic.provider, "anthropic");
    assert_eq!(anthropic.estimated_tokens_saved, 100);
    assert!((anthropic.estimated_savings_usd - 0.10).abs() < 1e-9);
    assert_eq!(anthropic.total_tokens_sent, 120);
    assert!((anthropic.actual_cost_usd - 0.24).abs() < 1e-9);
    let openai = &by_provider[1];
    assert_eq!(openai.provider, "openai");
    assert_eq!(openai.estimated_tokens_saved, 40);
    // Per-provider tokens-saved sum back to the bucket total.
    assert_eq!(
        anthropic.estimated_tokens_saved + openai.estimated_tokens_saved,
        hourly_points[0].estimated_tokens_saved
    );
}

#[test]
fn parse_headroom_stats_accepts_naive_local_savings_history_timestamps() {
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "requests": { "total": 5 },
            "tokens": {
                "input": 3600,
                "saved": 1200
            },
            "cost": {
                "compression_savings_usd": 0.42,
                "total_input_cost_usd": 0.08
            },
            "savings_history": [
                ["2026-03-24T11:52:00.866732", 1200]
            ]
        }"#,
    )
    .expect("parsed stats");

    assert_eq!(parsed.savings_history.len(), 1);
}

#[test]
fn parse_headroom_stats_prefers_actual_input_cost_and_ignores_generic_total_cost() {
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "requests": { "total": 5 },
            "tokens": {
                "saved": 1200,
                "actual_input_tokens": 3600
            },
            "cost": {
                "compression_savings_usd": 0.42,
                "actual_input_cost_usd": 0.08,
                "total_usd": 1.75
            }
        }"#,
    )
    .expect("parsed stats");

    assert_eq!(parsed.session_actual_cost_usd, Some(0.08));
    assert_eq!(parsed.session_total_tokens_sent, Some(3_600));
}

#[test]
fn parse_headroom_stats_reads_total_input_fields_from_stats_cost_block() {
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "requests": { "total": 5 },
            "tokens": {
                "input": 3600,
                "saved": 1200
            },
            "cost": {
                "compression_savings_usd": 0.42,
                "total_input_cost_usd": 0.08,
                "cost_with_headroom_usd": 0.08
            }
        }"#,
    )
    .expect("parsed stats");

    assert_eq!(parsed.session_actual_cost_usd, Some(0.08));
    assert_eq!(parsed.session_total_tokens_sent, Some(3_600));
}

#[test]
fn parse_headroom_stats_does_not_derive_spend_when_actual_cost_is_missing() {
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "requests": { "total": 5 },
            "tokens": {
                "saved": 1200,
                "total_after_compression": 3600
            },
            "cost": {
                "compression_savings_usd": 0.42,
                "total_usd": 1.75
            }
        }"#,
    )
    .expect("parsed stats");

    assert_eq!(parsed.session_actual_cost_usd, None);
    assert_eq!(parsed.session_total_tokens_sent, Some(3_600));
}

#[test]
fn parse_headroom_stats_does_not_derive_tokens_sent_when_missing() {
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "requests": { "total": 5 },
            "tokens": {
                "saved": 1200,
                "savings_percent": 25.0
            },
            "cost": {
                "compression_savings_usd": 0.42,
                "actual_input_cost_usd": 0.08
            }
        }"#,
    )
    .expect("parsed stats");

    assert_eq!(parsed.session_total_tokens_sent, None);
    assert_eq!(parsed.session_actual_cost_usd, Some(0.08));
}

#[test]
fn first_observation_without_savings_history_does_not_invent_hourly_bucket_totals() {
    let mut tracker = make_tracker();
    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(4),
            session_estimated_savings_usd: Some(0.5),
            session_estimated_tokens_saved: Some(1_000),
            session_savings_pct: Some(25.0),
            session_actual_cost_usd: Some(0.3),
            session_total_tokens_sent: Some(3_000),
            savings_history: Vec::new(),
            ..Default::default()
        })
        .expect("snapshot");

    assert!(tracker.hourly_savings().is_empty());
    assert!(tracker.daily_savings().is_empty());
}

#[test]
fn spend_backfill_is_distributed_across_existing_session_hours() {
    let mut tracker = make_tracker();

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(4),
            session_estimated_savings_usd: Some(0.5),
            session_estimated_tokens_saved: Some(1_000),
            session_savings_pct: Some(25.0),
            session_actual_cost_usd: Some(0.0),
            session_total_tokens_sent: Some(3_000),
            savings_history: vec![
                history_point_at(2026, 3, 20, 11, 0),
                history_point_at(2026, 3, 20, 12, 400),
                history_point_at(2026, 3, 21, 12, 1_000),
            ],
            ..Default::default()
        })
        .expect("first snapshot");

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(4),
            session_estimated_savings_usd: Some(0.5),
            session_estimated_tokens_saved: Some(1_000),
            session_savings_pct: Some(25.0),
            session_actual_cost_usd: Some(0.3),
            session_total_tokens_sent: Some(3_000),
            savings_history: vec![
                history_point_at(2026, 3, 20, 11, 0),
                history_point_at(2026, 3, 20, 12, 400),
                history_point_at(2026, 3, 21, 12, 1_000),
            ],
            ..Default::default()
        })
        .expect("second snapshot");

    let daily = tracker.daily_savings();
    assert_eq!(daily.len(), 2);
    assert!((daily[0].actual_cost_usd - 0.12).abs() < 1e-9);
    assert!((daily[1].actual_cost_usd - 0.18).abs() < 1e-9);
}

#[test]
fn incremental_updates_use_savings_history_hour_keys_instead_of_now() {
    let mut tracker = make_tracker();

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(1),
            session_estimated_savings_usd: Some(0.2),
            session_estimated_tokens_saved: Some(400),
            session_savings_pct: Some(25.0),
            session_actual_cost_usd: Some(0.12),
            session_total_tokens_sent: Some(1_200),
            savings_history: vec![
                history_point_at(2026, 3, 20, 8, 0),
                history_point_at(2026, 3, 20, 9, 400),
            ],
            ..Default::default()
        })
        .expect("first snapshot");

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(2),
            session_estimated_savings_usd: Some(0.5),
            session_estimated_tokens_saved: Some(1_000),
            session_savings_pct: Some(25.0),
            session_actual_cost_usd: Some(0.3),
            session_total_tokens_sent: Some(3_000),
            savings_history: vec![
                history_point_at(2026, 3, 20, 9, 400),
                history_point_at(2026, 3, 20, 10, 1_000),
            ],
            ..Default::default()
        })
        .expect("second snapshot");

    let hourly = tracker.hourly_savings();
    let expected_first_hour = Utc
        .with_ymd_and_hms(2026, 3, 20, 9, 0, 0)
        .single()
        .expect("first hour")
        .with_timezone(&Local)
        .format("%Y-%m-%dT%H:00")
        .to_string();
    let expected_second_hour = Utc
        .with_ymd_and_hms(2026, 3, 20, 10, 0, 0)
        .single()
        .expect("second hour")
        .with_timezone(&Local)
        .format("%Y-%m-%dT%H:00")
        .to_string();

    assert_eq!(hourly.len(), 2);
    assert_eq!(hourly[0].hour, expected_first_hour);
    assert_eq!(hourly[0].estimated_tokens_saved, 400);
    assert_eq!(hourly[1].hour, expected_second_hour);
    assert_eq!(hourly[1].estimated_tokens_saved, 600);
    assert_eq!(hourly[1].total_tokens_sent, 1_800);
}

#[test]
fn observing_repairs_stale_current_session_hourly_overlay() {
    let mut tracker = make_tracker();
    tracker.last_observation = Some(SavingsObservation {
        observed_at: Utc::now(),
        last_activity_at: Some(Utc::now()),
        session_requests: 10,
        session_estimated_savings_usd: 10.0,
        session_estimated_tokens_saved: 10_000,
        session_actual_cost_usd: 1.0,
        session_total_tokens_sent: 5_000,
    });
    tracker.session_hourly_buckets.insert(
        "2026-03-24T13:00".into(),
        DailySavingsBucket {
            estimated_savings_usd: 20.0,
            estimated_tokens_saved: 6_000_000,
            actual_cost_usd: 0.01,
            total_tokens_sent: 600_000,
        },
    );
    tracker.hourly_savings.insert(
        "2026-03-24T13:00".into(),
        DailySavingsBucket {
            estimated_savings_usd: 20.0,
            estimated_tokens_saved: 6_000_000,
            actual_cost_usd: 0.01,
            total_tokens_sent: 600_000,
        },
    );
    tracker.daily_savings.insert(
        "2026-03-24".into(),
        DailySavingsBucket {
            estimated_savings_usd: 20.0,
            estimated_tokens_saved: 6_000_000,
            actual_cost_usd: 0.01,
            total_tokens_sent: 600_000,
        },
    );

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(11),
            session_estimated_savings_usd: Some(10.1),
            session_estimated_tokens_saved: Some(10_200),
            session_savings_pct: Some(50.0),
            session_actual_cost_usd: Some(1.01),
            session_total_tokens_sent: Some(5_100),
            savings_history: vec![
                history_point_at(2026, 3, 24, 11, 0),
                history_point_at(2026, 3, 24, 12, 10_200),
            ],
            ..Default::default()
        })
        .expect("snapshot");

    let hourly = tracker.hourly_savings();
    assert_eq!(hourly.len(), 1);
    assert_eq!(hourly[0].estimated_tokens_saved, 10_200);
    assert!((hourly[0].estimated_savings_usd - 10.1).abs() < 1e-9);
}

#[test]
fn persisted_session_history_prevents_rolling_window_from_reassigning_older_hour() {
    let mut tracker = make_tracker();

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(2),
            session_estimated_savings_usd: Some(0.5),
            session_estimated_tokens_saved: Some(1_000),
            session_savings_pct: Some(25.0),
            session_actual_cost_usd: Some(0.3),
            session_total_tokens_sent: Some(3_000),
            savings_history: vec![
                history_point_at(2026, 3, 20, 8, 0),
                history_point_at(2026, 3, 20, 9, 400),
                history_point_at(2026, 3, 20, 10, 1_000),
            ],
            ..Default::default()
        })
        .expect("first snapshot");

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(3),
            session_estimated_savings_usd: Some(0.6),
            session_estimated_tokens_saved: Some(1_200),
            session_savings_pct: Some(25.0),
            session_actual_cost_usd: Some(0.36),
            session_total_tokens_sent: Some(3_600),
            savings_history: vec![
                history_point_at(2026, 3, 20, 10, 1_000),
                history_point_at(2026, 3, 20, 10, 1_200),
            ],
            ..Default::default()
        })
        .expect("second snapshot");

    let hourly = tracker.hourly_savings();
    assert_eq!(hourly.len(), 2);
    assert_eq!(hourly[0].estimated_tokens_saved, 400);
    assert_eq!(hourly[1].estimated_tokens_saved, 800);
}

#[test]
fn single_visible_history_point_does_not_invent_hourly_attribution() {
    let mut tracker = make_tracker();

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(1),
            session_estimated_savings_usd: Some(0.2),
            session_estimated_tokens_saved: Some(400),
            session_savings_pct: Some(25.0),
            session_actual_cost_usd: Some(0.12),
            session_total_tokens_sent: Some(1_200),
            savings_history: vec![history_point_at(2026, 3, 20, 9, 400)],
            ..Default::default()
        })
        .expect("snapshot");

    assert!(tracker.hourly_savings().is_empty());
    assert!(tracker.daily_savings().is_empty());
}
