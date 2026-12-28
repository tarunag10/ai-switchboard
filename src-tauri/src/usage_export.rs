//! Content-free usage/savings ledger exports (CSV + JSON) built from the
//! normalized local analytics events. Confidence labels (`measured` /
//! `estimated` / `inferred` / `unavailable`) are preserved verbatim so exported
//! numbers never lose their evidence class.

use serde_json::Value;

use crate::analytics_models::NormalizedAnalyticsEventV1;

const CSV_HEADER: &str = "id,occurredAt,kind,label,confidence,inputTokens,outputTokens,savedTokens,avoidedTokens,requestCount,latencyMs,outcome,source";

pub(crate) fn csv_escape(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn enum_key<T: serde::Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(text)) => text,
        _ => "unknown".to_string(),
    }
}

pub(crate) fn export_events_json(events: &[NormalizedAnalyticsEventV1]) -> Result<String, String> {
    serde_json::to_string_pretty(events).map_err(|err| format!("serializing ledger: {err}"))
}

/// One CSV row per normalized analytics event, oldest first (caller sorts).
pub(crate) fn export_events_csv(events: &[NormalizedAnalyticsEventV1]) -> String {
    let mut out = String::from(CSV_HEADER);
    out.push('\n');
    for event in events {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            csv_escape(&event.id),
            event.occurred_at.to_rfc3339(),
            enum_key(&event.kind),
            csv_escape(&event.label),
            enum_key(&event.confidence),
            event.input_tokens,
            event.output_tokens,
            event.saved_tokens,
            event.avoided_tokens,
            event.request_count,
            event
                .latency_ms
                .map(|value| value.to_string())
                .unwrap_or_default(),
            event.outcome.as_deref().map(csv_escape).unwrap_or_default(),
            csv_escape(&event.source),
        ));
    }
    out
}

/// Load normalized analytics events from the local app data directory.
pub(crate) fn load_local_events() -> Result<Vec<NormalizedAnalyticsEventV1>, String> {
    crate::analytics_store::list_events(&crate::storage::app_data_dir())
        .map_err(|err| format!("loading usage analytics events: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn event(id: &str, label: &str) -> NormalizedAnalyticsEventV1 {
        NormalizedAnalyticsEventV1 {
            schema_version: 1,
            id: id.to_string(),
            occurred_at: Utc.with_ymd_and_hms(2026, 12, 28, 10, 0, 0).unwrap(),
            kind: crate::analytics_models::TokenXrayEventKindV1::Savings,
            label: label.to_string(),
            confidence: crate::analytics_models::AnalyticsEvidenceConfidence::Measured,
            input_tokens: 1200,
            output_tokens: 300,
            saved_tokens: 450,
            avoided_tokens: 0,
            request_count: 2,
            latency_ms: Some(250),
            outcome: Some("ok".to_string()),
            source: "headroom".to_string(),
        }
    }

    #[test]
    fn csv_export_has_header_escaped_fields_and_empty_optionals() {
        let mut second = event("evt-2", "saved, \"quoted\"\nline");
        second.latency_ms = None;
        second.outcome = None;
        let csv = export_events_csv(&[event("evt-1", "saved tokens"), second]);
        let mut lines = csv.lines();
        assert_eq!(lines.next(), Some(CSV_HEADER));
        assert_eq!(
            lines.next(),
            Some("evt-1,2026-12-28T10:00:00+00:00,savings,saved tokens,measured,1200,300,450,0,2,250,ok,headroom")
        );
        // The embedded newline means the escaped label spans physical lines; join them.
        let rest: String = lines.collect::<Vec<_>>().join("\n");
        assert!(rest.contains("evt-2,"));
        assert!(rest.contains("\"saved, \"\"quoted\"\"\nline\""));
        assert!(rest.ends_with(",headroom"));
    }

    #[test]
    fn json_export_round_trips_events() {
        let events = vec![event("evt-1", "one"), event("evt-2", "two")];
        let json = export_events_json(&events).expect("json");
        let decoded: Vec<NormalizedAnalyticsEventV1> =
            serde_json::from_str(&json).expect("round trip");
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded[0].id, "evt-1");
        assert_eq!(decoded[1].saved_tokens, 450);
    }

    #[test]
    fn empty_export_is_header_only_or_empty_array() {
        assert_eq!(export_events_csv(&[]), format!("{CSV_HEADER}\n"));
        assert_eq!(export_events_json(&[]).expect("json"), "[]");
    }
}
