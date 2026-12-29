use super::*;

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
    let profile: super::super::LaunchProfile =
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
    let profile = super::super::LaunchProfile {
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
    super::super::persist_launch_profile(&path, &profile);

    let bytes = std::fs::read(&path).expect("persisted");
    let round_tripped: super::super::LaunchProfile =
        serde_json::from_slice(&bytes).expect("re-parses");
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
