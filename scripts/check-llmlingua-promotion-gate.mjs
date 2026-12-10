#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";

const root = process.cwd();

const requiredSignals = [
  {
    label: "LLMLingua-2 requirements",
    file: "docs/llmlingua-2-requirements.md",
    needles: [
      "microsoft/LLMLingua",
      "MIT",
      "npm run check:llmlingua-promotion-gate",
      "live provider-routing",
    ],
  },
  {
    label: "local sidecar adapter contract",
    file: "src/lib/llmlinguaAdapter.ts",
    needles: [
      "LLMLINGUA_LIVE_ROUTING_ENABLED = false",
      "buildLlmlinguaCompressRequest",
      "applyLlmlinguaCompressResponse",
      "force_tokens",
    ],
  },
  {
    label: "engine registry keeps the engine gated",
    file: "src/lib/optimizationEngines.ts",
    needles: [
      '{ id: "llmlingua-2", label: "LLMLingua-2", status: "blocked", activationMode: "experimental"',
    ],
  },
  {
    label: "readiness contract",
    file: "src-tauri/src/optimization_addons_readiness.rs",
    needles: ['"llmlingua-2"', "LLMLINGUA_2_EXECUTABLE", "LLMLINGUA_2_PATH"],
  },
  {
    label: "max compression still excludes the engine",
    file: "src/lib/maxCompressionActivation.ts",
    needles: ["MAX_COMPRESSION_EXCLUDED_ENGINE_IDS", '"llmlingua-2"'],
  },
];

function fail(message) {
  console.error(`llmlingua promotion gate check failed: ${message}`);
  process.exit(1);
}

for (const signal of requiredSignals) {
  const absolute = path.join(root, signal.file);
  if (!fs.existsSync(absolute)) {
    fail(`missing ${signal.file}`);
  }
  const contents = fs.readFileSync(absolute, "utf8");
  for (const needle of signal.needles) {
    if (!contents.includes(needle)) {
      fail(`${signal.label} missing needle ${needle} in ${signal.file}`);
    }
  }
}

const adapterSource = fs.readFileSync(
  path.join(root, "src/lib/llmlinguaAdapter.ts"),
  "utf8",
);
for (const forbidden of ["fetch(", "XMLHttpRequest", "require(\"http"]) {
  if (adapterSource.includes(forbidden)) {
    fail(`adapter must not perform network I/O directly: found ${forbidden}`);
  }
}

if (fs.existsSync(path.join(root, "third_party/llmlingua"))) {
  fail("upstream LLMLingua code must not be vendored; use the local sidecar boundary");
}

const fixturePath = path.join(root, "fixtures/llmlingua-promotion-evidence.json");
if (!fs.existsSync(fixturePath)) {
  fail("missing fixtures/llmlingua-promotion-evidence.json");
}
const fixture = JSON.parse(fs.readFileSync(fixturePath, "utf8"));
if (fixture.activation?.liveProviderRouting !== false) {
  fail("LLMLingua-2 promotion fixture must keep liveProviderRouting false");
}
if (fixture.activation?.status !== "blocked") {
  fail("LLMLingua-2 promotion fixture must record a blocked status");
}
if (fixture.upstream?.vendoredUpstreamCode !== false) {
  fail("LLMLingua-2 promotion fixture must record that no upstream code is vendored");
}
if (fixture.upstream?.license !== "MIT") {
  fail("LLMLingua-2 promotion fixture must record the MIT upstream license");
}
for (const gate of fixture.gates ?? []) {
  if (typeof gate.id !== "string" || !gate.id.trim()) {
    fail("LLMLingua-2 promotion fixture has an invalid gate id");
  }
  if (gate.passed !== false) {
    fail(`gate ${gate.id} must stay unpassed until evidence exists`);
  }
}

console.log(
  JSON.stringify(
    {
      ok: true,
      engine: "llmlingua-2",
      upstream: fixture.upstream.repo,
      license: fixture.upstream.license,
      activation: "blocked",
      liveProviderRouting: "disabled",
      gates: (fixture.gates ?? []).map((gate) => gate.id),
    },
    null,
    2,
  ),
);
