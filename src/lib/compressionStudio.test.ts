import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  canCopyCompressionResult,
  compressText,
  describeCompressionEngine,
  estimateSwitchboardTokens,
  formatCount,
  formatSavingsPercent,
  isCompressionMode,
  loadCompressionEngineInfo,
  parseCompressionResult,
  parseKeepPhrases,
  parseTokenBudget,
  verificationRows,
  verificationStatusLabel,
} from "./compressionStudio";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

function backendPayload(overrides: Record<string, unknown> = {}) {
  return {
    mode: "balanced",
    compressedText: "Short version.",
    originalChars: 200,
    compressedChars: 14,
    originalBytes: 200,
    compressedBytes: 14,
    estimatedTokensBefore: 50,
    estimatedTokensAfter: 4,
    estimatedTokenSavingsPercent: 92,
    passesApplied: ["whitespace-collapse", "sentence-trim"],
    omittedSentences: 3,
    verification: {
      anchorsPreserved: true,
      jsonValid: null,
      numbersPreserved: true,
      identifiersPreserved: true,
      checks: ["No protected anchors changed.", "All numbers retained."],
    },
    legend: "ACE = anchors, constraints, examples",
    confidence: "estimated",
    ...overrides,
  };
}

const options = { mode: "balanced" as const, tokenBudget: 120, keepPhrases: ["rollback"] };

describe("compressText", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("sends text and options, then parses the JSON result", async () => {
    vi.mocked(invoke).mockResolvedValueOnce(JSON.stringify(backendPayload()));

    const result = await compressText("Long supporting text", options);

    expect(invoke).toHaveBeenCalledWith("compress_text", {
      text: "Long supporting text",
      options,
    });
    expect(result.compressedText).toBe("Short version.");
    expect(result.estimatedTokensBefore).toBe(50);
    expect(result.estimatedTokensAfter).toBe(4);
    expect(result.passesApplied).toEqual(["whitespace-collapse", "sentence-trim"]);
    expect(result.verification.anchorsPreserved).toBe(true);
    expect(result.verification.jsonValid).toBeNull();
    expect(result.legend).toBe("ACE = anchors, constraints, examples");
  });

  it("rejects empty input without calling the backend", async () => {
    await expect(compressText("   ", options)).rejects.toThrow("Enter some text to compress.");
    expect(invoke).not.toHaveBeenCalled();
  });

  it("propagates backend failures", async () => {
    vi.mocked(invoke).mockRejectedValueOnce(new Error("engine offline"));
    await expect(compressText("Some text", options)).rejects.toThrow("engine offline");
  });
});

describe("parseCompressionResult", () => {
  it("normalizes missing metadata and unknown modes", () => {
    const raw = JSON.stringify({
      mode: "turbo",
      compressedText: "Tiny.",
      originalChars: 10,
      compressedChars: 5,
      originalBytes: 10,
      compressedBytes: 5,
      estimatedTokensBefore: 4,
      estimatedTokensAfter: 2,
      passesApplied: "none",
      omittedSentences: 0,
      verification: {
        anchorsPreserved: false,
        jsonValid: false,
        numbersPreserved: false,
        identifiersPreserved: false,
        checks: "none",
      },
      legend: "   ",
    });

    const result = parseCompressionResult(raw, "aggressive");

    expect(result.mode).toBe("aggressive");
    expect(result.estimatedTokenSavingsPercent).toBeNull();
    expect(result.passesApplied).toEqual([]);
    expect(result.legend).toBeNull();
    expect(result.confidence).toBe("estimated");
    expect(result.verification).toEqual({
      anchorsPreserved: false,
      jsonValid: false,
      numbersPreserved: false,
      identifiersPreserved: false,
      checks: [],
    });
  });

  it("drops non-string pass entries", () => {
    const raw = JSON.stringify(backendPayload({ passesApplied: ["whitespace-collapse", 42] }));
    expect(parseCompressionResult(raw, "balanced").passesApplied).toEqual(["whitespace-collapse"]);
  });

  it("rejects malformed payloads with specific errors", () => {
    expect(() => parseCompressionResult("   ", "balanced")).toThrow(
      "Compression engine returned no result.",
    );
    expect(() => parseCompressionResult("{not json", "balanced")).toThrow(
      "Compression engine returned unreadable JSON.",
    );
    expect(() => parseCompressionResult("[]", "balanced")).toThrow(
      "Compression engine returned an unexpected result.",
    );
    expect(() => parseCompressionResult(JSON.stringify({ compressedText: 7 }), "balanced")).toThrow(
      "Compression engine returned an unexpected result.",
    );
    expect(() =>
      parseCompressionResult(JSON.stringify(backendPayload({ originalChars: "200" })), "balanced"),
    ).toThrow('Compression result field "originalChars" is not a number.');
    expect(() =>
      parseCompressionResult('{"compressedText":"x","originalChars":1e999}', "balanced"),
    ).toThrow('Compression result field "originalChars" is not a number.');
    expect(() =>
      parseCompressionResult(JSON.stringify(backendPayload({ verification: null })), "balanced"),
    ).toThrow("Compression result is missing verification checks.");
  });
});

