/**
 * Adapter contract for the optional local LLMLingua-2 prompt compressor.
 *
 * Upstream reference: https://github.com/microsoft/LLMLingua (MIT licensed).
 * This module does not vendor, bundle, or execute upstream model code. It builds
 * a request for a user-installed local sidecar and validates the reply, so the
 * engine can always fail open with the original prompt.
 *
 * The engine stays shadow-only. See docs/llmlingua-2-requirements.md.
 */

export const LLMLINGUA_ENGINE_ID = "llmlingua-2" as const;
export const LLMLINGUA_UPSTREAM_REPO = "https://github.com/microsoft/LLMLingua";
export const LLMLINGUA_UPSTREAM_LICENSE = "MIT";
export const LLMLINGUA_SIDECAR_COMPRESS_PATH = "/compress";

/** Live provider routing stays off until every promotion gate passes. */
export const LLMLINGUA_LIVE_ROUTING_ENABLED = false;

export interface LlmlinguaCompressionOptions {
  /** Fraction of tokens the sidecar may keep. 0 < rate < 1. */
  rate: number;
  /** Sidecar latency budget in milliseconds. */
  timeoutMs: number;
  /** Prompts below this estimated token count are left untouched. */
  minimumPromptTokens: number;
  /** Allowed gap between the requested rate and the returned rate. */
  rateTolerance: number;
}

export const defaultLlmlinguaCompressionOptions: LlmlinguaCompressionOptions = {
  rate: 0.5,
  timeoutMs: 1500,
  minimumPromptTokens: 400,
  rateTolerance: 0.25,
};

export type ProtectedSpanKind =
  | "fenced-code"
  | "inline-code"
  | "url"
  | "file-path"
  | "secret-marker"
  | "mixed";

export interface ProtectedSpan {
  kind: ProtectedSpanKind;
  start: number;
  end: number;
  text: string;
}

interface SpanPattern {
  kind: Exclude<ProtectedSpanKind, "mixed">;
  pattern: RegExp;
}

const SPAN_PATTERNS: SpanPattern[] = [
  { kind: "fenced-code", pattern: /```[\s\S]*?```/g },
  { kind: "inline-code", pattern: /`[^`\n]+`/g },
  { kind: "url", pattern: /\bhttps?:\/\/[^\s)"'<>`]+/g },
  {
    kind: "file-path",
    pattern: /\b(?:[\w.@-]+\/)+[\w.@-]+\.[A-Za-z0-9]{1,8}\b/g,
  },
  {
    kind: "file-path",
    pattern:
      /\b[\w.-]+\.(?:ts|tsx|js|jsx|mjs|cjs|rs|py|go|java|rb|json|toml|yaml|yml|sh|zsh|md|css|html)\b/g,
  },
  {
    kind: "secret-marker",
    pattern: /\b(?:sk|pk|ghp|gho|ghs|xoxb|AKIA)[-_A-Za-z0-9]{8,}\b/g,
  },
];

/** Rough, deterministic token estimate. It is never reported as measured. */
export function estimatePromptTokens(text: string): number {
  return Math.ceil(text.length / 4);
}

/**
 * Finds byte ranges that must survive compression unchanged: code, URLs, file
 * paths, and secret-like markers. Overlapping ranges are merged.
 */
export function extractProtectedSpans(prompt: string): ProtectedSpan[] {
  const found: ProtectedSpan[] = [];
  for (const { kind, pattern } of SPAN_PATTERNS) {
    const matcher = new RegExp(pattern.source, pattern.flags);
    let match = matcher.exec(prompt);
    while (match !== null) {
      if (match[0].length > 0) {
        found.push({
          kind,
          start: match.index,
          end: match.index + match[0].length,
          text: match[0],
        });
      }
      match = matcher.exec(prompt);
    }
  }

  found.sort((left, right) => left.start - right.start || left.end - right.end);
  const merged: ProtectedSpan[] = [];
  for (const span of found) {
    const previous = merged[merged.length - 1];
    if (previous && span.start <= previous.end) {
      const end = Math.max(previous.end, span.end);
      merged[merged.length - 1] = {
        kind: previous.kind === span.kind ? previous.kind : "mixed",
        start: previous.start,
        end,
        text: prompt.slice(previous.start, end),
      };
      continue;
    }
    merged.push({ ...span });
  }
  return merged;
}

export interface LlmlinguaCompressBody {
  context: string;
  rate: number;
  force_tokens: string[];
  force_reserve_digit: true;
  drop_consecutive: true;
}

