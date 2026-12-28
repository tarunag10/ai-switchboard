//! Rolling 5-hour usage blocks (ccusage-style "billing blocks") computed from
//! the normalized local analytics events. Purely local: no provider plan API
//! is called, and when no plan limit is configured the snapshot reports token
//! usage without inventing a percentage.

use std::path::Path;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::analytics_models::NormalizedAnalyticsEventV1;
use crate::storage::config_file;

pub(crate) const BLOCK_WINDOW_HOURS: i64 = 5;
pub(crate) const DEFAULT_THRESHOLD_PERCENT: u8 = 80;
pub(crate) const RECENT_BLOCK_LIMIT: usize = 6;

fn default_threshold_percent() -> u8 {
    DEFAULT_THRESHOLD_PERCENT
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UsageAlertSettings {
    /// Optional plan token allowance used only to compute a local percentage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_limit_tokens: Option<u64>,
    #[serde(default = "default_threshold_percent")]
    pub threshold_percent: u8,
}

impl Default for UsageAlertSettings {
    fn default() -> Self {
        Self {
            plan_limit_tokens: None,
            threshold_percent: DEFAULT_THRESHOLD_PERCENT,
        }
    }
}

pub(crate) fn validate_settings(settings: &UsageAlertSettings) -> Result<(), String> {
    let mut errors: Vec<String> = Vec::new();
    if settings.threshold_percent == 0 || settings.threshold_percent > 100 {
        errors.push("thresholdPercent must be between 1 and 100".to_string());
    }
    if settings.plan_limit_tokens == Some(0) {
        errors.push("planLimitTokens must be greater than zero when set".to_string());
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

pub(crate) fn load_settings(base_dir: &Path) -> Result<UsageAlertSettings, String> {
    let path = config_file(base_dir, "usage-alerts.json");
    if !path.exists() {
        return Ok(UsageAlertSettings::default());
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|err| format!("reading {}: {err}", path.display()))?;
    let settings: UsageAlertSettings =
        serde_json::from_str(&raw).map_err(|err| format!("parsing {}: {err}", path.display()))?;
    validate_settings(&settings)?;
    Ok(settings)
}

pub(crate) fn save_settings(
    base_dir: &Path,
    settings: &UsageAlertSettings,
) -> Result<UsageAlertSettings, String> {
    validate_settings(settings)?;
    let path = config_file(base_dir, "usage-alerts.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("creating {}: {err}", parent.display()))?;
    }
    let serialized = serde_json::to_string_pretty(settings)
        .map_err(|err| format!("serializing usage alert settings: {err}"))?;
    std::fs::write(&path, serialized)
        .map_err(|err| format!("writing {}: {err}", path.display()))?;
    Ok(settings.clone())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UsageBlock {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub saved_tokens: u64,
    pub request_count: u64,
    pub event_count: u64,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UsageBlockSnapshot {
    pub generated_at: DateTime<Utc>,
    pub plan_limit_tokens: Option<u64>,
    pub threshold_percent: u8,
    pub percent_of_limit: Option<f64>,
    /// `usage_threshold_reached` when an active block crossed the configured
    /// threshold, otherwise `None`.
    pub alert: Option<String>,
    pub active: Option<UsageBlock>,
    pub recent_blocks: Vec<UsageBlock>,
}

/// Group events into rolling 5-hour blocks anchored at the first event of each
/// block, then report the active block (if `now` falls inside one) plus the
/// most recent blocks.
pub(crate) fn build_snapshot(
    events: &[NormalizedAnalyticsEventV1],
    now: DateTime<Utc>,
    settings: &UsageAlertSettings,
) -> UsageBlockSnapshot {
    let mut ordered: Vec<&NormalizedAnalyticsEventV1> = events.iter().collect();
    ordered.sort_by_key(|event| event.occurred_at);

    struct Accum {
        start: DateTime<Utc>,
        input_tokens: u64,
        output_tokens: u64,
        saved_tokens: u64,
        request_count: u64,
        event_count: u64,
    }
    let mut blocks: Vec<Accum> = Vec::new();
    for event in ordered {
        let window = Duration::hours(BLOCK_WINDOW_HOURS);
        let needs_new = match blocks.last() {
            None => true,
            Some(last) => event.occurred_at >= last.start + window,
        };
        if needs_new {
            blocks.push(Accum {
                start: event.occurred_at,
                input_tokens: 0,
                output_tokens: 0,
                saved_tokens: 0,
                request_count: 0,
                event_count: 0,
            });
        }
        let current = blocks.last_mut().expect("block exists");
        current.input_tokens = current.input_tokens.saturating_add(event.input_tokens);
        current.output_tokens = current.output_tokens.saturating_add(event.output_tokens);
        current.saved_tokens = current.saved_tokens.saturating_add(event.saved_tokens);
        current.request_count = current
            .request_count
            .saturating_add(event.request_count.max(1));
        current.event_count += 1;
    }

    let window = Duration::hours(BLOCK_WINDOW_HOURS);
    let mut built: Vec<UsageBlock> = Vec::with_capacity(blocks.len());
    for accum in blocks {
        let end = accum.start + window;
        let active = accum.start <= now && now < end;
        built.push(UsageBlock {
            start: accum.start,
            end,
            input_tokens: accum.input_tokens,
            output_tokens: accum.output_tokens,
            total_tokens: accum.input_tokens.saturating_add(accum.output_tokens),
            saved_tokens: accum.saved_tokens,
            request_count: accum.request_count,
            event_count: accum.event_count,
            active,
        });
    }
    let active = built.iter().find(|block| block.active).cloned();
    let percent_of_limit = match (active.as_ref(), settings.plan_limit_tokens) {
        (Some(block), Some(limit)) if limit > 0 => {
            Some((block.total_tokens as f64 / limit as f64) * 100.0)
        }
        _ => None,
    };
    let alert = match percent_of_limit {
        Some(percent) if percent >= f64::from(settings.threshold_percent) => {
            Some("usage_threshold_reached".to_string())
        }
        _ => None,
    };
    let skip = built.len().saturating_sub(RECENT_BLOCK_LIMIT);
    let recent_blocks = built.into_iter().skip(skip).collect();

    UsageBlockSnapshot {
        generated_at: now,
        plan_limit_tokens: settings.plan_limit_tokens,
        threshold_percent: settings.threshold_percent,
        percent_of_limit,
        alert,
        active,
        recent_blocks,
    }
}

pub(crate) fn snapshot_from_local_events(now: DateTime<Utc>) -> Result<UsageBlockSnapshot, String> {
    let events = crate::usage_export::load_local_events()?;
    let settings = load_settings(&crate::storage::app_data_dir())?;
    Ok(build_snapshot(&events, now, &settings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics_models::{AnalyticsEvidenceConfidence, TokenXrayEventKindV1};

    fn at(offset_hours: i64, offset_minutes: i64) -> DateTime<Utc> {
        chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 28, 0, 0, 0).unwrap()
            + Duration::hours(offset_hours)
            + Duration::minutes(offset_minutes)
    }

    fn event(
        id: &str,
        when: DateTime<Utc>,
        input: u64,
        output: u64,
        requests: u64,
    ) -> NormalizedAnalyticsEventV1 {
        NormalizedAnalyticsEventV1 {
            schema_version: 1,
            id: id.to_string(),
            occurred_at: when,
            kind: TokenXrayEventKindV1::Usage,
            label: "usage".to_string(),
            confidence: AnalyticsEvidenceConfidence::Estimated,
            input_tokens: input,
            output_tokens: output,
            saved_tokens: 0,
            avoided_tokens: 0,
            request_count: requests,
            latency_ms: None,
            outcome: None,
            source: "test".to_string(),
        }
    }

    #[test]
    fn groups_events_into_five_hour_blocks_and_marks_active_block() {
        let events = vec![
            event("e1", at(1, 0), 100, 50, 1),
            event("e2", at(2, 0), 200, 100, 2),
            // 6h after block start -> new block
            event("e3", at(7, 0), 400, 100, 1),
            event("e4", at(8, 0), 300, 50, 0),
        ];
        let now = at(9, 0); // inside second block (starts 07:00, ends 12:00)
        let snapshot = build_snapshot(&events, now, &UsageAlertSettings::default());
        assert_eq!(snapshot.recent_blocks.len(), 2);
        let first = &snapshot.recent_blocks[0];
        assert_eq!(first.total_tokens, 450);
        assert_eq!(first.request_count, 3);
        assert_eq!(first.event_count, 2);
        assert!(!first.active);
        let second = &snapshot.recent_blocks[1];
        assert_eq!(second.total_tokens, 850);
        assert_eq!(second.request_count, 2); // max(0,1) + max(1,1)
        assert!(second.active);
        let active = snapshot.active.expect("active block");
        assert_eq!(active.start, at(7, 0));
        assert_eq!(active.end, at(12, 0));
        assert_eq!(snapshot.percent_of_limit, None);
        assert_eq!(snapshot.alert, None);
    }

    #[test]
    fn no_events_means_no_active_block_and_only_limits_are_reported() {
        let settings = UsageAlertSettings {
            plan_limit_tokens: Some(10_000),
            threshold_percent: 80,
        };
        let snapshot = build_snapshot(&[], at(3, 0), &settings);
        assert!(snapshot.active.is_none());
        assert!(snapshot.recent_blocks.is_empty());
        assert_eq!(snapshot.percent_of_limit, None);
        assert_eq!(snapshot.plan_limit_tokens, Some(10_000));
        assert_eq!(snapshot.alert, None);
    }

    #[test]
    fn computes_percent_and_alert_against_plan_limit() {
        let events = vec![event("e1", at(10, 0), 800, 100, 1)];
        let now = at(11, 0);
        let under = build_snapshot(
            &events,
            now,
            &UsageAlertSettings {
                plan_limit_tokens: Some(10_000),
                threshold_percent: 80,
            },
        );
        assert_eq!(under.percent_of_limit, Some(9.0));
        assert_eq!(under.alert, None);

        let over = build_snapshot(
            &events,
            now,
            &UsageAlertSettings {
                plan_limit_tokens: Some(1_000),
                threshold_percent: 80,
            },
        );
        assert_eq!(over.percent_of_limit, Some(90.0));
        assert_eq!(over.alert.as_deref(), Some("usage_threshold_reached"));
    }

    #[test]
    fn recent_blocks_are_capped_at_the_limit() {
        let mut events = Vec::new();
        for index in 0..(RECENT_BLOCK_LIMIT as i64 + 3) {
            events.push(event(&format!("e{index}"), at(index * 6, 0), 10, 10, 1));
        }
        // now falls inside the last block (starts at +48h, ends at +53h).
        let snapshot = build_snapshot(&events, at(50, 0), &UsageAlertSettings::default());
        assert_eq!(snapshot.recent_blocks.len(), RECENT_BLOCK_LIMIT);
        assert!(snapshot.active.is_some());
        let active = snapshot.active.expect("active");
        assert_eq!(active.start, at(48, 0));
    }

    #[test]
    fn settings_validation_and_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            load_settings(dir.path()).expect("default"),
            UsageAlertSettings::default()
        );
        let settings = UsageAlertSettings {
            plan_limit_tokens: Some(50_000),
            threshold_percent: 75,
        };
        save_settings(dir.path(), &settings).expect("save");
        assert_eq!(load_settings(dir.path()).expect("load"), settings);

        let invalid = UsageAlertSettings {
            plan_limit_tokens: Some(0),
            threshold_percent: 0,
        };
        let error = save_settings(dir.path(), &invalid).expect_err("invalid");
        assert!(error.contains("thresholdPercent"));
        assert!(error.contains("planLimitTokens"));
    }
}
