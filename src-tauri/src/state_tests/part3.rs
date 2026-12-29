use super::*;

#[test]
fn first_observation_backfills_hourly_history_for_today() {
    let mut tracker = make_tracker();
    let today = Local::now().date_naive();

    // Pick three local-time hours today and convert to UTC components for
    // history_point_at. Feeding the local date directly into UTC builders
    // breaks in any TZ where local-hour-N maps to a different UTC date.
    let to_utc_components = |local_hour: u32| -> (i32, u32, u32, u32) {
        let utc = Local
            .with_ymd_and_hms(today.year(), today.month(), today.day(), local_hour, 0, 0)
            .single()
            .expect("unambiguous local time")
            .with_timezone(&Utc);
        (utc.year(), utc.month(), utc.day(), utc.hour())
    };
    let (y0, m0, d0, h0) = to_utc_components(8);
    let (y1, m1, d1, h1) = to_utc_components(9);
    let (y2, m2, d2, h2) = to_utc_components(15);
    let expected_first_hour = super::super::local_hour_key(
        Utc.with_ymd_and_hms(y1, m1, d1, h1, 0, 0)
            .single()
            .expect("valid timestamp")
            .with_timezone(&Local),
    );
    let expected_second_hour = super::super::local_hour_key(
        Utc.with_ymd_and_hms(y2, m2, d2, h2, 0, 0)
            .single()
            .expect("valid timestamp")
            .with_timezone(&Local),
    );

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
                history_point_at(y0, m0, d0, h0, 0),
                history_point_at(y1, m1, d1, h1, 400),
                history_point_at(y2, m2, d2, h2, 1_000),
            ],
            ..Default::default()
        })
        .expect("snapshot");

    let today_key = today.format("%Y-%m-%d").to_string();
    let hourly = tracker
        .hourly_savings()
        .into_iter()
        .filter(|point| point.hour.starts_with(&format!("{today_key}T")))
        .collect::<Vec<_>>();
    assert_eq!(hourly.len(), 2);
    assert_eq!(hourly[0].hour, expected_first_hour);
    assert_eq!(hourly[0].estimated_tokens_saved, 400);
    assert_eq!(hourly[1].hour, expected_second_hour);
    assert_eq!(hourly[1].estimated_tokens_saved, 600);
    assert_eq!(hourly[0].total_tokens_sent, 1_200);
    assert_eq!(hourly[1].total_tokens_sent, 1_800);
}

#[test]
fn claude_project_scan_dedupes_repeated_session_files() {
    let test_dir = temp_test_dir("headroom-project-scan");
    fs::create_dir_all(&test_dir).expect("create temp dir");
    let session_file = test_dir.join("session.jsonl");
    fs::write(&session_file, "{\"cwd\":\"/tmp/project\"}\n").expect("write session file");

    let mut scan = ClaudeProjectScan::default();
    scan.add_session_files(vec![session_file.clone(), session_file]);

    assert_eq!(scan.session_files.len(), 1);

    fs::remove_dir_all(&test_dir).expect("remove temp dir");
}

#[cfg(unix)]
#[test]
fn claude_project_scan_dedupes_symlinked_session_files() {
    use std::os::unix::fs::symlink;

    let test_dir = temp_test_dir("headroom-project-scan-symlink");
    fs::create_dir_all(&test_dir).expect("create temp dir");
    let real_dir = test_dir.join("real");
    let alias_dir = test_dir.join("alias");
    fs::create_dir_all(&real_dir).expect("create real dir");
    symlink(&real_dir, &alias_dir).expect("create alias symlink");

    let real_file = real_dir.join("session.jsonl");
    let alias_file = alias_dir.join("session.jsonl");
    fs::write(&real_file, "{\"cwd\":\"/tmp/project\"}\n").expect("write session file");

    let mut scan = ClaudeProjectScan::default();
    scan.add_session_files(vec![real_file, alias_file]);

    assert_eq!(scan.session_files.len(), 1);

    fs::remove_dir_all(&test_dir).expect("remove temp dir");
}

#[test]
fn parse_headroom_stats_uses_compression_scoped_savings_fields() {
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "persistent_savings": {
                "lifetime": {
                    "tokens_saved": 2400,
                    "compression_savings_usd": 0.84
                }
            },
            "requests": { "total": 5 },
            "tokens": {
                "saved": 1200,
                "total_after_compression": 3600
            },
            "cost": {
                "compression_savings_usd": 0.42,
                "savings_usd": 9.99,
                "net_savings_usd": 8.88,
                "actual_cost_usd": 1.23
            },
            "savings_history": [
                ["2026-03-21T10:00:00Z", 1200]
            ]
        }"#,
    )
    .expect("parsed stats");

    assert_eq!(parsed.session_requests, Some(5));
    assert_eq!(parsed.session_estimated_tokens_saved, Some(1_200));
    assert_eq!(parsed.session_estimated_savings_usd, Some(0.42));
    assert_eq!(parsed.session_actual_cost_usd, Some(1.23));
    assert_eq!(parsed.session_total_tokens_sent, Some(3_600));
    assert_eq!(parsed.savings_history.len(), 1);
}

