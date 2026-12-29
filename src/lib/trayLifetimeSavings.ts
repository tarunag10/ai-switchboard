//! Lifetime savings derivations extracted from TrayApp.tsx (pure functions so
//! the math and labels can be unit-tested without rendering the tray shell).

export interface LifetimeSavingsPoint {
  date?: string | null;
  totalTokensSent: number;
}

export interface LifetimeSavingsSource {
  dailySavings: ReadonlyArray<LifetimeSavingsPoint>;
  lifetimeEstimatedTokensSaved: number;
}

export interface RtkSavingsStatus {
  rtk?: {
    installed?: boolean;
    totalCommands?: number | null;
    avgSavingsPct?: number | null;
  } | null;
}

export interface LifetimeSavingsSummary {
  headroomVersion: string;
  lifetimeTotalTokensSent: number;
  lifetimeTotalTokensBeforeOptimization: number;
  headroomLifetimeSavingsPct: number | null;
  rtkAvgSavingsPct: number | null;
  lifetimeDataDays: number;
  lifetimeDataDaysLabel: string;
}

export function deriveLifetimeSavings(
  savingsDashboard: LifetimeSavingsSource,
  runtimeStatus: RtkSavingsStatus | null,
  hasHeadroomTool: boolean,
): LifetimeSavingsSummary {
  const headroomVersion = hasHeadroomTool ? "0.0.0" : "Unknown";
  const lifetimeTotalTokensSent = savingsDashboard.dailySavings.reduce(
    (sum, point) => sum + point.totalTokensSent,
    0,
  );
  const lifetimeTotalTokensBeforeOptimization =
    lifetimeTotalTokensSent + savingsDashboard.lifetimeEstimatedTokensSaved;
  const headroomLifetimeSavingsPct =
    lifetimeTotalTokensBeforeOptimization > 0
      ? (savingsDashboard.lifetimeEstimatedTokensSaved /
          lifetimeTotalTokensBeforeOptimization) *
        100
      : null;
  const rtkAvgSavingsPct =
    runtimeStatus?.rtk?.installed && (runtimeStatus.rtk.totalCommands ?? 0) > 0
      ? (runtimeStatus.rtk.avgSavingsPct ?? 0)
      : null;
  const lifetimeDataDays = new Set(
    savingsDashboard.dailySavings
      .map((point) => point.date)
      .filter((date) => Boolean(date)),
  ).size;
  const lifetimeDataDaysLabel =
    lifetimeDataDays > 0
      ? `Based on ${lifetimeDataDays} day${lifetimeDataDays === 1 ? "" : "s"} of data`
      : "No historical savings data yet";

  return {
    headroomVersion,
    lifetimeTotalTokensSent,
    lifetimeTotalTokensBeforeOptimization,
    headroomLifetimeSavingsPct,
    rtkAvgSavingsPct,
    lifetimeDataDays,
    lifetimeDataDaysLabel,
  };
}
