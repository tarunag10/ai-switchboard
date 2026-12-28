use std::fs;
use std::path::PathBuf;

use chrono::{Datelike, Local, TimeZone, Timelike, Utc};

use crate::storage::{config_file, ensure_data_dirs, telemetry_file};

use crate::models::{
    ActivityEvent, DailySavingsPoint, HourlySavingsPoint, RuntimeUpgradeFailure,
    SavingsAttributionConfidence, SavingsAttributionSource, UpgradeFailurePhase,
};
use crate::runtime_boot_validation::boot_validation_stalled;

use super::{
    lifetime_token_milestones_crossed, log_mtime_advanced, merge_daily_savings,
    merge_hourly_savings, parse_headroom_stats_from_json, parse_headroom_stats_history_from_json,
    AppState, BootValidationOutcome, ClaudeProjectScan, DailySavingsBucket, HeadroomDashboardStats,
    HeadroomSavingsHistoryPoint, PersistedSavingsState, SavingsObservation, SavingsTracker,
};

#[test]
fn boot_validation_stalled_within_grace_window_is_never_stalled() {
    use std::time::Duration;
    let grace = Duration::from_secs(60);
    let silence = Duration::from_secs(90);
    // Inside grace, ignore activity_age entirely.
    assert!(!boot_validation_stalled(
        Duration::from_secs(30),
        Duration::from_secs(120),
        grace,
        silence,
    ));
    // Boundary: elapsed == grace is NOT past grace (strict >).
    assert!(!boot_validation_stalled(
        Duration::from_secs(60),
        Duration::from_secs(120),
        grace,
        silence,
    ));
}

#[test]
fn boot_validation_stalled_past_grace_with_recent_activity_is_not_stalled() {
    use std::time::Duration;
    let grace = Duration::from_secs(60);
    let silence = Duration::from_secs(90);
    // Past grace but log/HF moved within the silence window.
    assert!(!boot_validation_stalled(
        Duration::from_secs(120),
        Duration::from_secs(30),
        grace,
        silence,
    ));
    // Boundary: activity_age == silence is NOT past silence.
    assert!(!boot_validation_stalled(
        Duration::from_secs(120),
        Duration::from_secs(90),
        grace,
        silence,
    ));
}

#[test]
fn boot_validation_stalled_past_grace_and_silence_fires() {
    use std::time::Duration;
    let grace = Duration::from_secs(60);
    let silence = Duration::from_secs(90);
    // Past grace, activity stale → stalled.
    assert!(boot_validation_stalled(
        Duration::from_secs(120),
        Duration::from_secs(91),
        grace,
        silence,
    ));
    // Reproduces the original Sentry trace shape (with old 45s
    // silence): 64.7s elapsed, ~50s of silence past mtime → stall.
    assert!(boot_validation_stalled(
        Duration::from_secs(64),
        Duration::from_secs(50),
        Duration::from_secs(60),
        Duration::from_secs(45),
    ));
    // Same trace with the new 90s silence and (no) HF growth signal:
    // would still stall, but only after another 40s. Without HF
    // growth refreshing activity_age, this is the worst-case bound.
    assert!(!boot_validation_stalled(
        Duration::from_secs(64),
        Duration::from_secs(50),
        Duration::from_secs(60),
        Duration::from_secs(90),
    ));
}

#[test]
fn boot_validation_outcome_labels_are_stable() {
    // These labels become Sentry tags and analytics dimensions —
    // changing them silently invalidates dashboards.
    assert_eq!(BootValidationOutcome::Reachable.label(), "reachable");
    assert_eq!(
        BootValidationOutcome::ProcessExited.label(),
        "process_exited"
    );
    assert_eq!(BootValidationOutcome::Stalled.label(), "stalled");
    assert_eq!(BootValidationOutcome::TimedOut.label(), "timed_out");
    assert_eq!(BootValidationOutcome::NotStarted.label(), "not_started");
    assert!(BootValidationOutcome::Reachable.is_ok());
    assert!(!BootValidationOutcome::NotStarted.is_ok());
}

