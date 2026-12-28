import { describe, expect, it } from "vitest";

import { evaluateCursorNativePromotionGate, describeCursorNativeGate } from "./cursorNativeGate";
import { canEnableSemanticCacheV2, describeSemanticCacheV2Policy, semanticCacheV2Policy, buildSemanticCacheNamespaceKey, classifySemanticCacheRequest } from "./semanticCachePolicy";
import { SELECTIVE_ACTIVATION_TOOLS, getActivationTool, normalizeActivationRecovery, validateActivationSelection } from "./activationTools";
import { switchboardRoutingPaths, switchboardMarkerIdVariants, footprintMarkerRecognitionNote } from "./switchboardIdentity";

describe("local safety boundary contracts", () => {
  it("keeps unknown or unsupported Cursor schemas blocked while permitting sidecars", () => {
    for (const assessment of [undefined, null, {
      schemaId: "unknown", supported: false, reason: "Unverified native schema",
      docsUrl: "", surfacesDetected: 1, evidence: [],
    }]) {
      expect(describeCursorNativeGate(assessment)).toMatchObject({
        nativeWritesAllowed: false, sidecarAllowed: true,
      });
      expect(evaluateCursorNativePromotionGate(assessment).verdict).toBe("blocked");
    }
  });

  it("promotes only an explicitly supported native schema assessment", () => {
    const assessment = {
      schemaId: "synthetic-allowlisted-schema", supported: true,
      reason: "Synthetic lifecycle proof", docsUrl: "", surfacesDetected: 1, evidence: ["synthetic"],
    };
    expect(evaluateCursorNativePromotionGate(assessment)).toEqual({
      verdict: "native_promoted",
      summary: "Cursor native schema synthetic-allowlisted-schema is allowlisted.",
    });
  });

  it.each([
    [false, false, false], [true, false, false], [false, true, false], [true, true, true],
  ])("semantic reuse opt-in requires exact-cache=%s and embedding consent=%s", (exactCacheEnabled, embeddingModelConsent, expected) => {
    expect(canEnableSemanticCacheV2({ exactCacheEnabled, embeddingModelConsent })).toBe(expected);
    expect(semanticCacheV2Policy.localOnlyBoundary).toBe(true);
    expect(describeSemanticCacheV2Policy()).toContain("unavailable for live replay");
  });

  it("does not let delimiter-shaped identities collapse independent cache namespaces", () => {
    const a = { provider: "synthetic:p", model: "m", account: "a", workspace: "/repo" };
    const b = { provider: "synthetic", model: "p:m", account: "a", workspace: "/repo" };
    expect(buildSemanticCacheNamespaceKey(a)).not.toBe(buildSemanticCacheNamespaceKey(b));
    expect(buildSemanticCacheNamespaceKey(a)).not.toBe(buildSemanticCacheNamespaceKey({ ...a, account: "other" }));
    expect(buildSemanticCacheNamespaceKey(a)).not.toBe(buildSemanticCacheNamespaceKey({ ...a, workspace: "/other" }));
    expect(classifySemanticCacheRequest({ ...a, prompt: "fictional", exactCacheEligible: true, sensitive: true }))
      .toEqual({ classification: "bypass", reason: "sensitive" });
  });

  it("retrieves each known activation tool without substituting another tool and rejects malformed recovery", () => {
    for (const tool of SELECTIVE_ACTIVATION_TOOLS) {
      expect(getActivationTool(tool.id)).toEqual(tool);
    }
    expect(validateActivationSelection("rtk")).not.toBeNull();
    expect(normalizeActivationRecovery(null)).toBeNull();
    expect(normalizeActivationRecovery({ version: 1, runId: "unexpected" })).toBeNull();
  });

  it("recognises legacy ownership markers and paths without rewriting legacy filenames", () => {
    expect(switchboardMarkerIdVariants("synthetic-mode")).toEqual([
      "ai-switchboard:synthetic-mode", "mac-ai-switchboard:synthetic-mode", "headroom:synthetic-mode",
    ]);
    expect(switchboardRoutingPaths("/synthetic/config/")).toEqual([
      "/synthetic/config/ai-switchboard-routing.md", "/synthetic/config/mac-ai-switchboard-routing.md",
    ]);
    for (const marker of ["ai-switchboard:", "mac-ai-switchboard:", "headroom:"]) {
      expect(footprintMarkerRecognitionNote()).toContain(marker);
    }
  });
});
