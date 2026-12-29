import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";

import {
  applyPlatformInfo,
  getPlatformInfo,
  isMacPlatform,
  isPreviewPlatform,
  loadPlatformInfo,
  platformDisplayName,
  preloadPlatformInfo,
  resetPlatformInfoForTests,
} from "./platformInfo";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const linuxInfo = {
  platform: "linux",
  appName: "AI Switchboard",
  displayName: "AI Switchboard",
  supportTier: "experimental",
  preview: true,
  isMac: false,
};

describe("platformInfo", () => {
  beforeEach(() => {
    resetPlatformInfoForTests();
    vi.mocked(invoke).mockReset();
  });

  it("defaults to macOS copy before the backend responds", () => {
    expect(platformDisplayName()).toBe("AI Switchboard for Mac");
    expect(isMacPlatform()).toBe(true);
    expect(isPreviewPlatform()).toBe(false);
    expect(getPlatformInfo().appName).toBe("AI Switchboard");
  });

  it("applies backend platform info for synchronous copy lookups", () => {
    applyPlatformInfo(linuxInfo);
    expect(platformDisplayName()).toBe("AI Switchboard");
    expect(isMacPlatform()).toBe(false);
    expect(isPreviewPlatform()).toBe(true);
    expect(getPlatformInfo()).toEqual(linuxInfo);
  });

  it("loads platform info through the registered tauri command", async () => {
    vi.mocked(invoke).mockResolvedValueOnce(linuxInfo);
    await expect(loadPlatformInfo()).resolves.toEqual(linuxInfo);
    expect(invoke).toHaveBeenCalledWith("get_platform_info");
    expect(platformDisplayName()).toBe("AI Switchboard");
  });

  it("preload never rejects and keeps the fallback copy on failure", async () => {
    vi.mocked(invoke).mockRejectedValueOnce(new Error("backend offline"));
    await expect(preloadPlatformInfo()).resolves.toEqual({
      platform: "macos",
      appName: "AI Switchboard",
      displayName: "AI Switchboard for Mac",
      supportTier: "stable",
      preview: false,
      isMac: true,
    });
    expect(invoke).toHaveBeenCalledWith("get_platform_info");
  });
});

describe("platform copy hygiene", () => {
  it("keeps the macOS display-name literal only in platformInfo.ts", () => {
    const rawSources = import.meta.glob("../**/*.{ts,tsx}", {
      query: "?raw",
      import: "default",
      eager: true,
    }) as Record<string, string>;
    const offenders = Object.entries(rawSources)
      .filter(
        ([file, source]) =>
          !file.includes(".test.") &&
          !file.endsWith("platformInfo.ts") &&
          source.includes("AI Switchboard for Mac"),
      )
      .map(([file]) => file);
    expect(offenders).toEqual([]);
  });
});
