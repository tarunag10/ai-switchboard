//! Tauri commands for the OSS-inspired feature pack:
//! request-log exports, provider presets/failover planning, MCP registry,
//! skills/prompts inventory, usage blocks, and savings-ledger exports.

use chrono::Utc;

use crate::provider_failover::{self, FailoverPlan, ProviderFailoverPolicy};
use crate::provider_presets::{self, ProviderPreset};
use crate::request_log::RequestLogSummary;
use crate::usage_blocks::{self, UsageAlertSettings, UsageBlockSnapshot};
use crate::{mcp_registry, skills_inventory, storage, transport_observations, usage_export};

#[tauri::command]
pub fn get_request_log_summary() -> RequestLogSummary {
    crate::request_log::summarize(&transport_observations::global().snapshot())
}

/// Format is one of `json`, `jsonl`, or `csv`. Content-free by construction.
#[tauri::command]
pub fn export_request_log(format: String) -> Result<String, String> {
    let observations = transport_observations::global().snapshot();
    match format.to_ascii_lowercase().as_str() {
        "json" => serde_json::to_string_pretty(&observations)
            .map_err(|err| format!("serializing request log: {err}")),
        "jsonl" => Ok(crate::request_log::export_jsonl(&observations)),
        "csv" => Ok(crate::request_log::export_csv(&observations)),
        other => Err(format!(
            "unsupported request log format '{other}' (expected json, jsonl, or csv)"
        )),
    }
}

#[tauri::command]
pub fn get_provider_presets() -> Vec<ProviderPreset> {
    provider_presets::builtin_provider_presets()
}

#[tauri::command]
pub fn get_provider_failover_policy() -> Result<ProviderFailoverPolicy, String> {
    provider_failover::load_policy(&storage::app_data_dir())
}

#[tauri::command]
pub fn save_provider_failover_policy(
    policy: ProviderFailoverPolicy,
) -> Result<ProviderFailoverPolicy, String> {
    provider_failover::save_policy(&storage::app_data_dir(), &policy)
}

#[tauri::command]
pub fn preview_provider_failover_plan(
    attempt_index: u8,
    status: Option<u16>,
    transport_failed: bool,
    credential_pool: Option<Vec<String>>,
) -> Result<FailoverPlan, String> {
    let policy = provider_failover::load_policy(&storage::app_data_dir())?;
    Ok(provider_failover::plan_next_target(
        &policy,
        attempt_index,
        status,
        transport_failed,
        &credential_pool.unwrap_or_default(),
    ))
}

#[tauri::command]
pub fn get_mcp_registry_snapshot() -> mcp_registry::McpRegistrySnapshot {
    mcp_registry::build_snapshot(&crate::client_paths::home_dir())
}

#[tauri::command]
pub fn get_skills_prompts_inventory() -> skills_inventory::SkillsInventorySnapshot {
    skills_inventory::build_snapshot(&crate::client_paths::home_dir())
}

#[tauri::command]
pub fn get_usage_block_snapshot() -> Result<UsageBlockSnapshot, String> {
    usage_blocks::snapshot_from_local_events(Utc::now())
}

#[tauri::command]
pub fn get_usage_alert_settings() -> Result<UsageAlertSettings, String> {
    usage_blocks::load_settings(&storage::app_data_dir())
}

#[tauri::command]
pub fn save_usage_alert_settings(
    settings: UsageAlertSettings,
) -> Result<UsageAlertSettings, String> {
    usage_blocks::save_settings(&storage::app_data_dir(), &settings)
}

/// Format is `json` or `csv`. Preserves confidence labels verbatim.
#[tauri::command]
pub fn export_savings_ledger(format: String) -> Result<String, String> {
    let events = usage_export::load_local_events()?;
    match format.to_ascii_lowercase().as_str() {
        "json" => usage_export::export_events_json(&events),
        "csv" => Ok(usage_export::export_events_csv(&events)),
        other => Err(format!(
            "unsupported savings ledger format '{other}' (expected json or csv)"
        )),
    }
}
