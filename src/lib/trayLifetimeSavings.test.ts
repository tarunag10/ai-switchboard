import { describe, expect, it } from "vitest";

import { deriveLifetimeSavings } from "./trayLifetimeSavings";

describe("deriveLifetimeSavings", () => {
  it("sums daily tokens and derives the lifetime savings percentage", () => {
    const result = deriveLifetimeSavings(
      {
        dailySavings: [
          { date: "2026-12-01", totalTokensSent: 100 },
          { date: "2026-12-02", totalTokensSent: 300 },
          { date: "2026-12-02", totalTokensSent: 200 },
        ],
        lifetimeEstimatedTokensSaved: 400,
      },
      { rtk: { installed: true, totalCommands: 4, avgSavingsPct: 42.5 } },
      true,
    );
    expect(result.headroomVersion).toBe("0.0.0");
    expect(result.lifetimeTotalTokensSent).toBe(600);
    expect(result.lifetimeTotalTokensBeforeOptimization).toBe(1000);
    expect(result.headroomLifetimeSavingsPct).toBe(40);
    expect(result.rtkAvgSavingsPct).toBe(42.5);
    expect(result.lifetimeDataDays).toBe(2);
    expect(result.lifetimeDataDaysLabel).toBe("Based on 2 days of data");
  });

  it("handles empty history, single day, null runtime and missing tool", () => {
    const empty = deriveLifetimeSavings(
      { dailySavings: [], lifetimeEstimatedTokensSaved: 0 },
      null,
      false,
    );
    expect(empty.headroomVersion).toBe("Unknown");
    expect(empty.lifetimeTotalTokensSent).toBe(0);
    expect(empty.headroomLifetimeSavingsPct).toBeNull();
    expect(empty.rtkAvgSavingsPct).toBeNull();
    expect(empty.lifetimeDataDays).toBe(0);
    expect(empty.lifetimeDataDaysLabel).toBe("No historical savings data yet");

    const singleDay = deriveLifetimeSavings(
      {
        dailySavings: [{ date: "2026-12-01", totalTokensSent: 50 }],
        lifetimeEstimatedTokensSaved: 50,
      },
      { rtk: { installed: true, totalCommands: 2 } },
      true,
    );
    expect(singleDay.lifetimeDataDaysLabel).toBe("Based on 1 day of data");
    expect(singleDay.rtkAvgSavingsPct).toBe(0);
    expect(singleDay.headroomLifetimeSavingsPct).toBe(50);

    const rtkWithoutCommands = deriveLifetimeSavings(
      { dailySavings: [{ date: null, totalTokensSent: 10 }], lifetimeEstimatedTokensSaved: 10 },
      { rtk: { installed: true, totalCommands: 0, avgSavingsPct: 20 } },
      true,
    );
    expect(rtkWithoutCommands.rtkAvgSavingsPct).toBeNull();
    expect(rtkWithoutCommands.lifetimeDataDays).toBe(0);
  });
});
