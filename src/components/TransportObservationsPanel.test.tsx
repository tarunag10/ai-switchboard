import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TransportObservationsPanel } from "./TransportObservationsPanel";

const { load, summary, exportLog } = vi.hoisted(() => ({
  load: vi.fn(),
  summary: vi.fn(),
  exportLog: vi.fn(),
}));

vi.mock("../lib/transportObservations", () => ({
  loadTransportObservations: load,
  loadRequestLogSummary: summary,
  exportRequestLog: exportLog,
}));

function summaryPayload(overrides: Record<string, unknown> = {}) {
  return {
    total: 1,
    completed: 1,
    inProgress: 0,
    success: 1,
    failures: 0,
    successRatePercent: 100,
    latencyP50Ms: 80,
    latencyP95Ms: 80,
    byRoute: { headroom: 1 },
    byOutcome: { success: 1 },
    ...overrides,
  };
}

const observation = {
  eventId: "event-1",
  startedAtMs: 100,
  completedAtMs: 180,
  route: "headroom",
  requestClass: "/v1/responses",
  streaming: true,
  statusCode: 200,
  terminalOutcome: "success",
};

describe("TransportObservationsPanel", () => {
  beforeEach(() => {
    load.mockReset();
    summary.mockReset();
    exportLog.mockReset();
  });

  afterEach(() => {
    vi.useRealTimers();
    Reflect.deleteProperty(navigator, "clipboard");
  });

  it("shows bounded redacted route telemetry with the backend summary", async () => {
    load.mockResolvedValue([observation]);
    summary.mockResolvedValue(summaryPayload({ successRatePercent: 66.6, latencyP50Ms: 120, latencyP95Ms: 900 }));

    render(<TransportObservationsPanel />);

    expect(await screen.findByText("Headroom")).toBeInTheDocument();
    expect(screen.getByText("Success")).toBeInTheDocument();
    expect(screen.getByText("80 ms · HTTP 200")).toBeInTheDocument();
    expect(screen.getByText(/Content-free local route/)).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent(
      "1 recorded · 1 completed · 0 failed · 67% success · p50 120 ms · p95 900 ms",
    );
  });

  it("omits rate and latency segments when the summary has no completed requests", async () => {
    load.mockResolvedValue([
      {
        eventId: "event-pending",
        startedAtMs: 100,
        completedAtMs: null,
        route: "ingress",
        requestClass: "pending",
        streaming: true,
        statusCode: null,
        terminalOutcome: null,
      },
    ]);
    summary.mockResolvedValue(
      summaryPayload({
        total: 1,
        completed: 0,
        inProgress: 1,
        success: 0,
        failures: 0,
        successRatePercent: null,
        latencyP50Ms: null,
        latencyP95Ms: null,
      }),
    );

    render(<TransportObservationsPanel />);

    expect(await screen.findByText("Ingress")).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("1 recorded · 0 completed · 0 failed");
    expect(screen.getByRole("status")).not.toHaveTextContent("% success");
    expect(screen.getAllByText("In progress").length).toBeGreaterThan(0);
  });

  it("refreshes and surfaces loader failures", async () => {
    load.mockRejectedValueOnce(new Error("backend unavailable"));
    summary.mockRejectedValueOnce(new Error("backend unavailable"));
    render(<TransportObservationsPanel />);

    expect(await screen.findByRole("alert")).toHaveTextContent("backend unavailable");
    load.mockResolvedValueOnce([]);
    summary.mockResolvedValueOnce(
      summaryPayload({
        total: 0,
        completed: 0,
        success: 0,
        successRatePercent: null,
        latencyP50Ms: null,
        latencyP95Ms: null,
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => expect(load).toHaveBeenCalledTimes(2));
    expect(await screen.findByText("No transport observations yet.")).toBeInTheDocument();
  });

  it("refreshes live observations without requiring a manual click", async () => {
    vi.useFakeTimers();
    load.mockResolvedValueOnce([]).mockResolvedValueOnce([
      {
        eventId: "event-2",
        startedAtMs: 200,
        completedAtMs: 240,
        route: "cache",
        requestClass: "/v1/responses",
        streaming: false,
        statusCode: 200,
        terminalOutcome: "success",
      },
    ]);
    summary
      .mockResolvedValueOnce(
        summaryPayload({
          total: 0,
          completed: 0,
          success: 0,
          failures: 0,
          successRatePercent: null,
          latencyP50Ms: null,
          latencyP95Ms: null,
        }),
      )
      .mockResolvedValueOnce(summaryPayload({ total: 1, completed: 1, success: 1 }));

    render(<TransportObservationsPanel />);
    await act(async () => {
      await Promise.resolve();
    });
    expect(screen.getByText("No transport observations yet.")).toBeInTheDocument();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
      await Promise.resolve();
    });

    expect(screen.getByText("Cache")).toBeInTheDocument();
    expect(load).toHaveBeenCalledTimes(2);
    expect(summary).toHaveBeenCalledTimes(2);
  });

  it("copies JSON and CSV request log exports to the clipboard", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    load.mockResolvedValue([observation]);
    summary.mockResolvedValue(summaryPayload());
    exportLog.mockResolvedValueOnce('[{"eventId":"event-1"}]').mockResolvedValueOnce("eventId\n");

    render(<TransportObservationsPanel />);
    await screen.findByText("Headroom");

    fireEvent.click(screen.getByRole("button", { name: "Copy JSON" }));
    expect(await screen.findByText("Copied JSON export to clipboard.")).toBeInTheDocument();
    expect(exportLog).toHaveBeenCalledWith("json");
    expect(writeText).toHaveBeenCalledWith('[{"eventId":"event-1"}]');

    fireEvent.click(screen.getByRole("button", { name: "Copy CSV" }));
    expect(await screen.findByText("Copied CSV export to clipboard.")).toBeInTheDocument();
    expect(exportLog).toHaveBeenCalledWith("csv");
    expect(writeText).toHaveBeenCalledWith("eventId\n");
  });

  it("reports export failures and unavailable clipboard", async () => {
    load.mockResolvedValue([observation]);
    summary.mockResolvedValue(summaryPayload());

    render(<TransportObservationsPanel />);
    await screen.findByText("Headroom");

    fireEvent.click(screen.getByRole("button", { name: "Copy JSON" }));
    expect(await screen.findByText("Clipboard is unavailable in this environment.")).toBeInTheDocument();

    exportLog.mockRejectedValueOnce(new Error("export failed"));
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: vi.fn().mockResolvedValue(undefined) },
      configurable: true,
    });
    fireEvent.click(screen.getByRole("button", { name: "Copy CSV" }));
    expect(await screen.findByText("export failed")).toBeInTheDocument();

    exportLog.mockRejectedValueOnce("boom");
    fireEvent.click(screen.getByRole("button", { name: "Copy JSON" }));
    expect(await screen.findByText("Request log export failed.")).toBeInTheDocument();
  });
});
