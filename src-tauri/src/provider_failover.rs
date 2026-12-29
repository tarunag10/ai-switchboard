//! Provider failover policy + credential-pool planning (inspired by
//! claude-code-router / LiteLLM fallback chains).
//!
//! Scope is intentionally **planning and policy only** (ADR-0007 observe-only
//! routing): Switchboard stores an ordered failover chain, validates it, and
//! answers "what should be tried next after this failure?" without rewriting
//! live provider traffic. Credential pools are referenced by keychain account
//! labels — secret values are never read or exported here.

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::storage::config_file;

pub(crate) const FAILOVER_POLICY_SCHEMA_VERSION: u8 = 1;
const MAX_CHAIN_LENGTH: usize = 8;
const MAX_NAME_LENGTH: usize = 128;

fn default_retry_statuses() -> Vec<u16> {
    vec![429, 500, 502, 503, 504]
}

fn default_schema_version() -> u8 {
    FAILOVER_POLICY_SCHEMA_VERSION
}

fn default_max_attempts() -> u8 {
    3
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FailoverTarget {
    pub provider: String,
    pub model: String,
    /// Keychain account *label* for this provider's credential (never the value).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_account: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderFailoverPolicy {
    #[serde(default = "default_schema_version")]
    pub schema_version: u8,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub chain: Vec<FailoverTarget>,
    #[serde(default = "default_retry_statuses")]
    pub retry_on_statuses: Vec<u16>,
    #[serde(default = "default_max_attempts")]
    pub max_attempts: u8,
}

impl Default for ProviderFailoverPolicy {
    fn default() -> Self {
        Self {
            schema_version: FAILOVER_POLICY_SCHEMA_VERSION,
            enabled: true,
            chain: Vec::new(),
            retry_on_statuses: default_retry_statuses(),
            max_attempts: default_max_attempts(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FailoverPlan {
    /// The attempt number that produced this plan (0 = first request).
    pub attempt_index: u8,
    pub retryable: bool,
    pub exhausted: bool,
    pub target: Option<FailoverTarget>,
    pub resolved_credential_account: Option<String>,
    pub reason: String,
}

fn validate_name(label: &str, value: &str, errors: &mut Vec<String>) {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        errors.push(format!("{label} must not be empty"));
    } else if trimmed.chars().count() > MAX_NAME_LENGTH {
        errors.push(format!("{label} exceeds {MAX_NAME_LENGTH} characters"));
    } else if trimmed.chars().any(char::is_control) {
        errors.push(format!("{label} must not contain control characters"));
    }
}

pub(crate) fn validate_policy(policy: &ProviderFailoverPolicy) -> Result<(), String> {
    let mut errors = Vec::new();
    if policy.schema_version != FAILOVER_POLICY_SCHEMA_VERSION {
        errors.push(format!(
            "schemaVersion must be {FAILOVER_POLICY_SCHEMA_VERSION}"
        ));
    }
    if policy.chain.len() > MAX_CHAIN_LENGTH {
        errors.push(format!(
            "chain must contain at most {MAX_CHAIN_LENGTH} targets"
        ));
    }
    if policy.max_attempts == 0 || policy.max_attempts as usize > MAX_CHAIN_LENGTH {
        errors.push(format!(
            "maxAttempts must be between 1 and {MAX_CHAIN_LENGTH}"
        ));
    }
    if policy.retry_on_statuses.len() > 16 {
        errors.push("retryOnStatuses must contain at most 16 entries".to_string());
    }
    for status in &policy.retry_on_statuses {
        if !(100..=599).contains(status) {
            errors.push(format!("retry status {status} is outside 100-599"));
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for (index, target) in policy.chain.iter().enumerate() {
        validate_name("provider", &target.provider, &mut errors);
        validate_name("model", &target.model, &mut errors);
        if let Some(account) = &target.credential_account {
            validate_name("credentialAccount", account, &mut errors);
        }
        let key = format!(
            "{}::{}",
            target.provider.trim().to_ascii_lowercase(),
            target.model.trim().to_ascii_lowercase()
        );
        if !seen.insert(key) {
            errors.push(format!(
                "chain target {index} duplicates provider/model {}",
                target.provider
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

pub(crate) fn load_policy(base_dir: &Path) -> Result<ProviderFailoverPolicy, String> {
    let path = config_file(base_dir, "provider-failover.json");
    if !path.exists() {
        return Ok(ProviderFailoverPolicy::default());
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|err| format!("reading {}: {err}", path.display()))?;
    let policy: ProviderFailoverPolicy =
        serde_json::from_str(&raw).map_err(|err| format!("parsing {}: {err}", path.display()))?;
    validate_policy(&policy)?;
    Ok(policy)
}

pub(crate) fn save_policy(
    base_dir: &Path,
    policy: &ProviderFailoverPolicy,
) -> Result<ProviderFailoverPolicy, String> {
    validate_policy(policy)?;
    let mut normalized = policy.clone();
    normalized.schema_version = FAILOVER_POLICY_SCHEMA_VERSION;
    normalized.max_attempts = normalized.max_attempts.min(MAX_CHAIN_LENGTH as u8).max(1);
    if normalized.retry_on_statuses.is_empty() {
        normalized.retry_on_statuses = default_retry_statuses();
    }
    let path = config_file(base_dir, "provider-failover.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("creating {}: {err}", parent.display()))?;
    }
    let serialized = serde_json::to_string_pretty(&normalized)
        .map_err(|err| format!("serializing failover policy: {err}"))?;
    std::fs::write(&path, serialized)
        .map_err(|err| format!("writing {}: {err}", path.display()))?;
    Ok(normalized)
}

/// Ordered credential-pool rotation: attempt 0 uses the first account label,
/// attempt N rotates through the pool and wraps around.
pub(crate) fn next_credential_label(accounts: &[String], attempt_index: u8) -> Option<String> {
    if accounts.is_empty() {
        return None;
    }
    let index = attempt_index as usize % accounts.len();
    Some(accounts[index].clone())
}

/// Decide the next failover target after a failed (or successful) attempt.
///
/// * `attempt_index` is the number of attempts already made (0 = the primary
///   request just failed).
/// * `status` is the upstream HTTP status, when one was received.
/// * `transport_failed` covers connect/timeout/read failures with no status.
pub(crate) fn plan_next_target(
    policy: &ProviderFailoverPolicy,
    attempt_index: u8,
    status: Option<u16>,
    transport_failed: bool,
    credential_pool: &[String],
) -> FailoverPlan {
    if !policy.enabled {
        return FailoverPlan {
            attempt_index,
            retryable: false,
            exhausted: true,
            target: None,
            resolved_credential_account: None,
            reason: "failover policy is disabled".to_string(),
        };
    }
    let status_retryable = status
        .map(|code| policy.retry_on_statuses.contains(&code))
        .unwrap_or(false);
    if !status_retryable && !transport_failed {
        return FailoverPlan {
            attempt_index,
            retryable: false,
            exhausted: true,
            target: None,
            resolved_credential_account: None,
            reason: match status {
                Some(code) => format!("status {code} is not in retryOnStatuses"),
                None => "failure is not retryable".to_string(),
            },
        };
    }
    if attempt_index >= policy.max_attempts {
        return FailoverPlan {
            attempt_index,
            retryable: true,
            exhausted: true,
            target: None,
            resolved_credential_account: None,
            reason: format!("maxAttempts ({}) reached", policy.max_attempts),
        };
    }
    let Some(target) = policy.chain.get(attempt_index as usize).cloned() else {
        return FailoverPlan {
            attempt_index,
            retryable: true,
            exhausted: true,
            target: None,
            resolved_credential_account: None,
            reason: "failover chain is exhausted".to_string(),
        };
    };
    let resolved_credential_account = match &target.credential_account {
        Some(account) => Some(account.clone()),
        None => next_credential_label(credential_pool, attempt_index),
    };
    FailoverPlan {
        attempt_index,
        retryable: true,
        exhausted: false,
        target: Some(target),
        resolved_credential_account,
        reason: format!("retryable failure; trying chain target {}", attempt_index),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(provider: &str, model: &str) -> FailoverTarget {
        FailoverTarget {
            provider: provider.to_string(),
            model: model.to_string(),
            credential_account: None,
        }
    }

    fn policy_with_chain() -> ProviderFailoverPolicy {
        ProviderFailoverPolicy {
            chain: vec![
                target("openrouter", "anthropic/claude-sonnet-4.5"),
                target("deepseek", "deepseek-chat"),
            ],
            max_attempts: 3,
            ..Default::default()
        }
    }

    #[test]
    fn default_policy_is_valid_and_retry_statuses_cover_rate_limits_and_5xx() {
        let policy = ProviderFailoverPolicy::default();
        validate_policy(&policy).expect("default policy valid");
        for status in [429, 500, 502, 503, 504] {
            assert!(policy.retry_on_statuses.contains(&status));
        }
    }

    #[test]
    fn validation_rejects_empty_duplicate_and_out_of_range_entries() {
        let mut policy = policy_with_chain();
        policy
            .chain
            .push(target("OpenRouter", "Anthropic/Claude-Sonnet-4.5"));
        policy.max_attempts = 0;
        policy.retry_on_statuses = vec![42, 429];
        policy.chain.push(target("  ", "blank-provider-model"));
        let error = validate_policy(&policy).expect_err("invalid policy");
        assert!(error.contains("maxAttempts"));
        assert!(error.contains("outside 100-599"));
        assert!(error.contains("must not be empty"));
        assert!(error.contains("duplicates"));
    }

    #[test]
    fn save_then_load_round_trips_and_missing_file_returns_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let loaded = load_policy(dir.path()).expect("default load");
        assert_eq!(loaded, ProviderFailoverPolicy::default());
        assert!(loaded.chain.is_empty());

        let policy = policy_with_chain();
        let saved = save_policy(dir.path(), &policy).expect("save");
        assert_eq!(saved, policy);
        let loaded = load_policy(dir.path()).expect("reload");
        assert_eq!(loaded.chain.len(), 2);
        assert_eq!(loaded.chain[0].provider, "openrouter");
    }

    #[test]
    fn load_rejects_corrupt_or_invalid_policy_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = config_file(dir.path(), "provider-failover.json");
        std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
        std::fs::write(&path, "{ not json").expect("write");
        assert!(load_policy(dir.path()).is_err());

        std::fs::write(&path, r#"{"schemaVersion":9}"#).expect("write");
        let error = load_policy(dir.path()).expect_err("invalid schema");
        assert!(error.contains("schemaVersion"));
    }

    #[test]
    fn planning_selects_chain_targets_rotates_credentials_and_stops_at_limits() {
        let mut policy = policy_with_chain();
        policy.chain[0].credential_account = Some("openrouter-key-1".to_string());
        let pool = vec!["pool-a".to_string(), "pool-b".to_string()];

        // 429 -> first chain target with its explicit account label
        let first = plan_next_target(&policy, 0, Some(429), false, &pool);
        assert!(first.retryable && !first.exhausted);
        assert_eq!(
            first.target.as_ref().map(|t| t.provider.as_str()),
            Some("openrouter")
        );
        assert_eq!(
            first.resolved_credential_account.as_deref(),
            Some("openrouter-key-1")
        );

        // 503 again -> second chain target, pool rotates to pool-b (attempt 1)
        let second = plan_next_target(&policy, 1, Some(503), false, &pool);
        assert_eq!(
            second.target.as_ref().map(|t| t.provider.as_str()),
            Some("deepseek")
        );
        assert_eq!(
            second.resolved_credential_account.as_deref(),
            Some("pool-b")
        );

        // chain only has 2 entries -> attempt 2 exhausted
        let exhausted = plan_next_target(&policy, 2, Some(503), false, &pool);
        assert!(exhausted.exhausted && exhausted.target.is_none());
        assert!(exhausted.reason.contains("exhausted"));

        // non-retryable status
        let denied = plan_next_target(&policy, 0, Some(401), false, &pool);
        assert!(!denied.retryable && denied.exhausted);
        assert!(denied.reason.contains("401"));

        // transport failures retry without a status
        let transport = plan_next_target(&policy, 0, None, true, &pool);
        assert!(transport.retryable && !transport.exhausted);
    }

    #[test]
    fn disabled_policy_and_max_attempts_short_circuit() {
        let mut policy = policy_with_chain();
        policy.enabled = false;
        let disabled = plan_next_target(&policy, 0, Some(503), false, &[]);
        assert!(disabled.exhausted);
        assert!(disabled.reason.contains("disabled"));

        let mut limited = policy_with_chain();
        limited.max_attempts = 1;
        let capped = plan_next_target(&limited, 1, Some(503), false, &[]);
        assert!(capped.exhausted);
        assert!(capped.reason.contains("maxAttempts"));
    }

    #[test]
    fn credential_rotation_wraps_and_handles_empty_pool() {
        let pool = vec!["a".to_string(), "b".to_string()];
        assert_eq!(next_credential_label(&pool, 0).as_deref(), Some("a"));
        assert_eq!(next_credential_label(&pool, 1).as_deref(), Some("b"));
        assert_eq!(next_credential_label(&pool, 2).as_deref(), Some("a"));
        assert_eq!(next_credential_label(&[], 0), None);
    }
}