#[test]
fn log_mtime_advanced_detects_first_observation_and_new_writes() {
    use std::time::{Duration, SystemTime};
    let t1 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let t2 = t1 + Duration::from_secs(1);

    // First time we see a log file.
    assert!(log_mtime_advanced(None, Some(t1)));
    // Newer write after a previous observation.
    assert!(log_mtime_advanced(Some(t1), Some(t2)));
    // No change.
    assert!(!log_mtime_advanced(Some(t1), Some(t1)));
    // Log "vanished" (shouldn't happen on a healthy boot, but the
    // function must not declare activity in that case).
    assert!(!log_mtime_advanced(Some(t1), None));
    // Both None — pre-first-write state, no activity.
    assert!(!log_mtime_advanced(None, None));
}

#[test]
fn launch_profile_missing_new_fields_deserialize_as_none() {
    // Legacy profile JSON from before we added last_launched_app_version
    // and last_runtime_upgrade_failure. Must still parse.
    let legacy = br#"{
        "launch_count": 3,
        "launch_experience": "resume",
        "lifetime_requests": 0,
        "lifetime_estimated_savings_usd": 0.0,
        "lifetime_estimated_tokens_saved": 0
    }"#;
    let profile: super::LaunchProfile =
        serde_json::from_slice(legacy).expect("legacy profile parses");
    assert!(profile.last_launched_app_version.is_none());
    assert!(profile.last_runtime_upgrade_failure.is_none());
    assert!(!profile.setup_wizard_complete);
    // Legacy profiles predate terms gating: default to 0 so the gate
    // re-prompts once REQUIRED_TERMS_VERSION > 0.
    assert_eq!(profile.accepted_terms_version, 0);
}

#[test]
fn persist_launch_profile_round_trips_new_fields() {
    let id = uuid::Uuid::new_v4();
    let path = std::env::temp_dir().join(format!("headroom-launch-profile-test-{}.json", id));
    let profile = super::LaunchProfile {
        launch_count: 1,
        launch_experience: crate::models::LaunchExperience::Resume,
        lifetime_requests: 0,
        lifetime_estimated_savings_usd: 0.0,
        lifetime_estimated_tokens_saved: 0,
        setup_wizard_complete: true,
        last_launched_app_version: Some("0.2.50".into()),
        last_runtime_upgrade_failure: Some(crate::models::RuntimeUpgradeFailure {
            app_version: "0.2.50".into(),
            target_headroom_version: "0.8.2".into(),
            fallback_headroom_version: Some("0.6.5".into()),
            failure_phase: crate::models::UpgradeFailurePhase::BootValidation,
            attempts: 2,
            first_attempt_at: Utc::now(),
            last_attempt_at: Utc::now(),
            error_message: "timed out".into(),
            error_hint: Some("Reverted to 0.6.5".into()),
            rollback_restored: true,
        }),
        accepted_terms_version: 3,
    };
    super::persist_launch_profile(&path, &profile);

    let bytes = std::fs::read(&path).expect("persisted");
    let round_tripped: super::LaunchProfile = serde_json::from_slice(&bytes).expect("re-parses");
    assert_eq!(
        round_tripped.last_launched_app_version.as_deref(),
        Some("0.2.50")
    );
    let failure = round_tripped
        .last_runtime_upgrade_failure
        .expect("failure present");
    assert_eq!(failure.attempts, 2);
    assert_eq!(failure.target_headroom_version, "0.8.2");
    assert_eq!(
        failure.failure_phase,
        crate::models::UpgradeFailurePhase::BootValidation
    );
    assert_eq!(round_tripped.accepted_terms_version, 3);
    let _ = std::fs::remove_file(&path);
}