describe("backend command wrappers", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("loads compression engine metadata", async () => {
    const info = {
      engine: "switchboard-studio",
      version: "0.1.0",
      modes: ["lossless", "balanced", "aggressive"],
      passes: ["whitespace-collapse"],
    };
    vi.mocked(invoke).mockResolvedValueOnce(info);
    await expect(loadCompressionEngineInfo()).resolves.toEqual(info);
    expect(invoke).toHaveBeenCalledWith("get_compression_engine_info");
  });

  it("estimates switchboard tokens", async () => {
    vi.mocked(invoke).mockResolvedValueOnce(42);
    await expect(estimateSwitchboardTokens("Some text")).resolves.toBe(42);
    expect(invoke).toHaveBeenCalledWith("estimate_switchboard_tokens", { text: "Some text" });
  });
});

describe("compression helpers", () => {
  it("validates known modes", () => {
    expect(isCompressionMode("aggressive")).toBe(true);
    expect(isCompressionMode("lossy")).toBe(false);
    expect(isCompressionMode(3)).toBe(false);
  });

  it("parses optional token budgets", () => {
    expect(parseTokenBudget("")).toBeNull();
    expect(parseTokenBudget("   ")).toBeNull();
    expect(parseTokenBudget("120")).toBe(120);
    expect(parseTokenBudget(" 64 ")).toBe(64);
    for (const invalid of ["0", "1.5", "abc", "-5", "99999999999999999999"]) {
      expect(() => parseTokenBudget(invalid)).toThrow(
        "Token budget must be a whole number greater than zero.",
      );
    }
  });

  it("splits, trims, and de-duplicates keep phrases", () => {
    expect(parseKeepPhrases("rollback, incident-42,\n rollback ,  ")).toEqual([
      "rollback",
      "incident-42",
    ]);
    expect(parseKeepPhrases("")).toEqual([]);
  });

  it("formats counts and savings percentages", () => {
    expect(formatCount(1200)).toBe("1,200");
    expect(formatSavingsPercent(33.33)).toBe("33.3%");
    expect(formatSavingsPercent(null)).toBe("n/a");
  });

  it("describes engine metadata", () => {
    expect(
      describeCompressionEngine({
        engine: "switchboard-studio",
        version: "0.1.0",
        modes: ["lossless", "balanced", "aggressive"],
        passes: ["whitespace-collapse", "sentence-trim"],
      }),
    ).toBe("switchboard-studio 0.1.0 · lossless, balanced, aggressive · 2 passes");
    expect(
      describeCompressionEngine({ engine: "", version: "", modes: [], passes: ["only"] }),
    ).toBe("Compression engine · no declared modes · 1 pass");
  });

  it("maps verification flags to labelled checklist rows", () => {
    expect(
      verificationRows({
        anchorsPreserved: true,
        jsonValid: null,
        numbersPreserved: true,
        identifiersPreserved: true,
        checks: [],
      }),
    ).toEqual([
      { id: "anchors", label: "Anchors preserved", status: "pass" },
      { id: "numbers", label: "Numbers preserved", status: "pass" },
      { id: "identifiers", label: "Identifiers preserved", status: "pass" },
      { id: "json", label: "JSON valid", status: "skipped" },
    ]);
    expect(
      verificationRows({
        anchorsPreserved: false,
        jsonValid: false,
        numbersPreserved: false,
        identifiersPreserved: false,
        checks: [],
      }).map((row) => row.status),
    ).toEqual(["fail", "fail", "fail", "fail"]);
    expect(
      verificationRows({
        anchorsPreserved: true,
        jsonValid: true,
        numbersPreserved: true,
        identifiersPreserved: true,
        checks: [],
      })[3].status,
    ).toBe("pass");
  });

  it("labels verification statuses", () => {
    expect(verificationStatusLabel("pass")).toBe("Pass");
    expect(verificationStatusLabel("fail")).toBe("Fail");
    expect(verificationStatusLabel("skipped")).toBe("Not checked");
  });
});


describe("strict copy admission", () => {
  it("accepts only explicitly verified non-lossy results within the advisory budget", () => {
    const legacy = parseCompressionResult(JSON.stringify(backendPayload()), "balanced");
    expect(canCopyCompressionResult(legacy)).toBe(false);
    const safe = {...legacy, compressedBytes: legacy.originalBytes, omittedSentences: 0, legend: null, passesApplied: [],
      verification: {...legacy.verification, checks: ["preservation:byte_identical", "budget:met"]}};
    expect(canCopyCompressionResult(safe)).toBe(true);
    expect(canCopyCompressionResult({...safe, verification: {...safe.verification,
      checks: ["preservation:byte_identical", "budget:exceeded"]}})).toBe(false);
    expect(canCopyCompressionResult({...safe, verification: {...safe.verification,
      anchorsPreserved: false}})).toBe(false);
    expect(canCopyCompressionResult({...safe, passesApplied: ["alias_table"]})).toBe(false);
  });
});
