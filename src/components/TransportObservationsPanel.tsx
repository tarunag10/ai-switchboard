import { ArrowClockwise, Copy, Pulse } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import {
  exportRequestLog,
  loadRequestLogSummary,
  loadTransportObservations,
  type RequestLogSummary,
  type TransportObservation,
} from "../lib/transportObservations";

function label(value: string): string {
  return value
    .split("_")
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join(" ");
}

function duration(observation: TransportObservation): string {
  if (observation.completedAtMs === null) return "In progress";
  const elapsed = Math.max(0, observation.completedAtMs - observation.startedAtMs);
  return `${elapsed} ms`;
}

function outcomeClass(outcome: TransportObservation["terminalOutcome"]): string {
  if (outcome === "success") return "success";
  if (outcome === null) return "pending";
  return "failure";
}

function summaryLine(summary: RequestLogSummary): string {
  const parts = [
    `${summary.total} recorded`,
    `${summary.completed} completed`,
    `${summary.failures} failed`,
  ];
  if (summary.successRatePercent !== null) parts.push(`${Math.round(summary.successRatePercent)}% success`);
  if (summary.latencyP50Ms !== null) parts.push(`p50 ${summary.latencyP50Ms} ms`);
  if (summary.latencyP95Ms !== null) parts.push(`p95 ${summary.latencyP95Ms} ms`);
  return parts.join(" · ");
}

const REFRESH_INTERVAL_MS = 5_000;

export function TransportObservationsPanel() {
  const [observations, setObservations] = useState<TransportObservation[]>([]);
  const [summary, setSummary] = useState<RequestLogSummary | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [exportStatus, setExportStatus] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);
  const refreshInFlight = useRef(false);

  async function refresh(background = false) {
    if (refreshInFlight.current) return;
    refreshInFlight.current = true;
    if (!background) setLoading(true);
    setError(null);
    try {
      const [nextObservations, nextSummary] = await Promise.all([
        loadTransportObservations(),
        loadRequestLogSummary(),
      ]);
      setObservations(nextObservations);
      setSummary(nextSummary);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Transport telemetry is unavailable.");
    } finally {
      refreshInFlight.current = false;
      if (!background) setLoading(false);
    }
  }

  async function copyExport(format: "json" | "csv") {
    if (exporting) return;
    setExporting(true);
    setExportStatus(null);
    try {
      const text = await exportRequestLog(format);
      if (!navigator.clipboard?.writeText) {
        throw new Error("Clipboard is unavailable in this environment.");
      }
      await navigator.clipboard.writeText(text);
      setExportStatus(`Copied ${format.toUpperCase()} export to clipboard.`);
    } catch (reason) {
      setExportStatus(reason instanceof Error ? reason.message : "Request log export failed.");
    } finally {
      setExporting(false);
    }
  }

  useEffect(() => {
    void refresh();
    const interval = window.setInterval(() => void refresh(true), REFRESH_INTERVAL_MS);
    return () => window.clearInterval(interval);
  }, []);

  return (
    <section className="optimize-minimal transport-observations" aria-labelledby="transport-observations-title">
      <div className="optimize-card__head">
        <div className="optimize-card__title-row">
          <span className="optimize-card__title-icon" aria-hidden="true">
            <Pulse weight="duotone" />
          </span>
          <div>
            <h2 id="transport-observations-title">Transport observations</h2>
            <p className="optimize-minimal__meta">
              Content-free local route and outcome telemetry; request bodies and secrets are not retained.
            </p>
          </div>
        </div>
        <div className="transport-observations__actions">
          <button
            className="secondary-button secondary-button--small"
            type="button"
            onClick={() => void copyExport("json")}
            disabled={exporting}
          >
            <Copy weight="bold" size={12} aria-hidden="true" />
            Copy JSON
          </button>
          <button
            className="secondary-button secondary-button--small"
            type="button"
            onClick={() => void copyExport("csv")}
            disabled={exporting}
          >
            <Copy weight="bold" size={12} aria-hidden="true" />
            Copy CSV
          </button>
          <button
            className="secondary-button secondary-button--small"
            type="button"
            onClick={() => void refresh()}
            disabled={loading}
          >
            <ArrowClockwise weight="bold" size={12} aria-hidden="true" />
            {loading ? "Refreshing" : "Refresh"}
          </button>
        </div>
      </div>

      {error ? <p className="install-progress__error" role="alert">{error}</p> : null}
      {!error && observations.length === 0 ? (
        <p className="loading-copy">{loading ? "Loading transport telemetry…" : "No transport observations yet."}</p>
      ) : null}
      {observations.length > 0 ? (
        <>
          {summary ? (
            <p className="optimize-minimal__meta" role="status">
              {summaryLine(summary)}
            </p>
          ) : null}
          {exportStatus ? (
            <p className="optimize-minimal__meta" role="note">
              {exportStatus}
            </p>
          ) : null}
          <ul className="transport-observations__list">
            {observations.slice(-8).reverse().map((observation) => (
              <li className="transport-observations__item" key={observation.eventId}>
                <div>
                  <strong>{label(observation.route)}</strong>
                  <span>{label(observation.requestClass)} · {observation.streaming ? "Streaming" : "Unary"}</span>
                </div>
                <div className={`transport-observations__outcome transport-observations__outcome--${outcomeClass(observation.terminalOutcome)}`}>
                  <span>{observation.terminalOutcome ? label(observation.terminalOutcome) : "In progress"}</span>
                  <small>{duration(observation)}{observation.statusCode ? ` · HTTP ${observation.statusCode}` : ""}</small>
                </div>
              </li>
            ))}
          </ul>
        </>
      ) : null}
    </section>
  );
}