fn make_tracker() -> SavingsTracker {
    let id = uuid::Uuid::new_v4();
    let records_path = std::env::temp_dir().join(format!("headroom-savings-test-{}.jsonl", id));
    let attribution_events_path =
        std::env::temp_dir().join(format!("headroom-savings-attribution-{}.jsonl", id));
    let state_path = std::env::temp_dir().join(format!("headroom-savings-state-{}.json", id));
    SavingsTracker {
        records_path,
        attribution_events_path,
        state_path,
        session_requests: 0,
        session_estimated_savings_usd: 0.0,
        session_estimated_tokens_saved: 0,
        session_savings_pct: 0.0,
        lifetime_requests: 0,
        lifetime_estimated_savings_usd: 0.0,
        lifetime_estimated_tokens_saved: 0,
        last_observation: None,
        last_rtk_observation: None,
        display_session_baseline: None,
        session_savings_history: Vec::new(),
        session_hourly_buckets: std::collections::BTreeMap::new(),
        daily_savings: std::collections::BTreeMap::new(),
        hourly_savings: std::collections::BTreeMap::new(),
        pending_lifetime_token_milestones: Vec::new(),
        pending_lifetime_usd_milestones: Vec::new(),
        last_written_at: None,
    }
}

fn history_point_at(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    total_tokens_saved: u64,
) -> HeadroomSavingsHistoryPoint {
    HeadroomSavingsHistoryPoint {
        timestamp: Utc
            .with_ymd_and_hms(year, month, day, hour, 0, 0)
            .single()
            .expect("valid timestamp"),
        total_tokens_saved,
    }
}

fn temp_test_dir(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()))
}

fn write_headroom_receipt(base_dir: &PathBuf, version: &str, requirements_lock_sha256: &str) {
    let runtime = crate::tool_manager::ManagedRuntime::bootstrap_root(base_dir);
    fs::create_dir_all(&runtime.tools_dir).expect("create tools dir");
    fs::write(
        runtime.tools_dir.join("headroom.json"),
        format!(
            r#"{{
                "version":"{}",
                "artifact":{{"requirementsLockSha256":"{}"}}
            }}"#,
            version, requirements_lock_sha256
        ),
    )
    .expect("write receipt");
}

