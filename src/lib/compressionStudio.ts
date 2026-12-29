import { invoke } from "@tauri-apps/api/core";

export const compressionModes = ["lossless", "balanced", "aggressive"] as const;

export type CompressionMode = (typeof compressionModes)[number];

export const compressionModeLabels: Record<CompressionMode, string> = {
  lossless: "Lossless",
  balanced: "Balanced",
  aggressive: "Aggressive",
};

export const compressionModeDescriptions: Record<CompressionMode, string> = {
  lossless: "Preserves prompt bytes; compacts only verified whole-document JSON.",
  balanced: "Compatibility mode: unverified prose, log folding and omissions are disabled.",
  aggressive: "Compatibility mode: identifier aliases and lossy transformations are disabled.",
};

export interface CompressionOptions {
  mode: CompressionMode;
  tokenBudget: number | null;
  keepPhrases: string[];
}

export interface CompressionVerification {
  anchorsPreserved: boolean;
  jsonValid: boolean | null;
  numbersPreserved: boolean;
  identifiersPreserved: boolean;
  checks: string[];
}

export interface CompressionResult {
  mode: CompressionMode;
  compressedText: string;
  originalChars: number;
  compressedChars: number;
  originalBytes: number;
  compressedBytes: number;
  estimatedTokensBefore: number;
  estimatedTokensAfter: number;
  estimatedTokenSavingsPercent: number | null;
  passesApplied: string[];
  omittedSentences: number;
  verification: CompressionVerification;
  legend: string | null;
  confidence: string;
}

export interface CompressionEngineInfo {
  engine: string;
  version: string;
  modes: string[];
  passes: string[];
}

export type VerificationStatus = "pass" | "fail" | "skipped";

export interface VerificationRow {
  id: string;
  label: string;
  status: VerificationStatus;
}

const TOKEN_BUDGET_ERROR = "Token budget must be a whole number greater than zero.";

export function isCompressionMode(value: unknown): value is CompressionMode {
  return typeof value === "string" && (compressionModes as readonly string[]).includes(value);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function stringArray(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value.filter((item): item is string => typeof item === "string");
}

function requireNumber(record: Record<string, unknown>, field: string): number {
  const value = record[field];
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`Compression result field "${field}" is not a number.`);
  }
  return value;
}

function parseVerification(value: unknown): CompressionVerification {
  if (!isRecord(value)) {
    throw new Error("Compression result is missing verification checks.");
  }
  return {
    anchorsPreserved: value.anchorsPreserved === true,
    jsonValid: typeof value.jsonValid === "boolean" ? value.jsonValid : null,
    numbersPreserved: value.numbersPreserved === true,
    identifiersPreserved: value.identifiersPreserved === true,
    checks: stringArray(value.checks),
  };
}

/** Parses the JSON object string returned by `compress_text` into a typed result. */
export function parseCompressionResult(
  raw: string,
  requestedMode: CompressionMode,
): CompressionResult {
  if (raw.trim().length === 0) {
    throw new Error("Compression engine returned no result.");
  }
  let decoded: unknown;
  try {
    decoded = JSON.parse(raw);
  } catch {
    throw new Error("Compression engine returned unreadable JSON.");
  }
  if (!isRecord(decoded)) {
    throw new Error("Compression engine returned an unexpected result.");
  }
  const { compressedText, estimatedTokenSavingsPercent, legend, confidence } = decoded;
  const resultMode = decoded.mode;
  if (typeof compressedText !== "string") {
    throw new Error("Compression engine returned an unexpected result.");
  }
  return {
    mode: isCompressionMode(resultMode) ? resultMode : requestedMode,
    compressedText,
    originalChars: requireNumber(decoded, "originalChars"),
    compressedChars: requireNumber(decoded, "compressedChars"),
    originalBytes: requireNumber(decoded, "originalBytes"),
    compressedBytes: requireNumber(decoded, "compressedBytes"),
    estimatedTokensBefore: requireNumber(decoded, "estimatedTokensBefore"),
    estimatedTokensAfter: requireNumber(decoded, "estimatedTokensAfter"),
    estimatedTokenSavingsPercent:
      typeof estimatedTokenSavingsPercent === "number" &&
      Number.isFinite(estimatedTokenSavingsPercent)
        ? estimatedTokenSavingsPercent
        : null,
    passesApplied: stringArray(decoded.passesApplied),
    omittedSentences: requireNumber(decoded, "omittedSentences"),
    verification: parseVerification(decoded.verification),
    legend: typeof legend === "string" && legend.trim().length > 0 ? legend : null,
    confidence:
      typeof confidence === "string" && confidence.trim().length > 0
        ? confidence
        : "estimated",
  };
}

