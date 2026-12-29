use super::*;

#[test]
fn record_known_good_plan_tier_skips_unknown() {
    use crate::models::ClaudePlanTier;
    let base_dir = temp_test_dir("headroom-last-known-good-skip-unknown");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    state.record_known_good_plan_tier(&ClaudePlanTier::Pro);
    state.record_known_good_plan_tier(&ClaudePlanTier::Unknown);
    assert!(matches!(
        state.last_known_good_plan_tier(),
        Some(ClaudePlanTier::Pro)
    ));
    fs::remove_dir_all(base_dir).ok();
}

#[test]
fn last_known_good_plan_persists_across_appstate_reload() {
    use crate::models::ClaudePlanTier;
    let base_dir = temp_test_dir("headroom-last-known-good-persist");
    {
        let state = AppState::new_in(base_dir.clone()).expect("app state");
        state.record_known_good_plan_tier(&ClaudePlanTier::Max5x);
    }
    let reloaded = AppState::new_in(base_dir.clone()).expect("reloaded app state");
    assert!(matches!(
        reloaded.last_known_good_plan_tier(),
        Some(ClaudePlanTier::Max5x)
    ));
    fs::remove_dir_all(base_dir).ok();
}

#[test]
fn record_known_good_plan_tier_overwrites_with_newer_known_tier() {
    use crate::models::ClaudePlanTier;
    let base_dir = temp_test_dir("headroom-last-known-good-overwrite");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    state.record_known_good_plan_tier(&ClaudePlanTier::Pro);
    state.record_known_good_plan_tier(&ClaudePlanTier::Max20x);
    assert!(matches!(
        state.last_known_good_plan_tier(),
        Some(ClaudePlanTier::Max20x)
    ));
    fs::remove_dir_all(base_dir).ok();
}

