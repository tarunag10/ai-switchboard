import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CompressionResult } from "../lib/compressionStudio";
import { CompressionStudioPanel } from "./CompressionStudioPanel";

const { compress, engineInfo } = vi.hoisted(() => ({
  compress: vi.fn(),
  engineInfo: vi.fn(),
}));

vi.mock("../lib/compressionStudio", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/compressionStudio")>();
  return {
    ...actual,
    compressText: compress,
    loadCompressionEngineInfo: engineInfo,
  };
});

function resultPayload(overrides: Partial<CompressionResult> = {}): CompressionResult {
  return {
    mode: "balanced",
    compressedText: "Kept anchors; dropped filler.",
    originalChars: 200,
    compressedChars: 140,
    originalBytes: 210,
    compressedBytes: 142,
    estimatedTokensBefore: 120,
    estimatedTokensAfter: 80,
    estimatedTokenSavingsPercent: 33.3,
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

const enginePayload = {
  engine: "switchboard-studio",
  version: "0.1.0",
  modes: ["lossless", "balanced", "aggressive"],
  passes: ["whitespace-collapse", "sentence-trim"],
};

function typeSource(value: string) {
  fireEvent.change(screen.getByLabelText("Text to compress"), { target: { value } });
}

describe("CompressionStudioPanel", () => {
  beforeEach(() => {
    compress.mockReset();
    engineInfo.mockReset();
    engineInfo.mockResolvedValue(enginePayload);
  });

  afterEach(() => {
    Reflect.deleteProperty(navigator, "clipboard");
  });

  it("compresses text and renders stats, verification, passes, and legend", async () => {
    compress.mockResolvedValue(resultPayload());
    render(<CompressionStudioPanel />);

    expect(
      await screen.findByText(
        "switchboard-studio 0.1.0 · lossless, balanced, aggressive · 2 passes",
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copy output" })).toBeDisabled();

    typeSource("Team meeting notes with filler sentences that can be removed safely.");
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));

    expect(await screen.findByText("120 → 80 estimated tokens")).toBeInTheDocument();
    expect(compress).toHaveBeenCalledWith(
      "Team meeting notes with filler sentences that can be removed safely.",
      { mode: "lossless", tokenBudget: null, keepPhrases: [] },
    );
    expect(
      screen.getByText("33.3% estimated token savings · estimated confidence"),
    ).toBeInTheDocument();
    const statistics = screen.getByRole("list", { name: "Compression statistics" });
    const statRows = within(statistics).getAllByRole("listitem");
    expect(statRows).toHaveLength(3);
    expect(within(statRows[0]).getByText("Characters")).toBeInTheDocument();
    expect(within(statRows[0]).getByText("200 → 140")).toBeInTheDocument();
    expect(within(statRows[1]).getByText("Bytes")).toBeInTheDocument();
    expect(within(statRows[1]).getByText("210 → 142")).toBeInTheDocument();
    expect(within(statRows[2]).getByText("Omitted sentences")).toBeInTheDocument();
    expect(within(statRows[2]).getByText("3")).toBeInTheDocument();

    const checklist = screen.getByRole("list", { name: "Verification checklist" });
    const rows = within(checklist).getAllByRole("listitem");
    expect(rows).toHaveLength(4);
    expect(within(rows[0]).getByText("Anchors preserved")).toBeInTheDocument();
    expect(within(rows[0]).getByText("Pass")).toBeInTheDocument();
    expect(within(rows[1]).getByText("Numbers preserved")).toBeInTheDocument();
    expect(within(rows[2]).getByText("Identifiers preserved")).toBeInTheDocument();
    expect(within(rows[3]).getByText("JSON valid")).toBeInTheDocument();
    expect(within(rows[3]).getByText("Not checked")).toBeInTheDocument();

    const notes = screen.getByRole("list", { name: "Verification notes" });
    expect(within(notes).getByText("No protected anchors changed.")).toBeInTheDocument();
    expect(within(notes).getByText("All numbers retained.")).toBeInTheDocument();

    const passes = screen.getByRole("list", { name: "Applied passes" });
    expect(within(passes).getByText("whitespace-collapse")).toBeInTheDocument();
    expect(within(passes).getByText("sentence-trim")).toBeInTheDocument();
    expect(screen.getByText("ACE = anchors, constraints, examples")).toBeInTheDocument();
    expect(screen.getByText("Kept anchors; dropped filler.")).toBeInTheDocument();
    expect(screen.queryByText(/Paste text above/)).not.toBeInTheDocument();
  });

  it("rejects empty input without calling the engine", async () => {
    render(<CompressionStudioPanel />);
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Enter some text to compress.");
    expect(compress).not.toHaveBeenCalled();
    expect(screen.queryByText(/Paste text above/)).not.toBeInTheDocument();
  });

  it("surfaces engine errors, invalid budgets, and non-error rejections", async () => {
    compress.mockResolvedValueOnce(resultPayload());
    render(<CompressionStudioPanel />);
    typeSource("Some long prompt text.");
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));
    await screen.findByText("120 → 80 estimated tokens");

    compress.mockRejectedValueOnce(new Error("compressor offline"));
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("compressor offline");
    expect(screen.queryByText("120 → 80 estimated tokens")).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Token budget"), { target: { value: "not-a-number" } });
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));
    expect(
      await screen.findByText("Token budget must be a whole number greater than zero."),
    ).toBeInTheDocument();
    expect(compress).toHaveBeenCalledTimes(2);

    fireEvent.change(screen.getByLabelText("Token budget"), { target: { value: "" } });
    compress.mockRejectedValueOnce("network down");
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));
    expect(await screen.findByText("Compression failed.")).toBeInTheDocument();
    expect(compress).toHaveBeenCalledTimes(3);
  });

  it("renders results without engine metadata when the info command fails", async () => {
    engineInfo.mockRejectedValueOnce(new Error("info unavailable"));
    compress.mockResolvedValue(resultPayload());
    render(<CompressionStudioPanel />);

    typeSource("Prompt text that compresses fine.");
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));

    expect(await screen.findByText("120 → 80 estimated tokens")).toBeInTheDocument();
    expect(screen.queryByText(/switchboard-studio/)).not.toBeInTheDocument();
  });

  it("copies the compressed output and reports clipboard failures", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    compress.mockResolvedValue(resultPayload({
      compressedText: "Text whose compressed form is copied.",
      compressedBytes: 210,
      passesApplied: [],
      omittedSentences: 0,
      legend: null,
      verification: {
        anchorsPreserved: true, numbersPreserved: true, identifiersPreserved: true,
        jsonValid: null, checks: ["preservation:byte_identical", "budget:not_requested"],
      },
    }));
    render(<CompressionStudioPanel />);

    typeSource("Text whose compressed form is copied.");
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));
    await screen.findByText("120 → 80 estimated tokens");

    fireEvent.click(screen.getByRole("button", { name: "Copy output" }));
    expect(await screen.findByText("Copied compressed text to clipboard.")).toBeInTheDocument();
    expect(writeText).toHaveBeenCalledWith("Text whose compressed form is copied.");

    Reflect.deleteProperty(navigator, "clipboard");
    fireEvent.click(screen.getByRole("button", { name: "Copy output" }));
    expect(
      await screen.findByText("Clipboard is unavailable in this environment."),
    ).toBeInTheDocument();

    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: vi.fn().mockRejectedValue("denied") },
      configurable: true,
    });
    fireEvent.click(screen.getByRole("button", { name: "Copy output" }));
    expect(await screen.findByText("Copy failed.")).toBeInTheDocument();
  });

  it("blocks copy for old or over-budget results and clears stale output", async () => {
    compress.mockResolvedValueOnce(resultPayload());
    render(<CompressionStudioPanel />);
    typeSource("Never publish.");
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));
    expect(await screen.findByText("Verified preservation is unavailable. Copying is disabled.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copy output" })).toBeDisabled();
    compress.mockResolvedValueOnce(resultPayload({
      passesApplied: [], omittedSentences: 0, legend: null,
      verification: {
        anchorsPreserved: true, numbersPreserved: true, identifiersPreserved: true,
        jsonValid: null, checks: ["preservation:byte_identical", "budget:exceeded"],
      },
    }));
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));
    expect(await screen.findByText(/Estimated budget exceeded/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copy output" })).toBeDisabled();
    typeSource("Different prompt");
    expect(screen.queryByText(/Estimated budget exceeded/)).not.toBeInTheDocument();
  });

  it("switches modes and forwards budget and keep phrases", async () => {
    compress.mockResolvedValue(resultPayload({ mode: "aggressive" }));
    render(<CompressionStudioPanel />);

    expect(screen.getByText(/Preserves prompt bytes/)).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "Lossless" })).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "Balanced" })).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Compression mode"), {
      target: { value: "aggressive" },
    });
    expect(screen.getByText(/identifier aliases and lossy transformations are disabled/)).toBeInTheDocument();

    typeSource("Unstructured notes.");
    fireEvent.change(screen.getByLabelText("Token budget"), { target: { value: "150" } });
    fireEvent.change(screen.getByLabelText("Keep phrases"), {
      target: { value: "rollback, incident-42, rollback" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));

    await screen.findByText("120 → 80 estimated tokens");
    expect(compress).toHaveBeenCalledWith("Unstructured notes.", {
      mode: "aggressive",
      tokenBudget: 150,
      keepPhrases: ["rollback", "incident-42"],
    });
  });

  it("shows a loading state, then handles results without legend or savings", async () => {
    let resolveCompression: (value: CompressionResult) => void = () => undefined;
    compress.mockImplementationOnce(
      () =>
        new Promise<CompressionResult>((resolve) => {
          resolveCompression = resolve;
        }),
    );
    render(<CompressionStudioPanel />);

    typeSource("Pending text");
    fireEvent.click(screen.getByRole("button", { name: "Compress" }));

    expect(screen.getByRole("button", { name: "Compressing…" })).toBeDisabled();
    expect(screen.getByText("Compressing text…")).toBeInTheDocument();

    await act(async () => {
      resolveCompression(
        resultPayload({
          estimatedTokenSavingsPercent: null,
          legend: null,
          passesApplied: [],
          verification: {
            anchorsPreserved: false,
            jsonValid: false,
            numbersPreserved: false,
            identifiersPreserved: false,
            checks: [],
          },
        }),
      );
    });

    expect(screen.getByText("Savings unavailable · estimated confidence")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Compress" })).toBeEnabled();
    expect(screen.queryByRole("list", { name: "Applied passes" })).not.toBeInTheDocument();
    expect(screen.queryByText("Legend")).not.toBeInTheDocument();
    expect(screen.queryByRole("list", { name: "Verification notes" })).not.toBeInTheDocument();
    const checklist = screen.getByRole("list", { name: "Verification checklist" });
    expect(within(checklist).getAllByText("Fail")).toHaveLength(4);
  });
});
