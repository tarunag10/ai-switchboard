import { beforeEach, describe, expect, it, vi } from "vitest";

import {
  describeProviderBilledProvider,
  loadProviderBilledUsageSnapshot,
  recordProviderBilledCounterfactual,
  validateProviderBilledCounterfactual,
} from "./providerBilledCounterfactual";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({
  invoke,
}));

describe("validateProviderBilledCounterfactual", () => {
  it("accepts a complete provider-billed pair", () => {
    expect(
      validateProviderBilledCounterfactual({
        provider: "codex",
        baselineTokens: 12_000,
        optimizedTokens: 4_200,
        baselineEvidence: "Codex /wham/usage before",
        optimizedEvidence: "Codex /wham/usage after",
      }).valid,
    ).toBe(true);
  });

  it("rejects pairs without independent evidence", () => {
    expect(
      validateProviderBilledCounterfactual({
        provider: "claude",
        baselineTokens: 1_000,
        optimizedTokens: 800,
        baselineEvidence: "",
        optimizedEvidence: "after",
      }).reason,
    ).toBe("missing_baseline_evidence");
  });
});

describe("recordProviderBilledCounterfactual", () => {
  beforeEach(() => {
    invoke.mockReset();
    invoke.mockResolvedValue(undefined);
  });

  it("records measured savings when validation passes", async () => {
    const result = await recordProviderBilledCounterfactual({
      provider: "headroom_stats",
      baselineTokens: 3_000,
      optimizedTokens: 1_800,
      baselineEvidence: "Headroom /stats before",
      optimizedEvidence: "Headroom /stats after",
      requestDelta: 2,
    });

    expect(result.recorded).toBe(true);
    expect(result.tokensSaved).toBe(1_200);
    expect(invoke).toHaveBeenCalledWith("record_provider_billed_counterfactual", {
      request: expect.objectContaining({
        baselineTokens: 3_000,
        optimizedTokens: 1_800,
        requestDelta: 2,
      }),
    });
  });
});

describe("counterfactual fail-closed boundaries", () => {
  const valid = {
    provider: "codex" as const, baselineTokens: 90, optimizedTokens: 70,
    baselineEvidence: " before ", optimizedEvidence: " after ",
  };

  it.each([
    [{ baselineTokens: 0.5 }, "invalid_baseline_tokens"],
    [{ baselineTokens: Infinity }, "invalid_baseline_tokens"],
    [{ baselineTokens: Number.MAX_SAFE_INTEGER + 1 }, "invalid_baseline_tokens"],
    [{ optimizedTokens: 0.5 }, "invalid_optimized_tokens"],
    [{ optimizedTokens: -1 }, "invalid_optimized_tokens"],
    [{ requestDelta: 0.5 }, "invalid_request_delta"],
    [{ requestDelta: Infinity }, "invalid_request_delta"],
    [{ optimizedEvidence: " " }, "missing_optimized_evidence"],
    [{ baselineTokens: 70.9 }, "empty_delta"],
  ] as const)("refuses invalid pair %j without recording", async (patch, reason) => {
    invoke.mockClear();
    const result = await recordProviderBilledCounterfactual({ ...valid, ...patch });
    expect(result).toMatchObject({ recorded: false, tokensSaved: 0, confidence: "estimated", reason });
    expect(invoke).not.toHaveBeenCalled();
  });

  it("rounds valid counts and trims evidence before IPC", async () => {
    invoke.mockResolvedValue(undefined);
    const result = await recordProviderBilledCounterfactual({ ...valid, baselineTokens: 90.7, requestDelta: 2.4 });
    expect(result).toMatchObject({ recorded: true, tokensSaved: 20, requestDelta: 2 });
    expect(invoke).toHaveBeenLastCalledWith("record_provider_billed_counterfactual", { request: {
      provider: "codex", baselineTokens: 90, optimizedTokens: 70,
      baselineEvidence: "before", optimizedEvidence: "after", requestDelta: 2,
    } });
  });
});

it("reads a mocked snapshot and handles unavailable IPC without inventing usage", async () => {
  const snapshot = { provider: "claude", billedInputTokens: 42, sourceEndpoint: "mock", observedAt: "2026-01-01T00:00:00Z" };
  invoke.mockResolvedValueOnce(snapshot).mockRejectedValueOnce(new Error("unavailable"));
  expect(await loadProviderBilledUsageSnapshot()).toEqual(snapshot);
  expect(await loadProviderBilledUsageSnapshot()).toBeNull();
  expect(describeProviderBilledProvider("claude")).toBe("Claude OAuth usage endpoint");
});
