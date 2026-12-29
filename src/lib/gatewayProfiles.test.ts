import { describe, expect, it } from "vitest";
import {
  emptyGatewayProfileLocalState,
  gatewayDoctorSummary,
  gatewayProfileGovernanceIssues,
  gatewayProfileGovernanceIssuesFor,
  gatewayProfileConfigPreview,
  gatewayProfileLifecycleIssues,
  gatewayProfileLifecycleSummary,
  gatewayProfileStatus,
  gatewayProfiles,
  gatewayReadinessSummary,
  parseGatewayProfileLocalState,
  type GatewayProfile,
} from "./gatewayProfiles";

describe("gatewayProfiles", () => {
  it("declares boundaries, disclosure, Doctor evidence, and cleanup for every profile", () => {
    expect(gatewayProfiles).toHaveLength(4);
    for (const profile of gatewayProfiles) {
      expect(profile.disclosure).not.toHaveLength(0);
      expect(profile.privacyCaveat).not.toHaveLength(0);
      expect(profile.requiredEvidence.length).toBeGreaterThan(0);
      expect(profile.doctorChecks.length).toBeGreaterThan(0);
      expect(profile.rollbackGuidance).not.toHaveLength(0);
      expect(profile.offModeGuidance).not.toHaveLength(0);
    }
  });

  it("passes the trust-boundary governance contract for the shipped registry", () => {
    expect(gatewayProfileGovernanceIssuesFor(gatewayProfiles)).toEqual([]);
  });

  it("rejects unsafe profile metadata without contacting a gateway", () => {
    const invalid = {
      ...gatewayProfiles[2],
      id: "unsafe-profile",
      trafficBoundary: "remote" as const,
      disclosure: "",
      setupGuidance: "Configure manually",
      rollbackGuidance: "Do the thing",
      supportedClients: [],
      doctorChecks: [{ label: "", evidence: "" }],
    } as unknown as GatewayProfile;
    const issues = gatewayProfileGovernanceIssues(invalid);
    expect(issues).toEqual(expect.arrayContaining([
      "unsafe-profile: disclosure must not be empty",
      "unsafe-profile: supportedClients must contain at least one client",
      "unsafe-profile: every Doctor check needs a label and evidence description",
      "unsafe-profile: remote profiles must disclose the remote trust boundary",
      "unsafe-profile: routing profiles must document how routing is restored",
    ]));
    expect(issues.some((issue) => issue.includes("secret handling"))).toBe(true);
  });

  it("rejects incomplete lifecycle evidence and keeps guided profiles non-automated", () => {
    const invalid = {
      ...gatewayProfiles[0],
      lifecycle: {
        automationEnabled: true,
        stages: gatewayProfiles[0].lifecycle.stages.slice(0, 2),
      },
    } as GatewayProfile;
    const issues = gatewayProfileLifecycleIssues(invalid);
    expect(issues).toEqual(expect.arrayContaining([
      "litellm-local-cache: lifecycle must declare exactly 7 stages",
      "litellm-local-cache: non-managed profiles may not enable lifecycle automation",
    ]));
    expect(gatewayProfileLifecycleSummary(gatewayProfiles[0])).toContain(
      "automation is gated at apply",
    );
  });

  it("flags duplicate profile ids in a registry", () => {
    expect(gatewayProfileGovernanceIssuesFor([gatewayProfiles[0], gatewayProfiles[0]])).toContain(
      "litellm-local-cache: duplicate profile id",
    );
  });

  it("renders redacted readiness without promoting local evidence to live status", () => {
    expect(gatewayReadinessSummary({
      profileId: "litellm-local-cache",
      configuration: [{ label: "URL", environmentVariable: "LITELLM_BASE_URL", present: true }],
      credentials: [{ label: "Key", environmentVariable: "LITELLM_API_KEY", present: false }],
      connectivity: { attempted: false, status: "not-run", detail: "No connectivity preflight was run." },
      live: false,
      guidance: "Advisory only.",
    })).toContain("values redacted");
  });

  it("keeps remote routing profiles explicitly disclosed and non-managed", () => {
    const remote = gatewayProfiles.filter((profile) => profile.trafficBoundary === "remote");
    expect(remote.map((profile) => profile.id)).toEqual([
      "langfuse-export",
      "cloudflare-ai-gateway",
      "kong-enterprise-gateway",
    ]);
    expect(remote.every((profile) => profile.disclosure.length > 30)).toBe(true);
    expect(remote.every((profile) => profile.state === "guided" || profile.state === "gated")).toBe(true);
  });

  it("marks guided and gated profiles without implying setup was applied", () => {
    expect(gatewayProfileStatus(gatewayProfiles[0])).toMatchObject({
      label: "Guided setup",
      actionable: true,
    });
    expect(gatewayProfileStatus(gatewayProfiles[3])).toMatchObject({
      label: "Gated",
      actionable: false,
    });
  });

  it("keeps future detected and unsupported states non-actionable", () => {
    const detected = { ...gatewayProfiles[0], state: "detected" } as GatewayProfile;
    const unsupported = { ...gatewayProfiles[0], state: "unsupported" } as GatewayProfile;
    expect(gatewayProfileStatus(detected)).toMatchObject({
      label: "Detected",
      actionable: false,
    });
    expect(gatewayProfileStatus(unsupported)).toMatchObject({
      label: "Unsupported",
      actionable: false,
    });
  });

  it("creates content-free preview and local Doctor evidence state", () => {
    const profile = gatewayProfiles[2];
    expect(gatewayProfileConfigPreview(profile)).toContain("not applied");
    expect(gatewayProfileConfigPreview(profile)).toContain("<set-outside-switchboard>");
    expect(gatewayDoctorSummary(profile, emptyGatewayProfileLocalState())).toContain("no endpoint");
    expect(parseGatewayProfileLocalState("not-json")).toEqual(emptyGatewayProfileLocalState());
  });
});