export type LlmlinguaCompressRequest =
  | { shouldCompress: false; reason: string }
  | {
      shouldCompress: true;
      path: string;
      estimatedPromptTokens: number;
      protectedSpans: ProtectedSpan[];
      body: LlmlinguaCompressBody;
    };

const MAX_FORCE_TOKENS = 64;

/**
 * Builds the sidecar request for a prompt. Field names follow the upstream
 * `PromptCompressor.compress_prompt` signature so a thin sidecar can map them
 * straight through.
 */
export function buildLlmlinguaCompressRequest(
  prompt: string,
  options: Partial<LlmlinguaCompressionOptions> = {},
): LlmlinguaCompressRequest {
  const resolved = { ...defaultLlmlinguaCompressionOptions, ...options };
  if (!Number.isFinite(resolved.rate) || resolved.rate <= 0 || resolved.rate >= 1) {
    return { shouldCompress: false, reason: "compression rate must be between 0 and 1" };
  }

  const estimatedPromptTokens = estimatePromptTokens(prompt);
  if (estimatedPromptTokens < resolved.minimumPromptTokens) {
    return {
      shouldCompress: false,
      reason: "prompt is below the minimum token budget for compression",
    };
  }

  const protectedSpans = extractProtectedSpans(prompt);
  const forceTokens: string[] = [];
  for (const span of protectedSpans) {
    if (forceTokens.includes(span.text)) continue;
    if (forceTokens.length >= MAX_FORCE_TOKENS) break;
    forceTokens.push(span.text);
  }

  return {
    shouldCompress: true,
    path: LLMLINGUA_SIDECAR_COMPRESS_PATH,
    estimatedPromptTokens,
    protectedSpans,
    body: {
      context: prompt,
      rate: resolved.rate,
      force_tokens: forceTokens,
      force_reserve_digit: true,
      drop_consecutive: true,
    },
  };
}

export interface LlmlinguaSidecarResponse {
  ok: boolean;
  compressedPrompt?: string;
  latencyMs?: number;
  error?: string;
}

export type LlmlinguaApplicationResult =
  | {
      status: "applied";
      prompt: string;
      savedTokens: number;
      estimatedRatio: number;
      confidence: "estimated";
      protectedSpansChecked: number;
    }
  | {
      status: "fail-open";
      prompt: string;
      reason: string;
      protectedSpansChecked: number;
    };

function failOpen(
  original: string,
  reason: string,
  protectedSpansChecked: number,
): LlmlinguaApplicationResult {
  return { status: "fail-open", prompt: original, reason, protectedSpansChecked };
}

/**
 * Validates a sidecar reply and returns either the compressed prompt or the
 * original prompt. Every rejection path keeps the original prompt intact.
 */
export function applyLlmlinguaCompressResponse(
  original: string,
  response: LlmlinguaSidecarResponse,
  options: Partial<LlmlinguaCompressionOptions> = {},
): LlmlinguaApplicationResult {
  const resolved = { ...defaultLlmlinguaCompressionOptions, ...options };
  const protectedSpans = extractProtectedSpans(original);

  if (!response.ok || response.error) {
    return failOpen(
      original,
      response.error?.trim() || "sidecar returned an error response",
      protectedSpans.length,
    );
  }

  const compressed = response.compressedPrompt ?? "";
  if (compressed.trim().length === 0) {
    return failOpen(original, "sidecar returned an empty prompt", protectedSpans.length);
  }

  if ((response.latencyMs ?? 0) > resolved.timeoutMs) {
    return failOpen(original, "sidecar exceeded the latency budget", protectedSpans.length);
  }

  if (compressed.length >= original.length) {
    return failOpen(original, "compressed prompt was not smaller", protectedSpans.length);
  }

  for (const span of protectedSpans) {
    if (!compressed.includes(span.text)) {
      return failOpen(
        original,
        `protected content changed: ${span.kind}`,
        protectedSpans.length,
      );
    }
  }

  const before = estimatePromptTokens(original);
  const after = estimatePromptTokens(compressed);
  const estimatedRatio = before === 0 ? 1 : after / before;
  if (estimatedRatio > resolved.rate + resolved.rateTolerance) {
    return failOpen(
      original,
      "compressed prompt did not reach the requested token budget",
      protectedSpans.length,
    );
  }

  return {
    status: "applied",
    prompt: compressed,
    savedTokens: Math.max(0, before - after),
    estimatedRatio,
    confidence: "estimated",
    protectedSpansChecked: protectedSpans.length,
  };
}
