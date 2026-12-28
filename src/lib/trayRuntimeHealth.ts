//! Runtime-health and callout derivation for the tray window (extracted from
//! TrayApp.tsx). Pure function over backend state: no React or Tauri imports so
//! it can be unit-tested without rendering the shell.

import type { HeadroomPricingStatus, RuntimeStatus } from "./types";
import type { RuntimeCalloutTone } from "./appHelpers";

export type ConnectorPhase = "disabled" | "verifying" | "healthy";

export interface TrayRuntimeHealthInput {
  runtimeStatus: RuntimeStatus | null;
  pricingStatus: HeadroomPricingStatus | null;
  localOnlyMode: boolean;
  connectorPhase: ConnectorPhase;
}

export interface TrayRuntimeCallout {
  tone: RuntimeCalloutTone;
  title: string;
}

export interface TrayRuntimeHealth {
  kompressWarming: boolean;
  runtimeIssues: string[];
  runtimeHealthy: boolean;
  platformPreviewNotice: string | null;
  calloutBanner: TrayRuntimeCallout;
  calloutTitle: string;
}

export function deriveTrayRuntimeHealth(
  input: TrayRuntimeHealthInput,
): TrayRuntimeHealth {
  const { runtimeStatus, pricingStatus, localOnlyMode, connectorPhase } = input;

// Cold-cache warmup: proxy is up and the ML extras are installed, but the
// ~260MB Kompress model hasn't loaded yet (it downloads lazily on first use,
// and the desktop prefetches it in the background after a fresh install).
// This is normal setup, not a fault, so it must not surface as an issue.
const kompressWarming = Boolean(
  runtimeStatus &&
  runtimeStatus.running &&
  runtimeStatus.proxyReachable &&
  runtimeStatus.mlInstalled !== false &&
  runtimeStatus.kompressEnabled === false,
);

const runtimeIssues: string[] = [];
if (runtimeStatus?.installed === false) {
  runtimeIssues.push("runtime not installed");
}
if (runtimeStatus?.running === false) {
  runtimeIssues.push(
    runtimeStatus.startupErrorHint ??
      runtimeStatus.startupError ??
      "runtime offline",
  );
}
if (runtimeStatus?.proxyReachable === false) {
  runtimeIssues.push("proxy unreachable");
}
if (runtimeStatus?.mcpConfigured === false) {
  runtimeIssues.push("MCP not configured");
}
if (runtimeStatus?.kompressEnabled === false && !kompressWarming) {
  runtimeIssues.push("Kompress disabled");
}

const runtimeHealthy = Boolean(
  runtimeStatus &&
  runtimeStatus.running &&
  runtimeStatus.proxyReachable &&
  runtimeStatus.mcpConfigured !== false &&
  (runtimeStatus.kompressEnabled !== false || kompressWarming),
);
const platformPreviewNotice =
  runtimeStatus?.supportTier === "experimental"
    ? runtimeStatus.platform === "linux"
      ? "Linux is currently a preview build. Core proxy routing is supported, but Headroom Learn and secure API key storage are disabled while the platform is hardened."
      : "This platform is currently in preview."
    : null;
const calloutBanner = (() => {
  if (!runtimeStatus) {
    return {
      tone: "disconnected",
      title: "Headroom engine status is unavailable.",
    } as const;
  }

  if (runtimeStatus.paused) {
    if (runtimeStatus.autoPaused) {
      return {
        tone: "auto-paused",
        title:
          "The Headroom engine stopped unexpectedly. Traffic is passing through unoptimized.",
      } as const;
    }
    return {
      tone: "paused",
      title: "The Headroom engine is paused.",
    } as const;
  }

  if (runtimeStatus.starting) {
    return {
      tone: "starting",
      title: "Headroom is starting up.",
    } as const;
  }

  if (!localOnlyMode && pricingStatus?.needsAuthentication) {
    return {
      tone: "degraded",
      title: pricingStatus.gateMessage,
    } as const;
  }

  if (!localOnlyMode && pricingStatus && !pricingStatus.optimizationAllowed) {
    return {
      tone: "disabled",
      title: pricingStatus.gateMessage,
    } as const;
  }

  if (!localOnlyMode && pricingStatus?.shouldNudge) {
    return {
      tone: "starting",
      title: pricingStatus.gateMessage,
    } as const;
  }

  // Codex-only gate: surface in the top banner only when the Claude side isn't
  // itself gating/nudging (handled above), so mixed users never get a double
  // banner. Codex billing/pausing is scoped to Codex traffic.
  const codexUsage = localOnlyMode ? null : pricingStatus?.codex;
  if (codexUsage && codexUsage.optimizationAllowed === false) {
    return {
      tone: "disabled",
      title: codexUsage.gateMessage,
    } as const;
  }
  if (codexUsage?.shouldNudge) {
    return {
      tone: "starting",
      title: codexUsage.gateMessage,
    } as const;
  }

  if (runtimeHealthy) {
    if (connectorPhase === "disabled") {
      return {
        tone: "disabled",
        title:
          "No coding tools connected — Switchboard isn't reducing token use.",
      } as const;
    }
    if (connectorPhase === "verifying") {
      return {
        tone: "starting",
        title:
          "Click Test setup, then send a message in a connected tool to verify routing. Restart the tool first if it was already open.",
      } as const;
    }
    if (kompressWarming) {
      return {
        tone: "healthy",
        title: "AI Switchboard is running while finishing setup.",
      } as const;
    }
    return {
      tone: "healthy",
      title: "AI Switchboard is running and trimming prompt bloat.",
    } as const;
  }

  const disconnected =
    !runtimeStatus.installed ||
    !runtimeStatus.running ||
    !runtimeStatus.proxyReachable;
  return {
    tone: disconnected ? "disconnected" : "degraded",
    title: disconnected
      ? runtimeIssues.length > 0
        ? `AI Switchboard is not hooked up right now: ${runtimeIssues.join(", ")}.`
        : "AI Switchboard is not hooked up right now."
      : runtimeIssues.length > 0
        ? `AI Switchboard needs attention: ${runtimeIssues.join(", ")}.`
        : "AI Switchboard is running, but something needs attention.",
  } as const;
})();

const calloutTitle =
  calloutBanner.title.length <= 110
    ? calloutBanner.title
    : (() => {
        const primaryIssue = runtimeIssues[0];
        if (!primaryIssue) {
          return calloutBanner.title;
        }
        if (calloutBanner.tone === "disconnected") {
          return `AI Switchboard is not hooked up right now: ${primaryIssue}.`;
        }
        return `AI Switchboard needs attention: ${primaryIssue}.`;
      })();

  return {
    kompressWarming,
    runtimeIssues,
    runtimeHealthy,
    platformPreviewNotice,
    calloutBanner,
    calloutTitle,
  };
}
