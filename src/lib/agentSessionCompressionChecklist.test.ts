import { describe, expect, it } from "vitest";

import {
  agentSessionChecklistStatusLabel,
  buildAgentSessionCompressionChecklist,
} from "./agentSessionCompressionChecklist";
import {
  buildRepoIntelligenceSummary,
  getRepoIndexFreshness,
} from "./repoIntelligence";

describe("agentSessionCompressionChecklist", () => {
  it("blocks copy guidance when the index is missing", () => {
    const checklist = buildAgentSessionCompressionChecklist({
      agentId: "codex",
      packEstimatedTokens: 2_000,
      tokenBudget: 24_000,
      switchboardMode: "full",
      indexFreshness: getRepoIndexFreshness({}),
    });

    expect(checklist.blocked).toBe(true);
    expect(checklist.items[0]?.doctorLink).toBe(true);
    expect(agentSessionChecklistStatusLabel(checklist.items[0]!.status)).toBe(
      "Blocked",
    );
  });

  it("warns when the selected pack exceeds the budget", () => {
    const summary = buildRepoIntelligenceSummary([
      { path: "src/App.tsx", bytes: 4000 },
    ]);
    const checklist = buildAgentSessionCompressionChecklist({
      agentId: "cursor",
      packEstimatedTokens: 12_000,
      tokenBudget: 8_000,
      switchboardMode: "full",
      indexFreshness: getRepoIndexFreshness({
        indexedAt: summary.indexedAt,
        indexerVersion: summary.indexerVersion,
        indexMetadata: summary.indexMetadata,
        graph: summary.graph,
      }),
    });

    expect(checklist.blocked).toBe(true);
    expect(checklist.canCopyWithAcknowledgment).toBe(true);
  });
});

it("does not suppress degraded MCP warnings or turn a stale index into ready status", () => {
  const base = {
    agentId: "codex", packEstimatedTokens: 1000, tokenBudget: 0,
    switchboardMode: "off" as const,
    indexFreshness: { status: "unknown", indexHealth: "healthy", label: "Unknown", detail: "No revision proof" } as never,
    semanticCacheEnabled: true,
    runtimeStatus: { repoMemoryMcpConfigured: true, repoMemoryMcpSupervisionStatus: "smoke_failed" } as never,
  };
  const c = buildAgentSessionCompressionChecklist(base);
  expect(c.items.map(item => item.status)).toEqual(["warn", "pass", "warn", "pass", "blocked"]);
  expect(c.blocked).toBe(true);
  expect(agentSessionChecklistStatusLabel("warn")).toBe("Review");
  expect(agentSessionChecklistStatusLabel("pass")).toBe("Ready");
});

it("distinguishes active from configured MCP without implying RTK routes providers", () => {
  const base = {
    agentId: "codex", packEstimatedTokens: 1000, tokenBudget: 2000,
    switchboardMode: "rtk" as const,
    indexFreshness: { status: "fresh", indexHealth: "healthy", label: "Fresh", detail: "Verified index" } as never,
  };
  for (const active of [true, false]) {
    const c = buildAgentSessionCompressionChecklist({ ...base, runtimeStatus: {
      repoMemoryMcpConfigured: true, repoMemoryMcpActive: active
    } as never });
    expect(c.items[0].status).toBe("pass");
    expect(c.items[2].detail).toContain("does not route");
    expect(c.items[4].detail).toContain(active ? "active for this app session" : "configured and ready");
  }
});