#[test]
fn parse_output_reduction_reads_available_estimate_from_by_layer() {
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "requests": { "total": 5 },
            "tokens": { "saved": 1200 },
            "savings": {
                "by_layer": {
                    "output_shaping": {
                        "available": true,
                        "method": "estimated",
                        "reduction_percent": 18.4,
                        "ci_low_percent": 9.1,
                        "ci_high_percent": 27.7,
                        "requests": 340
                    }
                }
            }
        }"#,
    )
    .expect("parsed stats");

    let reduction = parsed.output_reduction.expect("output reduction present");
    assert_eq!(reduction.method, "estimated");
    assert_eq!(reduction.reduction_percent, 18.4);
    assert_eq!(reduction.ci_low_percent, 9.1);
    assert_eq!(reduction.ci_high_percent, 27.7);
    assert_eq!(reduction.requests, 340);
}

#[test]
fn parse_output_reduction_is_none_when_unavailable() {
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "requests": { "total": 5 },
            "tokens": { "saved": 1200 },
            "savings": {
                "by_layer": {
                    "output_shaping": { "available": false }
                }
            }
        }"#,
    )
    .expect("parsed stats");
    assert!(parsed.output_reduction.is_none());
}

#[test]
fn parse_output_reduction_falls_back_to_tokens_block() {
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "requests": { "total": 5 },
            "tokens": {
                "saved": 1200,
                "output_reduction": {
                    "available": true,
                    "method": "measured",
                    "reduction_percent": 22.0,
                    "ci_low_percent": 15.0,
                    "ci_high_percent": 29.0,
                    "requests": 90
                }
            }
        }"#,
    )
    .expect("parsed stats");
    let reduction = parsed.output_reduction.expect("output reduction present");
    assert_eq!(reduction.method, "measured");
    assert_eq!(reduction.requests, 90);
}

#[test]
fn parse_headroom_stats_ratio_uses_new_input_not_cached_prefix() {
    // The cached prefix (cache_read) is re-sent every turn but never
    // compressed; it must not inflate the savings denominator. Under prompt
    // caching, new content lands in cache_write (here 7_000) plus any
    // uncached input (1_000), so new input is 8_000 and the ratio is
    // 2000 / (2000 + 8000) = 20% -- the 92_000 cache_read is excluded.
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "requests": { "total": 7 },
            "tokens": {
                "saved": 2000,
                "input": 100000
            },
            "prefix_cache": {
                "totals": {
                    "cache_read_tokens": 92000,
                    "cache_write_tokens": 7000,
                    "uncached_input_tokens": 1000
                }
            }
        }"#,
    )
    .expect("parsed stats");

    assert_eq!(parsed.session_estimated_tokens_saved, Some(2_000));
    // Denominator is new input (cache_write + uncached), not the 100_000
    // forwarded total and not uncached alone.
    assert_eq!(parsed.session_total_tokens_sent, Some(8_000));
    let pct = parsed.session_savings_pct.expect("savings pct");
    assert!((pct - 20.0).abs() < 1e-9, "expected 20%, got {pct}");
}

#[test]
fn parse_headroom_stats_falls_back_to_total_when_new_input_is_zero() {
    // Fully-cached snapshot: prefix_cache.totals is present but cache_write
    // and uncached are both 0, so new_input_tokens is Some(0). The fallback
    // to the forwarded total (50_000) must still apply -- otherwise the
    // Some(0) skips `.or` and is dropped, leaving savings with zero spend.
    let parsed = parse_headroom_stats_from_json(
        r#"{
            "tokens": {
                "saved": 2000,
                "input": 50000
            },
            "prefix_cache": {
                "totals": {
                    "cache_read_tokens": 92000,
                    "cache_write_tokens": 0,
                    "uncached_input_tokens": 0
                }
            }
        }"#,
    )
    .expect("parsed stats");

    assert_eq!(parsed.session_estimated_tokens_saved, Some(2_000));
    assert_eq!(parsed.session_total_tokens_sent, Some(50_000));
}