#[test]
fn runtime_maintenance_plan_prefers_requirements_repair_when_only_lock_is_stale() {
    let base_dir = temp_test_dir("headroom-maintenance-repair");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    write_headroom_receipt(
        &base_dir,
        crate::tool_manager::HEADROOM_PINNED_VERSION,
        "stale",
    );

    let plan = state.runtime_maintenance_plan_for_app_version(env!("CARGO_PKG_VERSION"));
    assert!(matches!(
        plan,
        Some(super::super::RuntimeMaintenancePlan::RequirementsRepair)
    ));

    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

#[test]
fn runtime_maintenance_plan_prefers_upgrade_over_requirements_repair() {
    let base_dir = temp_test_dir("headroom-maintenance-upgrade");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    write_headroom_receipt(&base_dir, "0.6.5", "stale");

    let plan = state.runtime_maintenance_plan_for_app_version(env!("CARGO_PKG_VERSION"));
    match plan {
        Some(super::super::RuntimeMaintenancePlan::Upgrade(release)) => {
            assert_eq!(
                release.version(),
                crate::tool_manager::HEADROOM_PINNED_VERSION
            );
        }
        _ => panic!("expected version upgrade plan"),
    }

    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

#[test]
fn runtime_maintenance_plan_skips_when_current_app_version_already_succeeded() {
    let base_dir = temp_test_dir("headroom-maintenance-stamped");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    write_headroom_receipt(&base_dir, "0.9.7", "stale");
    state.stamp_app_version(env!("CARGO_PKG_VERSION"));

    let plan = state.runtime_maintenance_plan_for_app_version(env!("CARGO_PKG_VERSION"));
    assert!(plan.is_none());

    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

#[test]
fn runtime_maintenance_plan_skips_when_retry_budget_is_exhausted() {
    let base_dir = temp_test_dir("headroom-maintenance-budget");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    write_headroom_receipt(&base_dir, "0.6.5", "stale");

    for _ in 0..super::super::MAX_UPGRADE_AUTO_RETRIES {
        state.record_upgrade_failure(RuntimeUpgradeFailure {
            app_version: env!("CARGO_PKG_VERSION").into(),
            target_headroom_version: "0.8.2".into(),
            fallback_headroom_version: Some("0.6.5".into()),
            failure_phase: UpgradeFailurePhase::Install,
            attempts: 0,
            first_attempt_at: Utc::now(),
            last_attempt_at: Utc::now(),
            error_message: "failed".into(),
            error_hint: None,
            rollback_restored: true,
        });
    }

    let plan = state.runtime_maintenance_plan_for_app_version(env!("CARGO_PKG_VERSION"));
    assert!(plan.is_none());

    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

#[test]
fn can_stamp_no_maintenance_allows_stamp_when_version_changed_with_no_failure() {
    let base_dir = temp_test_dir("can-stamp-fresh");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    // Stamp set to an older app version, no failure record.
    state.stamp_app_version("0.3.6-rc.3");
    assert!(state.can_stamp_no_maintenance("0.3.12-rc.3"));
    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

#[test]
fn can_stamp_no_maintenance_skips_stamp_when_already_current() {
    let base_dir = temp_test_dir("can-stamp-idempotent");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    state.stamp_app_version("0.3.12-rc.3");
    assert!(!state.can_stamp_no_maintenance("0.3.12-rc.3"));
    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

#[test]
fn can_stamp_no_maintenance_skips_stamp_when_failure_recorded_for_current_version() {
    let base_dir = temp_test_dir("can-stamp-with-failure");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    state.stamp_app_version("0.3.6-rc.3");
    state.record_upgrade_failure(RuntimeUpgradeFailure {
        app_version: "0.3.12-rc.3".into(),
        target_headroom_version: "0.20.15".into(),
        fallback_headroom_version: Some("0.19.0".into()),
        failure_phase: UpgradeFailurePhase::BootValidation,
        attempts: 0,
        first_attempt_at: Utc::now(),
        last_attempt_at: Utc::now(),
        error_message: "failed".into(),
        error_hint: None,
        rollback_restored: true,
    });
    assert!(!state.can_stamp_no_maintenance("0.3.12-rc.3"));
    // Still allows stamping for an unrelated future version, since the
    // failure record is keyed on the specific version that failed.
    assert!(state.can_stamp_no_maintenance("0.3.13"));
    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

#[test]
fn lifetime_token_milestones_include_firsts_and_repeating_tens() {
    assert_eq!(
        lifetime_token_milestones_crossed(0, 5_000_000),
        vec![100_000, 1_000_000, 5_000_000]
    );
    assert_eq!(
        lifetime_token_milestones_crossed(9_500_000, 21_000_000),
        vec![10_000_000, 20_000_000]
    );
    assert_eq!(lifetime_token_milestones_crossed(0, 150_000), vec![100_000]);
}

#[test]
fn tracker_queues_new_lifetime_token_milestones_once() {
    let mut tracker = make_tracker();

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(1),
            session_estimated_savings_usd: Some(1.0),
            session_estimated_tokens_saved: Some(12_000_000),
            session_savings_pct: Some(50.0),
            session_actual_cost_usd: Some(0.5),
            session_total_tokens_sent: Some(12_000_000),
            savings_history: Vec::new(),
            ..Default::default()
        })
        .expect("snapshot");

    assert_eq!(
        tracker.take_pending_lifetime_token_milestones(),
        vec![100_000, 1_000_000, 5_000_000, 10_000_000]
    );
    assert!(tracker.take_pending_lifetime_token_milestones().is_empty());

    tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(2),
            session_estimated_savings_usd: Some(2.0),
            session_estimated_tokens_saved: Some(21_000_000),
            session_savings_pct: Some(50.0),
            session_actual_cost_usd: Some(1.0),
            session_total_tokens_sent: Some(21_000_000),
            savings_history: Vec::new(),
            ..Default::default()
        })
        .expect("snapshot");

    assert_eq!(
        tracker.take_pending_lifetime_token_milestones(),
        vec![20_000_000]
    );
}

#[test]
fn dashboard_read_path_preserves_pending_milestones_for_analytics() {
    // Regression guard: `state.dashboard()` (tray updater, bootstrap
    // finalize, account activation) must not drain pending milestones.
    // Only `dashboard_with_pending_milestones()` — the path that actually
    // fires the aptabase event, pricing report, and in-app notification —
    // may consume them. A prior refactor drained on every call, so the
    // tray updater's 5s heartbeat silently ate ~50-100% of crossings.
    let base_dir = temp_test_dir("headroom-milestone-preservation");
    let state = AppState::new_in(base_dir.clone()).expect("app state");

    let stats = HeadroomDashboardStats {
        output_reduction: None,
        session_requests: Some(1),
        session_estimated_savings_usd: Some(1.0),
        session_estimated_tokens_saved: Some(1_500_000),
        session_savings_pct: Some(50.0),
        session_actual_cost_usd: Some(0.5),
        session_total_tokens_sent: Some(1_500_000),
        savings_history: Vec::new(),
        ..Default::default()
    };

    let (_, _, _, read_only) = state
        .record_savings_snapshot(&stats, false)
        .expect("snapshot");
    assert!(
        read_only.token.is_empty(),
        "read-only path must not surface milestones"
    );

    let (_, _, _, drained) = state
        .record_savings_snapshot(&stats, true)
        .expect("snapshot");
    assert_eq!(
        drained.token,
        vec![100_000, 1_000_000],
        "drain=true must surface milestones queued by the earlier read-only observe"
    );

    let (_, _, _, drained_again) = state
        .record_savings_snapshot(&stats, true)
        .expect("snapshot");
    assert!(
        drained_again.token.is_empty(),
        "second drain finds nothing: milestones fire exactly once"
    );

    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

#[test]
fn session_counters_follow_headroom_stats() {
    let mut tracker = make_tracker();

    let first = tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(10),
            session_estimated_savings_usd: Some(1.2),
            session_estimated_tokens_saved: Some(1_200),
            session_savings_pct: Some(24.0),
            session_actual_cost_usd: Some(3.8),
            session_total_tokens_sent: Some(3_800),
            savings_history: Vec::new(),
            ..Default::default()
        })
        .expect("first snapshot");
    assert_eq!(first.session_requests, 10);
    assert_eq!(first.session_estimated_tokens_saved, 1_200);
    assert!((first.session_estimated_savings_usd - 1.2).abs() < 1e-9);
    assert!((first.session_savings_pct - 24.0).abs() < 1e-9);
    assert_eq!(first.lifetime_requests, 10);
    assert_eq!(first.lifetime_estimated_tokens_saved, 1_200);
    assert!((first.lifetime_estimated_savings_usd - 1.2).abs() < 1e-9);

    let second = tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(12),
            session_estimated_savings_usd: Some(1.5),
            session_estimated_tokens_saved: Some(1_500),
            session_savings_pct: Some(25.0),
            session_actual_cost_usd: Some(4.5),
            session_total_tokens_sent: Some(4_500),
            savings_history: Vec::new(),
            ..Default::default()
        })
        .expect("second snapshot");
    assert_eq!(second.session_requests, 12);
    assert_eq!(second.session_estimated_tokens_saved, 1_500);
    assert!((second.session_estimated_savings_usd - 1.5).abs() < 1e-9);
    assert_eq!(second.lifetime_requests, 12);
    assert_eq!(second.lifetime_estimated_tokens_saved, 1_500);
    assert!((second.lifetime_estimated_savings_usd - 1.5).abs() < 1e-9);
}

