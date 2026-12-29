import { describe, expect, it } from "vitest";

import {
  deriveTrayRuntimeHealth,
  type TrayRuntimeHealthInput,
} from "./trayRuntimeHealth";
import type { HeadroomPricingStatus, RuntimeStatus } from "./types";

function status(overrides: Partial<RuntimeStatus> = {}): RuntimeStatus {
  return {
    installed: true,
    running: true,
    proxyReachable: true,
    mcpConfigured: true,
    kompressEnabled: true,
    mlInstalled: true,
    starting: false,
    paused: false,
    autoPaused: false,
    supportTier: "stable",
    platform: "macos",
    ...overrides,
  } as unknown as RuntimeStatus;
}

function pricing(overrides: Record<string, unknown> = {}): HeadroomPricingStatus {
  return {
    needsAuthentication: false,
    optimizationAllowed: true,
    shouldNudge: false,
    gateMessage: "gate closed",
    ...overrides,
  } as unknown as HeadroomPricingStatus;
}

function derive(overrides: Partial<TrayRuntimeHealthInput> = {}) {
  return deriveTrayRuntimeHealth({
    runtimeStatus: status(),
    pricingStatus: pricing(),
    localOnlyMode: false,
    connectorPhase: "healthy",
    ...overrides,
  });
}

describe("deriveTrayRuntimeHealth", () => {
  it("reports unavailable when runtime status is missing", () => {
    const health = derive({ runtimeStatus: null });
    expect(health.kompressWarming).toBe(false);
    expect(health.runtimeHealthy).toBe(false);
    expect(health.platformPreviewNotice).toBeNull();
    expect(health.calloutBanner).toEqual({
      tone: "disconnected",
      title: "Headroom engine status is unavailable.",
    });
    expect(health.calloutTitle).toBe("Headroom engine status is unavailable.");
  });

  it("surfaces paused and starting states before pricing gates", () => {
    expect(derive({ runtimeStatus: status({ paused: true, autoPaused: true }) }).calloutBanner.tone).toBe(
      "auto-paused",
    );
    expect(derive({ runtimeStatus: status({ paused: true }) }).calloutBanner).toEqual({
      tone: "paused",
      title: "The Headroom engine is paused.",
    });
    expect(derive({ runtimeStatus: status({ starting: true }) }).calloutBanner).toEqual({
      tone: "starting",
      title: "Headroom is starting up.",
    });
  });

  it("applies pricing gates for claude and codex unless local-only mode hides them", () => {
    expect(
      derive({ pricingStatus: pricing({ needsAuthentication: true }) }).calloutBanner,
    ).toEqual({ tone: "degraded", title: "gate closed" });
    expect(
      derive({ pricingStatus: pricing({ optimizationAllowed: false }) }).calloutBanner,
    ).toEqual({ tone: "disabled", title: "gate closed" });
    expect(
      derive({ pricingStatus: pricing({ shouldNudge: true }) }).calloutBanner,
    ).toEqual({ tone: "starting", title: "gate closed" });

    const codexDisabled = pricing({
      codex: { optimizationAllowed: false, gateMessage: "codex disabled" },
    });
    expect(derive({ pricingStatus: codexDisabled }).calloutBanner).toEqual({
      tone: "disabled",
      title: "codex disabled",
    });
    const codexNudge = pricing({ codex: { shouldNudge: true, gateMessage: "codex nudge" } });
    expect(derive({ pricingStatus: codexNudge }).calloutBanner).toEqual({
      tone: "starting",
      title: "codex nudge",
    });

    // local-only mode ignores every pricing gate
    expect(
      derive({
        localOnlyMode: true,
        pricingStatus: pricing({ needsAuthentication: true, shouldNudge: true }),
      }).calloutBanner.tone,
    ).toBe("healthy");
  });

  it("reports connector phases and healthy states", () => {
    expect(derive({ connectorPhase: "disabled" }).calloutBanner.title).toContain(
      "No coding tools connected",
    );
    expect(derive({ connectorPhase: "verifying" }).calloutBanner.title).toContain(
      "Click Test setup",
    );
    expect(derive().calloutBanner).toEqual({
      tone: "healthy",
      title: "AI Switchboard is running and trimming prompt bloat.",
    });
  });

  it("treats cold-cache kompress warmup as healthy and previews linux builds", () => {
    const health = derive({
      runtimeStatus: status({
        kompressEnabled: false,
        mlInstalled: true,
        supportTier: "experimental",
        platform: "linux",
      }),
    });
    expect(health.kompressWarming).toBe(true);
    expect(health.runtimeHealthy).toBe(true);
    expect(health.runtimeIssues).toEqual([]);
    expect(health.calloutBanner).toEqual({
      tone: "healthy",
      title: "AI Switchboard is running while finishing setup.",
    });
    expect(health.platformPreviewNotice).toContain("Linux is currently a preview build");
    expect(
      derive({ runtimeStatus: status({ supportTier: "experimental", platform: "windows" }) })
        .platformPreviewNotice,
    ).toBe("This platform is currently in preview.");
  });

  it("collects runtime issues and truncates long disconnected callouts to the primary issue", () => {
    const longError = "x".repeat(130);
    const health = derive({
      runtimeStatus: status({
        installed: false,
        running: false,
        startupError: longError,
        proxyReachable: false,
        mcpConfigured: false,
        kompressEnabled: false,
      }),
    });
    expect(health.runtimeHealthy).toBe(false);
    expect(health.runtimeIssues).toEqual([
      "runtime not installed",
      longError,
      "proxy unreachable",
      "MCP not configured",
      "Kompress disabled",
    ]);
    expect(health.calloutBanner.tone).toBe("disconnected");
    expect(health.calloutBanner.title.length).toBeGreaterThan(110);
    expect(health.calloutTitle).toBe(
      "AI Switchboard is not hooked up right now: runtime not installed.",
    );
  });

  it("falls back to offline/attention copy with short disconnected and degraded states", () => {
    const crashed = derive({
      runtimeStatus: status({ running: false, startupErrorHint: "boom" }),
    });
    expect(crashed.runtimeIssues).toEqual(["boom"]);
    expect(crashed.calloutBanner).toEqual({
      tone: "disconnected",
      title: "AI Switchboard is not hooked up right now: boom.",
    });
    expect(crashed.calloutTitle).toBe(crashed.calloutBanner.title);

    const offline = derive({ runtimeStatus: status({ running: false }) });
    expect(offline.runtimeIssues).toEqual(["runtime offline"]);

    const degraded = derive({ runtimeStatus: status({ mcpConfigured: false }) });
    expect(degraded.runtimeHealthy).toBe(false);
    expect(degraded.calloutBanner.title).toContain("needs attention");
  });
});
