import { describe, expect, it } from "vitest";

import {
  applyLlmlinguaCompressResponse,
  buildLlmlinguaCompressRequest,
  estimatePromptTokens,
  extractProtectedSpans,
  LLMLINGUA_LIVE_ROUTING_ENABLED,
  LLMLINGUA_UPSTREAM_LICENSE,
} from "./llmlinguaAdapter";
import { canActivateOptimizationEngine, getOptimizationEngine } from "./optimizationEngines";

const plainPrompt =
  "Refactor the runtime bootstrap step and keep the fallback path readable. ".repeat(40);

const protectedPrompt = [
  "Update src-tauri/src/state.rs and read https://example.com/docs first.",
  "Run this exact command:",
  "```bash",
  "cargo test --manifest-path src-tauri/Cargo.toml --lib",
  "```",
  plainPrompt,
].join("\n");

describe("extractProtectedSpans", () => {
  it("keeps code, URLs, paths, and secret markers", () => {
    const spans = extractProtectedSpans(protectedPrompt);
    const texts = spans.map((span) => span.text);
    expect(texts.some((text) => text.startsWith("```bash"))).toBe(true);
    expect(texts).toContain("https://example.com/docs");
    expect(texts.some((text) => text.includes("src-tauri/src/state.rs"))).toBe(true);
    expect(extractProtectedSpans("use ghp_abcd1234efgh key")).toHaveLength(1);
  });

  it("returns no spans for plain prose", () => {
    expect(extractProtectedSpans("Plain prose without code or links.")).toEqual([]);
  });
});

describe("buildLlmlinguaCompressRequest", () => {
  it("skips short prompts", () => {
    expect(buildLlmlinguaCompressRequest("Short prompt.").shouldCompress).toBe(false);
  });

  it("rejects an out-of-range rate", () => {
    expect(
      buildLlmlinguaCompressRequest(plainPrompt, { rate: 1.5 }).shouldCompress,
    ).toBe(false);
  });

  it("sends upstream-compatible fields and protected tokens", () => {
    const request = buildLlmlinguaCompressRequest(protectedPrompt, { rate: 0.5 });
    if (!request.shouldCompress) throw new Error("expected a compressible prompt");
    expect(request.path).toBe("/compress");
    expect(request.body.rate).toBe(0.5);
    expect(request.body.force_tokens).toContain("https://example.com/docs");
    expect(request.body.force_tokens.some((token) => token.startsWith("```bash"))).toBe(true);
    expect(request.body.force_reserve_digit).toBe(true);
    expect(request.estimatedPromptTokens).toBe(estimatePromptTokens(protectedPrompt));
  });
});

describe("applyLlmlinguaCompressResponse", () => {
  it("applies a smaller reply and labels the saving estimated", () => {
    const compressed = plainPrompt.slice(0, Math.floor(plainPrompt.length * 0.4));
    const result = applyLlmlinguaCompressResponse(plainPrompt, {
      ok: true,
      compressedPrompt: compressed,
      latencyMs: 200,
    });
    expect(result.status).toBe("applied");
    if (result.status !== "applied") throw new Error("expected applied");
    expect(result.savedTokens).toBeGreaterThan(0);
    expect(result.confidence).toBe("estimated");
  });

  it("fails open on sidecar error", () => {
    const result = applyLlmlinguaCompressResponse(plainPrompt, {
      ok: false,
      error: "model not installed",
    });
    if (result.status !== "fail-open") throw new Error("expected fail-open");
    expect(result.prompt).toBe(plainPrompt);
    expect(result.reason).toBe("model not installed");
  });

  it("fails open when the sidecar exceeds the latency budget", () => {
    const result = applyLlmlinguaCompressResponse(plainPrompt, {
      ok: true,
      compressedPrompt: plainPrompt.slice(0, 100),
      latencyMs: 5000,
    });
    if (result.status !== "fail-open") throw new Error("expected fail-open");
    expect(result.reason).toContain("latency budget");
  });

  it("fails open when protected content is dropped", () => {
    const compressed = plainPrompt.slice(0, 400);
    const result = applyLlmlinguaCompressResponse(protectedPrompt, {
      ok: true,
      compressedPrompt: compressed,
      latencyMs: 100,
    });
    if (result.status !== "fail-open") throw new Error("expected fail-open");
    expect(result.reason).toContain("protected content changed");
    expect(result.prompt).toBe(protectedPrompt);
  });

  it("fails open when the reply is not smaller or is empty", () => {
    expect(
      applyLlmlinguaCompressResponse(plainPrompt, {
        ok: true,
        compressedPrompt: plainPrompt,
        latencyMs: 100,
      }).status,
    ).toBe("fail-open");
    expect(
      applyLlmlinguaCompressResponse(plainPrompt, {
        ok: true,
        compressedPrompt: "   ",
        latencyMs: 100,
      }).status,
    ).toBe("fail-open");
  });
});

describe("engine gating", () => {
  it("keeps the engine blocked and live routing off", () => {
    const engine = getOptimizationEngine("llmlingua-2");
    expect(engine.status).toBe("blocked");
    expect(engine.activationMode).toBe("experimental");
    expect(canActivateOptimizationEngine("llmlingua-2")).toBe(false);
    expect(LLMLINGUA_LIVE_ROUTING_ENABLED).toBe(false);
    expect(LLMLINGUA_UPSTREAM_LICENSE).toBe("MIT");
  });
});
