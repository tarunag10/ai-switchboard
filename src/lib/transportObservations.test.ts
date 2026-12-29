import { describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  exportRequestLog,
  loadRequestLogSummary,
  loadTransportObservations,
} from "./transportObservations";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

describe("transport observations", () => {
  it("loads the read-only bounded diagnostic command", async () => {
    vi.mocked(invoke).mockResolvedValueOnce([]);
    await expect(loadTransportObservations()).resolves.toEqual([]);
    expect(invoke).toHaveBeenCalledWith("get_transport_observations");
  });

  it("loads the request-log summary from the backend", async () => {
    const summary = {
      total: 2,
      completed: 2,
      inProgress: 0,
      success: 1,
      failures: 1,
      successRatePercent: 50,
      latencyP50Ms: 120,
      latencyP95Ms: 400,
      byRoute: { headroom: 2 },
      byOutcome: { success: 1, timeout: 1 },
    };
    vi.mocked(invoke).mockResolvedValueOnce(summary);
    await expect(loadRequestLogSummary()).resolves.toEqual(summary);
    expect(invoke).toHaveBeenCalledWith("get_request_log_summary");
  });

  it("exports the request log in the requested format", async () => {
    vi.mocked(invoke).mockResolvedValueOnce("eventId\n");
    await expect(exportRequestLog("csv")).resolves.toBe("eventId\n");
    expect(invoke).toHaveBeenCalledWith("export_request_log", { format: "csv" });
  });
});