#[test]
fn observe_activity_separates_fresh_from_recent_across_calls() {
    use crate::models::TransformationFeedEvent;
    let base_dir = temp_test_dir("headroom-activity-observation");
    let state = AppState::new_in(base_dir.clone()).expect("app state");

    let transformation = TransformationFeedEvent {
        request_id: Some("r1".into()),
        timestamp: Some("2026-04-22T10:00:00Z".into()),
        provider: Some("anthropic".into()),
        model: Some("claude-opus-4-7".into()),
        input_tokens_original: Some(10_000),
        input_tokens_optimized: Some(2_000),
        tokens_saved: Some(8_000),
        savings_percent: Some(80.0),
        transforms_applied: vec!["kompress".into()],
        workspace: Some("/Users/u/Code/demo".into()),
        turn_id: None,
        request_messages: None,
        compressed_messages: None,
    };

    let first = state.observe_activity_from_transformations(&[transformation.clone()]);
    assert!(
        !first.fresh.is_empty(),
        "first observation should emit fresh events"
    );
    // First compression that beats the zero baseline emits a Daily+AllTime
    // Record.
    assert!(
        first
            .fresh
            .iter()
            .any(|e| matches!(e, ActivityEvent::Record(_))),
        "first record should fire"
    );
    // Snapshot after the first observation has the record slot populated.
    let first_snapshot = state.activity_feed_snapshot();
    assert!(first_snapshot.record.is_some());
    assert!(first_snapshot.transformation.is_some());

    let second = state.observe_activity_from_transformations(&[transformation]);
    assert!(
        second.fresh.is_empty(),
        "second observation of same transformation should emit no fresh events"
    );
    // Snapshot still carries the slots across the no-op second call.
    let second_snapshot = state.activity_feed_snapshot();
    assert!(second_snapshot.record.is_some());
    assert!(second_snapshot.transformation.is_some());

    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

#[test]
fn dashboard_includes_managed_tools() {
    let base_dir = temp_test_dir("headroom-app-state");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    let dashboard = state.dashboard();

    assert!(dashboard.tools.iter().any(|tool| tool.id == "headroom"));
    assert!(dashboard.tools.iter().any(|tool| tool.id == "rtk"));
    assert!(dashboard
        .insights
        .iter()
        .any(|insight| !insight.title.is_empty()));

    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

#[test]
fn proxy_bypass_initialises_to_false() {
    let base_dir = temp_test_dir("headroom-bypass-init");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    assert!(
        !state
            .proxy_bypass
            .load(std::sync::atomic::Ordering::Acquire),
        "fresh AppState must default to bypass=off so the intercept routes through the Python proxy"
    );
    fs::remove_dir_all(base_dir).expect("remove temp dir");
}

fn pricing_status_with_optimization(allowed: bool) -> crate::models::HeadroomPricingStatus {
    use crate::models::{
        ClaudeAccountProfile, ClaudeAuthMethod, ClaudePlanTier, HeadroomPricingStatus,
    };
    let now = chrono::Utc::now();
    HeadroomPricingStatus {
        authenticated: true,
        local_grace_started_at: now,
        local_grace_ends_at: now,
        local_grace_active: false,
        account_sync_error: None,
        needs_authentication: false,
        optimization_allowed: allowed,
        should_nudge: false,
        nudge_level: 0,
        gate_reason: None,
        gate_message: String::new(),
        nudge_threshold_percent: None,
        effective_nudge_thresholds_percent: None,
        disable_threshold_percent: None,
        effective_disable_threshold_percent: None,
        recommended_subscription_tier: None,
        tier_mismatch: None,
        claude: ClaudeAccountProfile {
            auth_method: ClaudeAuthMethod::Unknown,
            email: None,
            display_name: None,
            account_uuid: None,
            organization_uuid: None,
            billing_type: None,
            account_created_at: None,
            subscription_created_at: None,
            has_extra_usage_enabled: false,
            plan_tier: ClaudePlanTier::Unknown,
            plan_detection_source: None,
            organization_type: None,
            rate_limit_tier: None,
            weekly_utilization_pct: None,
            five_hour_utilization_pct: None,
            extra_usage_monthly_limit: None,
            profile_fetch_error: None,
        },
        codex: None,
        account: None,
        launch_discount_active: false,
        active_percent_off: 0,
        pricing_cohorts: Vec::new(),
    }
}

#[test]
fn apply_pricing_gate_status_flips_bypass_on_for_gated_status() {
    let base_dir = temp_test_dir("headroom-bypass-on");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    assert!(!state
        .proxy_bypass
        .load(std::sync::atomic::Ordering::Acquire));

    // Debounce: first gated reading just bumps the streak.
    state.apply_pricing_gate_status(&pricing_status_with_optimization(false));
    assert!(
        !state
            .proxy_bypass
            .load(std::sync::atomic::Ordering::Acquire),
        "first gated reading must not flip bypass yet"
    );

    // Second consecutive gated reading crosses the debounce threshold.
    state.apply_pricing_gate_status(&pricing_status_with_optimization(false));
    assert!(
        state
            .proxy_bypass
            .load(std::sync::atomic::Ordering::Acquire),
        "second consecutive gated reading must flip bypass=true"
    );
    fs::remove_dir_all(base_dir).ok();
}

fn codex_usage_with_optimization(allowed: bool) -> crate::models::CodexUsage {
    crate::models::CodexUsage {
        limit_name: None,
        primary: None,
        secondary: None,
        credits_balance: None,
        credits_unlimited: false,
        optimization_allowed: allowed,
        should_nudge: false,
        nudge_level: 0,
        gate_reason: None,
        recommended_subscription_tier: None,
        weekly_used_percent: None,
        gate_message: String::new(),
    }
}

#[test]
fn apply_codex_gate_flips_codex_bypass_without_stopping_backend() {
    let base_dir = temp_test_dir("headroom-codex-bypass");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    assert!(!state
        .codex_bypass
        .load(std::sync::atomic::Ordering::Acquire));
    assert!(
        !state
            .proxy_bypass
            .load(std::sync::atomic::Ordering::Acquire),
        "Claude bypass must stay untouched by the Codex gate"
    );

    // Debounce: first gated reading just bumps the streak.
    state.apply_codex_pricing_gate_status(Some(&codex_usage_with_optimization(false)));
    assert!(!state
        .codex_bypass
        .load(std::sync::atomic::Ordering::Acquire));

    // Second consecutive gated reading crosses the debounce threshold.
    state.apply_codex_pricing_gate_status(Some(&codex_usage_with_optimization(false)));
    assert!(state
        .codex_bypass
        .load(std::sync::atomic::Ordering::Acquire));
    // Crucially the Claude-wide bypass never flipped, so Claude stays optimized.
    assert!(!state
        .proxy_bypass
        .load(std::sync::atomic::Ordering::Acquire));

    // An ungated reading clears the Codex bypass again.
    state.apply_codex_pricing_gate_status(Some(&codex_usage_with_optimization(true)));
    assert!(!state
        .codex_bypass
        .load(std::sync::atomic::Ordering::Acquire));

    fs::remove_dir_all(base_dir).ok();
}

#[test]
fn apply_codex_gate_ignores_absent_usage() {
    let base_dir = temp_test_dir("headroom-codex-bypass-none");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    // Flip it on first.
    state.apply_codex_pricing_gate_status(Some(&codex_usage_with_optimization(false)));
    state.apply_codex_pricing_gate_status(Some(&codex_usage_with_optimization(false)));
    assert!(state
        .codex_bypass
        .load(std::sync::atomic::Ordering::Acquire));
    // A poll with no Codex signal must leave the gate as-is, not clear it.
    state.apply_codex_pricing_gate_status(None);
    assert!(state
        .codex_bypass
        .load(std::sync::atomic::Ordering::Acquire));
    fs::remove_dir_all(base_dir).ok();
}

#[test]
fn apply_pricing_gate_status_resets_streak_on_ungated_reading() {
    let base_dir = temp_test_dir("headroom-bypass-debounce-reset");
    let state = AppState::new_in(base_dir.clone()).expect("app state");

    // One gated reading bumps the streak to 1.
    state.apply_pricing_gate_status(&pricing_status_with_optimization(false));
    assert!(!state
        .proxy_bypass
        .load(std::sync::atomic::Ordering::Acquire));

    // Ungated reading resets the streak — a single-poll spike clears.
    state.apply_pricing_gate_status(&pricing_status_with_optimization(true));

    // Now another gated reading is the first of a new window, not the
    // second of the old one. Bypass must still be off.
    state.apply_pricing_gate_status(&pricing_status_with_optimization(false));
    assert!(
        !state
            .proxy_bypass
            .load(std::sync::atomic::Ordering::Acquire),
        "an intervening ungated reading must reset the debounce streak"
    );
    fs::remove_dir_all(base_dir).ok();
}

#[test]
fn apply_pricing_gate_status_clears_bypass_for_ungated_status() {
    let base_dir = temp_test_dir("headroom-bypass-off");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    // Pre-set the flag, simulating that the gate fired earlier.
    state
        .proxy_bypass
        .store(true, std::sync::atomic::Ordering::Release);

    state.apply_pricing_gate_status(&pricing_status_with_optimization(true));

    assert!(
        !state
            .proxy_bypass
            .load(std::sync::atomic::Ordering::Acquire),
        "ungated status must clear bypass — this is the upgrade-recovery path"
    );
    fs::remove_dir_all(base_dir).ok();
}

#[test]
fn apply_pricing_gate_status_is_idempotent_when_state_already_matches() {
    let base_dir = temp_test_dir("headroom-bypass-noop");
    let state = AppState::new_in(base_dir.clone()).expect("app state");

    // Already off + ungated status → still off (no transition triggered).
    state.apply_pricing_gate_status(&pricing_status_with_optimization(true));
    assert!(!state
        .proxy_bypass
        .load(std::sync::atomic::Ordering::Acquire));

    // Two consecutive gated readings cross the debounce threshold and flip.
    state.apply_pricing_gate_status(&pricing_status_with_optimization(false));
    state.apply_pricing_gate_status(&pricing_status_with_optimization(false));
    assert!(state
        .proxy_bypass
        .load(std::sync::atomic::Ordering::Acquire));

    // Already on + gated status → still on.
    state.apply_pricing_gate_status(&pricing_status_with_optimization(false));
    assert!(state
        .proxy_bypass
        .load(std::sync::atomic::Ordering::Acquire));

    fs::remove_dir_all(base_dir).ok();
}

#[test]
fn last_known_good_plan_returns_none_on_fresh_install() {
    let base_dir = temp_test_dir("headroom-last-known-good-fresh");
    let state = AppState::new_in(base_dir.clone()).expect("app state");
    assert!(state.last_known_good_plan_tier().is_none());
    fs::remove_dir_all(base_dir).ok();
}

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
        Some(super::RuntimeMaintenancePlan::RequirementsRepair)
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
        Some(super::RuntimeMaintenancePlan::Upgrade(release)) => {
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

    for _ in 0..super::MAX_UPGRADE_AUTO_RETRIES {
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
    let expected_first_hour = super::local_hour_key(
        Utc.with_ymd_and_hms(y1, m1, d1, h1, 0, 0)
            .single()
            .expect("valid timestamp")
            .with_timezone(&Local),
    );
    let expected_second_hour = super::local_hour_key(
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

fn daily(date: &str, tokens: u64, usd: f64) -> DailySavingsPoint {
    DailySavingsPoint {
        date: date.to_string(),
        estimated_tokens_saved: tokens,
        estimated_savings_usd: usd,
        actual_cost_usd: 0.0,
        total_tokens_sent: 0,
    }
}

fn hourly(hour: &str, tokens: u64) -> HourlySavingsPoint {
    HourlySavingsPoint {
        hour: hour.to_string(),
        estimated_tokens_saved: tokens,
        estimated_savings_usd: 0.0,
        actual_cost_usd: 0.0,
        total_tokens_sent: 0,
        by_provider: Vec::new(),
    }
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

#[test]
fn tracker_observe_called_updates_hourly_savings_even_with_history_present() {
    // Regression: tracker.observe() must be called regardless of whether native
    // history is available, so that hourly buckets stay current.
    let today = chrono::Local::now();
    let hp = |hour: u32, total: u64| -> HeadroomSavingsHistoryPoint {
        history_point_at(today.year(), today.month(), today.day(), hour, total)
    };
    let mut tracker = make_tracker();

    // First observation: 1_000 tokens saved, history shows 0→1_000 across hours 9→10.
    tracker.observe(&HeadroomDashboardStats {
        output_reduction: None,
        session_requests: Some(1),
        session_estimated_savings_usd: Some(1.0),
        session_estimated_tokens_saved: Some(1_000),
        session_savings_pct: Some(30.0),
        session_actual_cost_usd: Some(0.5),
        session_total_tokens_sent: Some(3_000),
        savings_history: vec![hp(9, 0), hp(10, 1_000)],
        ..Default::default()
    });
    let total_first: u64 = tracker
        .hourly_savings()
        .iter()
        .map(|p| p.estimated_tokens_saved)
        .sum();

    // Second observation: 3_000 tokens saved, history adds hour 11.
    tracker.observe(&HeadroomDashboardStats {
        output_reduction: None,
        session_requests: Some(3),
        session_estimated_savings_usd: Some(3.0),
        session_estimated_tokens_saved: Some(3_000),
        session_savings_pct: Some(30.0),
        session_actual_cost_usd: Some(1.5),
        session_total_tokens_sent: Some(9_000),
        savings_history: vec![hp(9, 0), hp(10, 1_000), hp(11, 3_000)],
        ..Default::default()
    });
    let total_second: u64 = tracker
        .hourly_savings()
        .iter()
        .map(|p| p.estimated_tokens_saved)
        .sum();

    assert!(
        total_second > total_first,
        "hourly savings should grow with each observe call: first={total_first} second={total_second}"
    );
}

#[test]
fn repo_memory_mcp_supervision_distinguishes_stale_active_state() {
    let current_pid = 42;
    let healthy_service = crate::models::RepoMemoryMcpServiceStatus {
        managed_by_app: true,
        read_only: true,
        transport: "stdio".to_string(),
        command: "node repo-intelligence.mjs --mcp-serve".to_string(),
        descriptor_path: "/tmp/repo-memory.json".to_string(),
        descriptor_present: true,
        script_path: "/tmp/repo-intelligence.mjs".to_string(),
        script_present: true,
        node_available: true,
        healthy: true,
        issues: Vec::new(),
    };
    let active = super::repo_memory_mcp::RepoMemoryMcpSessionState {
        active: true,
        last_started_at: None,
        last_checked_at: None,
        supervision_status: None,
        supervisor_pid: None,
        ..Default::default()
    };
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &active,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "active"
    );
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &active,
            Some(false),
            current_pid,
            Some(&healthy_service)
        ),
        "stale_config"
    );
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &active,
            None,
            current_pid,
            Some(&healthy_service)
        ),
        "unknown_active"
    );

    let broken_service = crate::models::RepoMemoryMcpServiceStatus {
        script_present: false,
        healthy: false,
        issues: vec!["script_missing".to_string()],
        ..healthy_service.clone()
    };
    assert!(!super::repo_memory_mcp::repo_memory_mcp_service_healthy(
        Some(&broken_service)
    ));
    assert_eq!(broken_service.issues, vec!["script_missing"]);
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &active,
            Some(true),
            current_pid,
            Some(&broken_service)
        ),
        "service_unhealthy"
    );

    let verified_this_process = super::repo_memory_mcp::RepoMemoryMcpSessionState {
        active: true,
        last_started_at: None,
        last_checked_at: None,
        supervision_status: Some("verified_active".to_string()),
        supervisor_pid: Some(current_pid),
        ..Default::default()
    };
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &verified_this_process,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "verified_active"
    );

    let relaunch_pending = super::repo_memory_mcp::RepoMemoryMcpSessionState {
        relaunch_survival_status: Some("pending".into()),
        ..verified_this_process.clone()
    };
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &relaunch_pending,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "relaunch_pending"
    );

    let relaunch_failed = super::repo_memory_mcp::RepoMemoryMcpSessionState {
        relaunch_survival_status: Some("failed".into()),
        active: false,
        ..verified_this_process.clone()
    };
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &relaunch_failed,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "relaunch_failed"
    );

    let stale_health = super::repo_memory_mcp::RepoMemoryMcpSessionState {
        last_checked_at: Some(
            Utc::now()
                - chrono::Duration::seconds(
                    super::repo_memory_mcp::REPO_MEMORY_MCP_STALE_AFTER_SECS + 1,
                ),
        ),
        ..verified_this_process.clone()
    };
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &stale_health,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "stale_health"
    );

    let verified_previous_process = super::repo_memory_mcp::RepoMemoryMcpSessionState {
        active: true,
        last_started_at: None,
        last_checked_at: None,
        supervision_status: Some("verified_active".to_string()),
        supervisor_pid: Some(current_pid + 1),
        ..Default::default()
    };
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &verified_previous_process,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "restart_required"
    );

    let stopped = super::repo_memory_mcp::RepoMemoryMcpSessionState::default();
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &stopped,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "configured"
    );
    assert_eq!(
        super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &stopped,
            Some(false),
            current_pid,
            Some(&healthy_service)
        ),
        "needs_attention"
    );
}