#[test]
fn new_session_resets_live_session_and_keeps_lifetime() {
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
        .expect("initial session");

    let reset = tracker
        .observe(&HeadroomDashboardStats {
            output_reduction: None,
            session_requests: Some(2),
            session_estimated_savings_usd: Some(0.2),
            session_estimated_tokens_saved: Some(200),
            session_savings_pct: Some(18.0),
            session_actual_cost_usd: Some(0.9),
            session_total_tokens_sent: Some(900),
            savings_history: Vec::new(),
            ..Default::default()
        })
        .expect("reset snapshot");
    assert_eq!(reset.session_requests, 2);
    assert_eq!(reset.session_estimated_tokens_saved, 200);
    assert!((reset.session_estimated_savings_usd - 0.2).abs() < 1e-9);
    assert_eq!(reset.lifetime_requests, 12);
    assert_eq!(reset.lifetime_estimated_tokens_saved, 1_200);
    assert!((reset.lifetime_estimated_savings_usd - 1.2).abs() < 1e-9);
}

#[test]
fn first_observation_backfills_daily_history_from_headroom() {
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
            savings_history: vec![
                history_point_at(2026, 3, 20, 11, 0),
                history_point_at(2026, 3, 20, 12, 400),
                history_point_at(2026, 3, 21, 12, 1_000),
            ],
            ..Default::default()
        })
        .expect("snapshot");

    let daily = tracker.daily_savings();
    let expected_days = [
        Utc.with_ymd_and_hms(2026, 3, 20, 12, 0, 0)
            .single()
            .expect("day one")
            .with_timezone(&Local)
            .format("%Y-%m-%d")
            .to_string(),
        Utc.with_ymd_and_hms(2026, 3, 21, 12, 0, 0)
            .single()
            .expect("day two")
            .with_timezone(&Local)
            .format("%Y-%m-%d")
            .to_string(),
    ];
    assert_eq!(daily.len(), 2);
    assert_eq!(daily[0].date, expected_days[0]);
    assert_eq!(daily[0].estimated_tokens_saved, 400);
    assert_eq!(daily[0].total_tokens_sent, 1_200);
    assert_eq!(daily[1].date, expected_days[1]);
    assert_eq!(daily[1].estimated_tokens_saved, 600);
    assert_eq!(daily[1].total_tokens_sent, 1_800);
    assert!((daily[0].estimated_savings_usd + daily[1].estimated_savings_usd - 0.5).abs() < 1e-9);
    assert!((daily[0].actual_cost_usd - 0.12).abs() < 1e-9);
    assert!((daily[1].actual_cost_usd - 0.18).abs() < 1e-9);
}
