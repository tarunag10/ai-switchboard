import { beforeEach, describe, expect, it } from "vitest";
import { DEFAULT_PROVIDER_BILLED_SAMPLING as defaults, loadProviderBilledSamplingSettings as load,
  providerBilledSamplingDisclosure, saveProviderBilledSamplingSettings as save,
  shouldRunProviderBilledSample as due } from "./providerBilledScheduledSampling";

const storage = "ai-switchboard.provider-billed-sampling.v1";

describe("provider billed sampling is consent bound", () => {
  beforeEach(() => localStorage.clear());
  it.each([null, "malformed", "null", '{"enabled":"false"}', '{"enabled":1}', '{"enabled":false}'])("does not opt in on %s", (raw) => {
    if (raw !== null) localStorage.setItem(storage, raw);
    expect(load().enabled).toBe(false);
    expect(due(load())).toBe(false);
  });
  it("round trips explicit consent, bounded interval and last sample", () => {
    const initial = { enabled: true, intervalDays: 0.5, lastSampleAt: "2026-01-01T00:00:00Z" };
    expect(save(initial).intervalDays).toBe(1);
    expect(load()).toEqual({ ...initial, intervalDays: 1 });
    expect(due(load(), new Date("2026-01-01T23:59:59Z"))).toBe(false);
    expect(due(load(), new Date("2026-01-02T00:00:00Z"))).toBe(true);
  });
  it("uses seven days for invalid intervals; invalid absence never opts in", () => {
    expect(save({ ...defaults, intervalDays: Infinity }).intervalDays).toBe(7);
    expect(save({ ...defaults, intervalDays: -2 }).intervalDays).toBe(7);
    localStorage.setItem(storage, '{"enabled":true,"intervalDays":"1","lastSampleAt":42}');
    expect(load()).toEqual({ enabled: true, intervalDays: 7, lastSampleAt: null });
    expect(due(load())).toBe(true);
    expect(due({ ...load(), lastSampleAt: "unparseable" })).toBe(true);
    expect(providerBilledSamplingDisclosure()).toContain("explicit consent");
  });
});
