//! Request-log summaries and exports built on the bounded, content-free
//! transport observation recorder. This is a diagnostic surface only: it
//! never includes request/response bodies, prompts, headers, or secrets.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::transport_observations::{TransportObservation, TransportOutcome, TransportRoute};

/// Stable snake_case key for a transport route (used in summaries and exports).
pub(crate) fn route_key(route: TransportRoute) -> &'static str {
    match route {
        TransportRoute::Ingress => "ingress",
        TransportRoute::Headroom => "headroom",
        TransportRoute::DirectAnthropic => "direct_anthropic",
        TransportRoute::DirectOpenai => "direct_openai",
        TransportRoute::Cache => "cache",
    }
}

/// Stable snake_case key for a terminal transport outcome.
pub(crate) fn outcome_key(outcome: TransportOutcome) -> &'static str {
    match outcome {
        TransportOutcome::Success => "success",
        TransportOutcome::UpstreamHttpError => "upstream_http_error",
        TransportOutcome::ConnectFailure => "connect_failure",
        TransportOutcome::WriteFailure => "write_failure",
        TransportOutcome::ReadFailure => "read_failure",
        TransportOutcome::Timeout => "timeout",
        TransportOutcome::ClientDisconnect => "client_disconnect",
        TransportOutcome::LocalRejection => "local_rejection",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RequestLogSummary {
    pub total: usize,
    pub completed: usize,
    pub in_progress: usize,
    pub success: usize,
    pub failures: usize,
    /// `None` until at least one request has completed.
    pub success_rate_percent: Option<f64>,
    pub latency_p50_ms: Option<u128>,
    pub latency_p95_ms: Option<u128>,
    pub by_route: BTreeMap<String, usize>,
    pub by_outcome: BTreeMap<String, usize>,
}

/// Nearest-rank percentile over ascending-sorted durations.
fn percentile_ms(sorted: &[u128], percentile: u32) -> Option<u128> {
    if sorted.is_empty() {
        return None;
    }
    let count = sorted.len() as u128;
    let rank = ((percentile as u128 * count) + 99) / 100;
    let index = rank.saturating_sub(1).min(count - 1) as usize;
    Some(sorted[index])
}

pub(crate) fn summarize(observations: &[TransportObservation]) -> RequestLogSummary {
    let mut completed = 0usize;
    let mut success = 0usize;
    let mut failures = 0usize;
    let mut by_route: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_outcome: BTreeMap<String, usize> = BTreeMap::new();
    let mut durations: Vec<u128> = Vec::new();

    for observation in observations {
        *by_route
            .entry(route_key(observation.route).to_string())
            .or_insert(0) += 1;
        match (observation.completed_at_ms, observation.terminal_outcome) {
            (Some(completed_at), outcome) => {
                completed += 1;
                match outcome {
                    Some(TransportOutcome::Success) => success += 1,
                    Some(other) => {
                        failures += 1;
                        *by_outcome
                            .entry(outcome_key(other).to_string())
                            .or_insert(0) += 1;
                    }
                    None => {
                        // Completed timestamp without an outcome is classified as a failure
                        // rather than silently counted as a success.
                        failures += 1;
                        *by_outcome.entry("unknown".to_string()).or_insert(0) += 1;
                    }
                }
                durations.push(completed_at.saturating_sub(observation.started_at_ms));
            }
            (None, _) => {
                if let Some(outcome) = observation.terminal_outcome {
                    *by_outcome
                        .entry(outcome_key(outcome).to_string())
                        .or_insert(0) += 1;
                }
            }
        }
    }

    durations.sort_unstable();
    let success_rate_percent = if completed > 0 {
        Some((success as f64 / completed as f64) * 100.0)
    } else {
        None
    };
    if success > 0 {
        *by_outcome.entry("success".to_string()).or_insert(0) = success;
    }

    RequestLogSummary {
        total: observations.len(),
        completed,
        in_progress: observations.len().saturating_sub(completed),
        success,
        failures,
        success_rate_percent,
        latency_p50_ms: percentile_ms(&durations, 50),
        latency_p95_ms: percentile_ms(&durations, 95),
        by_route,
        by_outcome,
    }
}

fn csv_escape(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

const CSV_HEADER: &str =
    "eventId,startedAtMs,completedAtMs,durationMs,route,requestClass,streaming,statusCode,outcome";

/// One JSON object per line (JSON Lines). Field set mirrors `TransportObservation`.
pub(crate) fn export_jsonl(observations: &[TransportObservation]) -> String {
    let mut out = String::new();
    for observation in observations {
        if let Ok(line) = serde_json::to_string(observation) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// Content-free CSV export of transport observations, oldest first.
pub(crate) fn export_csv(observations: &[TransportObservation]) -> String {
    let mut out = String::from(CSV_HEADER);
    out.push('\n');
    for observation in observations {
        let duration = observation
            .completed_at_ms
            .map(|completed| {
                completed
                    .saturating_sub(observation.started_at_ms)
                    .to_string()
            })
            .unwrap_or_default();
        let completed_at = observation
            .completed_at_ms
            .map(|value| value.to_string())
            .unwrap_or_default();
        let status = observation
            .status_code
            .map(|value| value.to_string())
            .unwrap_or_default();
        let outcome = observation.terminal_outcome.map(outcome_key).unwrap_or("");
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            csv_escape(&observation.event_id),
            observation.started_at_ms,
            completed_at,
            duration,
            route_key(observation.route),
            csv_escape(&observation.request_class),
            observation.streaming,
            status,
            outcome
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observation(
        route: TransportRoute,
        class: &str,
        started_at_ms: u128,
        completed_at_ms: Option<u128>,
        status_code: Option<u16>,
        outcome: Option<TransportOutcome>,
    ) -> TransportObservation {
        TransportObservation {
            event_id: format!("evt-{started_at_ms}"),
            started_at_ms,
            completed_at_ms,
            route,
            request_class: class.to_string(),
            streaming: completed_at_ms.is_none(),
            status_code,
            terminal_outcome: outcome,
        }
    }

    #[test]
    fn empty_summary_reports_no_rate_or_latency() {
        let summary = summarize(&[]);
        assert_eq!(summary.total, 0);
        assert_eq!(summary.success_rate_percent, None);
        assert_eq!(summary.latency_p50_ms, None);
        assert!(summary.by_route.is_empty());
        assert_eq!(export_jsonl(&[]), "");
        assert_eq!(export_csv(&[]), format!("{CSV_HEADER}\n"));
    }

    #[test]
    fn mixed_summary_computes_counts_percentiles_and_route_buckets() {
        let observations = vec![
            observation(
                TransportRoute::Headroom,
                "/v1/messages",
                0,
                Some(100),
                Some(200),
                Some(TransportOutcome::Success),
            ),
            observation(
                TransportRoute::Headroom,
                "/v1/messages",
                100,
                Some(300),
                Some(200),
                Some(TransportOutcome::Success),
            ),
            observation(
                TransportRoute::DirectOpenai,
                "/v1/responses",
                200,
                Some(1200),
                Some(503),
                Some(TransportOutcome::UpstreamHttpError),
            ),
            observation(
                TransportRoute::Ingress,
                "/v1/unknown",
                300,
                None,
                None,
                None,
            ),
        ];
        let summary = summarize(&observations);
        assert_eq!(summary.total, 4);
        assert_eq!(summary.completed, 3);
        assert_eq!(summary.in_progress, 1);
        assert_eq!(summary.success, 2);
        assert_eq!(summary.failures, 1);
        assert_eq!(
            summary.success_rate_percent,
            Some((2.0_f64 / 3.0_f64) * 100.0)
        );
        // durations: 100, 200, 1000 -> p50 nearest rank = 200, p95 = 1000
        assert_eq!(summary.latency_p50_ms, Some(200));
        assert_eq!(summary.latency_p95_ms, Some(1000));
        assert_eq!(summary.by_route.get("headroom"), Some(&2));
        assert_eq!(summary.by_route.get("direct_openai"), Some(&1));
        assert_eq!(summary.by_route.get("ingress"), Some(&1));
        assert_eq!(summary.by_outcome.get("success"), Some(&2));
        assert_eq!(summary.by_outcome.get("upstream_http_error"), Some(&1));
    }

    #[test]
    fn completed_without_outcome_counts_as_failure_with_unknown_bucket() {
        let observations = vec![observation(
            TransportRoute::Cache,
            "cache",
            0,
            Some(5),
            None,
            None,
        )];
        let summary = summarize(&observations);
        assert_eq!(summary.success, 0);
        assert_eq!(summary.failures, 1);
        assert_eq!(summary.by_outcome.get("unknown"), Some(&1));
        assert_eq!(summary.success_rate_percent, Some(0.0));
    }

    #[test]
    fn csv_export_escapes_commas_and_quotes_and_fills_missing_fields() {
        let observations = vec![
            observation(
                TransportRoute::DirectAnthropic,
                "/v1/messages,\"quoted\"",
                1000,
                Some(1500),
                Some(200),
                Some(TransportOutcome::Success),
            ),
            observation(TransportRoute::Ingress, "pending", 2000, None, None, None),
        ];
        let csv = export_csv(&observations);
        let mut lines = csv.lines();
        assert_eq!(lines.next(), Some(CSV_HEADER));
        assert_eq!(
            lines.next(),
            Some("evt-1000,1000,1500,500,direct_anthropic,\"/v1/messages,\"\"quoted\"\"\",false,200,success")
        );
        assert_eq!(lines.next(), Some("evt-2000,2000,,,ingress,pending,true,,"));
    }

    #[test]
    fn jsonl_export_round_trips_each_observation() {
        let observations = vec![
            observation(
                TransportRoute::Headroom,
                "/v1/messages",
                10,
                Some(25),
                Some(200),
                Some(TransportOutcome::Success),
            ),
            observation(
                TransportRoute::DirectOpenai,
                "/v1/responses",
                30,
                Some(40),
                Some(429),
                Some(TransportOutcome::UpstreamHttpError),
            ),
        ];
        let jsonl = export_jsonl(&observations);
        let decoded: Vec<TransportObservation> = jsonl
            .lines()
            .map(|line| serde_json::from_str(line).expect("valid json line"))
            .collect();
        assert_eq!(decoded, observations);
    }
}