describe("gateway governance and persistence boundaries", () => {
  it("rejects missing stages, duplicated labels, incomplete evidence and unsafe local routing", () => {
    const p = gatewayProfiles[0];
    expect(gatewayProfileLifecycleIssues({ ...p, lifecycle: undefined } as unknown as GatewayProfile)).toContain("litellm-local-cache: lifecycle stages must be declared");
    const duplicate = { ...p, lifecycle: { automationEnabled: true, stages: [
      { ...p.lifecycle.stages[0], label: "", evidence: "" }, p.lifecycle.stages[0], ...p.lifecycle.stages.slice(2)
    ] } };
    expect(gatewayProfileLifecycleIssues(duplicate)).toEqual(expect.arrayContaining([
      expect.stringContaining("must follow"), expect.stringContaining("duplicate ids"),
      expect.stringContaining("label and evidence"), expect.stringContaining("every lifecycle stage to be available"),
    ]));
    expect(gatewayProfileGovernanceIssues({ ...p, state: "managed", requiredEvidence: [], doctorChecks: [], canModifyProviderRouting: true })).toEqual(expect.arrayContaining([
      expect.stringContaining("managed profiles must have automationEnabled"),
      expect.stringContaining("requiredEvidence"), expect.stringContaining("doctorChecks"),
      expect.stringContaining("local profiles may not modify provider routing"),
    ]));
  });
  it("normalizes malformed local state and bounds old evidence receipts", () => {
    expect(parseGatewayProfileLocalState(null)).toEqual(emptyGatewayProfileLocalState());
    expect(parseGatewayProfileLocalState('{"version":2,"profiles":{}}')).toEqual(emptyGatewayProfileLocalState());
    expect(parseGatewayProfileLocalState('{"version":1,"profiles":null}')).toEqual(emptyGatewayProfileLocalState());
    expect(parseGatewayProfileLocalState('{"version":1,"profiles":{},"reviewedChecks":null,"receipts":42}')).toEqual(emptyGatewayProfileLocalState());
    const receipts = Array.from({length: 40}, (_, i) => ({ id: String(i) }));
    expect(parseGatewayProfileLocalState(JSON.stringify({version: 1, profiles: {}, reviewedChecks: {}, receipts})).receipts).toHaveLength(30);
  });
  it("keeps local preview free of routing and secrets", () => {
    const p = gatewayProfiles[0];
    expect(gatewayProfileConfigPreview(p)).toContain("No provider routing is changed");
    expect(gatewayProfileConfigPreview(p)).toContain("No profile secret");
    expect(gatewayDoctorSummary(p, {
      ...emptyGatewayProfileLocalState(), reviewedChecks: {[p.id]: ["a"]}
    })).toContain("1/3");
  });
  it("only reports automation when lifecycle evidence is complete", () => {
    const p = gatewayProfiles[0];
    const stages = p.lifecycle.stages.map(s => ({ ...s, state: "available" as const }));
    expect(gatewayProfileLifecycleSummary({ ...p, lifecycle: { stages, automationEnabled: false } })).toContain("no live setup");
    expect(gatewayProfileLifecycleSummary({ ...p, lifecycle: { stages, automationEnabled: true } })).toContain("Managed lifecycle evidence is complete");
  });
});
