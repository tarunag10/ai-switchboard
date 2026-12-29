import { invoke } from "@tauri-apps/api/core";

export type TransportRoute = "ingress" | "headroom" | "direct_anthropic" | "direct_openai" | "cache";
export type TransportOutcome =
  | "success"
  | "upstream_http_error"
  | "connect_failure"
  | "write_failure"
  | "read_failure"
  | "timeout"
  | "client_disconnect"
  | "local_rejection";

export interface TransportObservation {
  eventId: string;
  startedAtMs: number;
  completedAtMs: number | null;
  route: TransportRoute;
  requestClass: string;
  streaming: boolean;
  statusCode: number | null;
  terminalOutcome: TransportOutcome | null;
}

export interface RequestLogSummary {
  total: number;
  completed: number;
  inProgress: number;
  success: number;
  failures: number;
  successRatePercent: number | null;
  latencyP50Ms: number | null;
  latencyP95Ms: number | null;
  byRoute: Record<string, number>;
  byOutcome: Record<string, number>;
}

export type RequestLogExportFormat = "json" | "jsonl" | "csv";

export async function loadTransportObservations(): Promise<TransportObservation[]> {
  return invoke<TransportObservation[]>("get_transport_observations");
}

export async function loadRequestLogSummary(): Promise<RequestLogSummary> {
  return invoke<RequestLogSummary>("get_request_log_summary");
}

export async function exportRequestLog(format: RequestLogExportFormat): Promise<string> {
  return invoke<string>("export_request_log", { format });
}