#[test]
fn repo_memory_mcp_supervision_due_requires_current_active_verified_session() {
    let current_pid = 42;
    let now = Utc
        .with_ymd_and_hms(2026, 6, 30, 10, 0, 0)
        .single()
        .unwrap();
    let stale_check = Some(
        now - chrono::Duration::seconds(
            super::repo_memory_mcp::REPO_MEMORY_MCP_SUPERVISION_INTERVAL_SECS + 1,
        ),
    );
    let fresh_check = Some(now - chrono::Duration::seconds(60));
    let active = super::repo_memory_mcp::RepoMemoryMcpSessionState {
        active: true,
        last_started_at: Some(now - chrono::Duration::minutes(30)),
        last_checked_at: stale_check,
        supervision_status: Some("verified_active".to_string()),
        supervisor_pid: Some(current_pid),
        ..Default::default()
    };

    assert!(super::repo_memory_mcp::repo_memory_mcp_supervision_due(
        &active,
        Some(true),
        current_pid,
        now
    ));

    let fresh = super::repo_memory_mcp::RepoMemoryMcpSessionState {
        last_checked_at: fresh_check,
        ..active.clone()
    };
    assert!(!super::repo_memory_mcp::repo_memory_mcp_supervision_due(
        &fresh,
        Some(true),
        current_pid,
        now
    ));

    let previous_process = super::repo_memory_mcp::RepoMemoryMcpSessionState {
        supervisor_pid: Some(current_pid + 1),
        ..active.clone()
    };
    assert!(super::repo_memory_mcp::repo_memory_mcp_supervision_due(
        &previous_process,
        Some(true),
        current_pid,
        now
    ));

    let not_configured = super::repo_memory_mcp::RepoMemoryMcpSessionState { ..active.clone() };
    assert!(!super::repo_memory_mcp::repo_memory_mcp_supervision_due(
        &not_configured,
        Some(false),
        current_pid,
        now
    ));
}