#[test]
fn parse_headroom_stats_history_reads_hourly_and_daily_rollups() {
    let parsed = parse_headroom_stats_history_from_json(
        r#"{
            "lifetime": {
                "tokens_saved": 205,
                "compression_savings_usd": 0.205
            },
            "series": {
                "hourly": [
                    {
                        "timestamp": "2026-03-27T09:00:00Z",
                        "tokens_saved": 150,
                        "compression_savings_usd_delta": 0.15,
                        "total_tokens_saved": 150,
                        "compression_savings_usd": 0.15
                    },
                    {
                        "timestamp": "2026-03-27T10:00:00Z",
                        "tokens_saved": 25,
                        "compression_savings_usd_delta": 0.025,
                        "total_tokens_saved": 175,
                        "compression_savings_usd": 0.175
                    }
                ],
                "daily": [
                    {
                        "timestamp": "2026-03-27T00:00:00Z",
                        "tokens_saved": 175,
                        "compression_savings_usd_delta": 0.175,
                        "total_tokens_saved": 175,
                        "compression_savings_usd": 0.175
                    }
                ]
            }
        }"#,
    )
    .expect("parsed history");

    assert_eq!(parsed.lifetime_estimated_tokens_saved, Some(205));
    assert_eq!(parsed.lifetime_estimated_savings_usd, Some(0.205));
    assert_eq!(parsed.hourly.len(), 2);
    assert_eq!(parsed.hourly[0].tokens_saved, 150);
    assert!((parsed.hourly[0].compression_savings_usd_delta - 0.15).abs() < 1e-9);
    assert_eq!(parsed.daily.len(), 1);

    let daily_points = parsed.daily_savings();
    assert_eq!(daily_points.len(), 1);
    assert_eq!(daily_points[0].date, "2026-03-27");
    assert_eq!(daily_points[0].estimated_tokens_saved, 175);
    assert!((daily_points[0].estimated_savings_usd - 0.175).abs() < 1e-9);
    assert_eq!(daily_points[0].actual_cost_usd, 0.0);
    assert_eq!(daily_points[0].total_tokens_sent, 0);

    let hourly_points = parsed.hourly_savings();
    assert_eq!(hourly_points.len(), 2);
    let expected_hour = Utc
        .with_ymd_and_hms(2026, 3, 27, 9, 0, 0)
        .single()
        .expect("hour")
        .with_timezone(&Local)
        .format("%Y-%m-%dT%H:00")
        .to_string();
    assert_eq!(hourly_points[0].hour, expected_hour);
    assert_eq!(hourly_points[0].estimated_tokens_saved, 150);
    assert!((hourly_points[0].estimated_savings_usd - 0.15).abs() < 1e-9);
    // No by_provider in this fixture -> empty breakdown.
    assert!(hourly_points[0].by_provider.is_empty());
}

#[test]
fn parse_headroom_stats_history_drops_carryover_boundary_when_trimmed() {
    // stored_points == max_history_points => the stored history was trimmed,
    // so the oldest rollup bucket (10:00 / day-of) carries a spurious
    // cumulative delta and must be dropped; the real 11:00 bucket stays.
    let body = r#"{
        "lifetime": { "tokens_saved": 1000, "compression_savings_usd": 10.0 },
        "retention": { "max_history_points": 5000 },
        "history_summary": { "stored_points": 5000 },
        "series": {
            "hourly": [
                {
                    "timestamp": "2026-06-09T10:00:00Z",
                    "tokens_saved": 900,
                    "compression_savings_usd_delta": 9.0,
                    "total_tokens_saved": 900,
                    "compression_savings_usd": 9.0
                },
                {
                    "timestamp": "2026-06-09T11:00:00Z",
                    "tokens_saved": 100,
                    "compression_savings_usd_delta": 1.0,
                    "total_tokens_saved": 1000,
                    "compression_savings_usd": 10.0
                }
            ],
            "daily": [
                {
                    "timestamp": "2026-06-09T00:00:00Z",
                    "tokens_saved": 900,
                    "compression_savings_usd_delta": 9.0,
                    "total_tokens_saved": 900,
                    "compression_savings_usd": 9.0
                },
                {
                    "timestamp": "2026-06-10T00:00:00Z",
                    "tokens_saved": 100,
                    "compression_savings_usd_delta": 1.0,
                    "total_tokens_saved": 1000,
                    "compression_savings_usd": 10.0
                }
            ]
        }
    }"#;
    let parsed = parse_headroom_stats_history_from_json(body).expect("parsed history");

    // Boundary bucket dropped; lifetime totals untouched.
    assert_eq!(parsed.lifetime_estimated_tokens_saved, Some(1000));
    assert_eq!(parsed.daily.len(), 1);
    assert_eq!(parsed.daily[0].tokens_saved, 100);
    assert_eq!(parsed.hourly.len(), 1);
    assert_eq!(parsed.hourly[0].tokens_saved, 100);
}

#[test]
fn parse_headroom_stats_history_keeps_first_bucket_when_not_trimmed() {
    // stored_points < max_history_points => untrimmed (new user); the first
    // bucket is the genuine origin and must be preserved.
    let body = r#"{
        "lifetime": { "tokens_saved": 1000, "compression_savings_usd": 10.0 },
        "retention": { "max_history_points": 5000 },
        "history_summary": { "stored_points": 12 },
        "series": {
            "daily": [
                {
                    "timestamp": "2026-06-09T00:00:00Z",
                    "tokens_saved": 900,
                    "compression_savings_usd_delta": 9.0,
                    "total_tokens_saved": 900,
                    "compression_savings_usd": 9.0
                },
                {
                    "timestamp": "2026-06-10T00:00:00Z",
                    "tokens_saved": 100,
                    "compression_savings_usd_delta": 1.0,
                    "total_tokens_saved": 1000,
                    "compression_savings_usd": 10.0
                }
            ]
        }
    }"#;
    let parsed = parse_headroom_stats_history_from_json(body).expect("parsed history");
    assert_eq!(parsed.daily.len(), 2);
    assert_eq!(parsed.daily[0].tokens_saved, 900);
}
