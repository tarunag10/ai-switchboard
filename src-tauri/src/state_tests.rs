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

#[path = "state_tests/part1.rs"]
mod part1;
#[path = "state_tests/part2.rs"]
mod part2;
#[path = "state_tests/part3.rs"]
mod part3;
#[path = "state_tests/part4.rs"]
mod part4;
#[path = "state_tests/part5.rs"]
mod part5;
#[path = "state_tests/part6.rs"]
mod part6;