#[test]
fn headroom_stats_snapshot_records_measured_attribution() {
    let mut tracker = make_tracker();
    let stats = HeadroomDashboardStats {
        session_requests: Some(4),
        session_estimated_savings_usd: Some(0.0),
        session_estimated_tokens_saved: Some(2_500),
        session_savings_pct: Some(25.0),
        session_actual_cost_usd: Some(0.0),
        session_total_tokens_sent: Some(7_500),
        savings_history: Vec::new(),
        output_reduction: None,
        ..Default::default()
    };

    super::maybe_append_measured_headroom_attribution(&mut tracker, &stats)
        .expect("record measured event");
    let events = tracker.attribution_events();
    let event = events.last().expect("measured event");

    assert_eq!(event.source, SavingsAttributionSource::HeadroomEngine);
    assert_eq!(event.confidence, SavingsAttributionConfidence::Measured);
    assert_eq!(event.delta_tokens_saved, 2_500);
    assert_eq!(event.total_tokens_sent, 7_500);
    assert_eq!(event.request_delta, 4);
    assert!(event
        .evidence
        .join(" ")
        .contains("10000 before to 7500 after"));
}

#[test]
fn headroom_stats_snapshot_skips_measured_attribution_without_real_counts() {
    let mut tracker = make_tracker();
    let stats = HeadroomDashboardStats {
        session_requests: Some(0),
        session_estimated_savings_usd: Some(0.0),
        session_estimated_tokens_saved: Some(2_500),
        session_savings_pct: Some(25.0),
        session_actual_cost_usd: Some(0.0),
        session_total_tokens_sent: Some(7_500),
        savings_history: Vec::new(),
        output_reduction: None,
        ..Default::default()
    };

    super::maybe_append_measured_headroom_attribution(&mut tracker, &stats)
        .expect("skip measured event");
    assert!(tracker.attribution_events().is_empty());
}
