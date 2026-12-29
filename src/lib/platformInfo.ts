//! Platform-aware product copy, fed by the backend `get_platform_info`
//! command once at boot (see main.tsx). Components must call
//! `platformDisplayName()` instead of hard-coding "AI Switchboard for Mac".
//! The module-level default keeps unit tests deterministic (macOS copy) and is
//! replaced before first paint in the real desktop app.

import { invoke } from "@tauri-apps/api/core";

export interface PlatformInfo {
  platform: string;
  appName: string;
  displayName: string;
  supportTier: string;
  preview: boolean;
  isMac: boolean;
}

const DEFAULT_PLATFORM_INFO: PlatformInfo = {
  platform: "macos",
  appName: "AI Switchboard",
  displayName: "AI Switchboard for Mac",
  supportTier: "stable",
  preview: false,
  isMac: true,
};

let currentPlatformInfo: PlatformInfo = { ...DEFAULT_PLATFORM_INFO };

export function applyPlatformInfo(info: PlatformInfo): void {
  currentPlatformInfo = { ...info };
}

export function resetPlatformInfoForTests(): void {
  currentPlatformInfo = { ...DEFAULT_PLATFORM_INFO };
}

export function getPlatformInfo(): PlatformInfo {
  return { ...currentPlatformInfo };
}

export function platformDisplayName(): string {
  return currentPlatformInfo.displayName;
}

export function isMacPlatform(): boolean {
  return currentPlatformInfo.isMac;
}

export function isPreviewPlatform(): boolean {
  return currentPlatformInfo.preview;
}

/** Fetches the backend platform info and caches it for synchronous copy use. */
export async function loadPlatformInfo(): Promise<PlatformInfo> {
  const info = await invoke<PlatformInfo>("get_platform_info");
  applyPlatformInfo(info);
  return info;
}

/** Boot helper: never rejects; the backend copy stays as fallback on error. */
export async function preloadPlatformInfo(): Promise<PlatformInfo> {
  try {
    return await loadPlatformInfo();
  } catch {
    return getPlatformInfo();
  }
}