export async function compressText(
  text: string,
  options: CompressionOptions,
): Promise<CompressionResult> {
  if (text.trim().length === 0) {
    throw new Error("Enter some text to compress.");
  }
  const raw = await invoke<string>("compress_text", { text, options });
  return parseCompressionResult(raw, options.mode);
}

export async function loadCompressionEngineInfo(): Promise<CompressionEngineInfo> {
  return invoke<CompressionEngineInfo>("get_compression_engine_info");
}

export async function estimateSwitchboardTokens(text: string): Promise<number> {
  return invoke<number>("estimate_switchboard_tokens", { text });
}

/** Empty input means "no budget"; anything else must be a positive whole number. */
export function parseTokenBudget(input: string): number | null {
  const trimmed = input.trim();
  if (trimmed.length === 0) return null;
  if (!/^\d+$/.test(trimmed)) {
    throw new Error(TOKEN_BUDGET_ERROR);
  }
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value) || value <= 0) {
    throw new Error(TOKEN_BUDGET_ERROR);
  }
  return value;
}

/** Splits comma or newline separated phrases, trimming and de-duplicating them. */
export function parseKeepPhrases(input: string): string[] {
  const phrases: string[] = [];
  for (const part of input.split(/[,\n]/)) {
    const trimmed = part.trim();
    if (trimmed.length > 0 && !phrases.includes(trimmed)) {
      phrases.push(trimmed);
    }
  }
  return phrases;
}

export function formatCount(value: number): string {
  return value.toLocaleString("en-US");
}

export function formatSavingsPercent(value: number | null): string {
  return value === null ? "n/a" : `${value.toFixed(1)}%`;
}

export function describeCompressionEngine(info: CompressionEngineInfo): string {
  const label = [info.engine, info.version].filter((part) => part.length > 0).join(" ");
  const modes = info.modes.length > 0 ? info.modes.join(", ") : "no declared modes";
  const passes = `${info.passes.length} pass${info.passes.length === 1 ? "" : "es"}`;
  return `${label || "Compression engine"} · ${modes} · ${passes}`;
}

/** Reject legacy, incomplete or over-budget results for clipboard use. */
export function canCopyCompressionResult(result: CompressionResult): boolean {
  const v = result.verification;
  const exact = v.checks.includes("preservation:byte_identical") &&
    result.passesApplied.length === 0 && result.originalBytes === result.compressedBytes;
  const json = v.checks.includes("preservation:json_lexemes_identical") &&
    v.jsonValid === true && result.passesApplied.length === 1 && result.passesApplied[0] === "json_minify";
  const budgetOkay = !v.checks.includes("budget:exceeded") &&
    (v.checks.includes("budget:met") || v.checks.includes("budget:not_requested"));
  return v.anchorsPreserved && v.numbersPreserved && v.identifiersPreserved &&
    v.jsonValid !== false && result.omittedSentences === 0 && result.legend === null &&
    result.compressedBytes <= result.originalBytes &&
    result.estimatedTokensAfter <= result.estimatedTokensBefore &&
    !v.checks.includes("preservation:unverified") && (exact || json) && budgetOkay;
}

export function verificationRows(verification: CompressionVerification): VerificationRow[] {
  return [
    {
      id: "anchors",
      label: "Anchors preserved",
      status: verification.anchorsPreserved ? "pass" : "fail",
    },
    {
      id: "numbers",
      label: "Numbers preserved",
      status: verification.numbersPreserved ? "pass" : "fail",
    },
    {
      id: "identifiers",
      label: "Identifiers preserved",
      status: verification.identifiersPreserved ? "pass" : "fail",
    },
    {
      id: "json",
      label: "JSON valid",
      status: verification.jsonValid === null ? "skipped" : verification.jsonValid ? "pass" : "fail",
    },
  ];
}

export function verificationStatusLabel(status: VerificationStatus): string {
  if (status === "pass") return "Pass";
  if (status === "fail") return "Fail";
  return "Not checked";
}
