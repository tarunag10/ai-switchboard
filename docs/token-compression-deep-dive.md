# Token compression deep dive and improvement plan

Date: 2026-12-10. Scope: the `tarunag10/ai-switchboard` checkout at `2ee30471`.

## How this review was done

- Read the product README, architecture, plan ledger, compression design, engine registry, compression profiles, savings attribution, addon readiness, and the promotion-gate scripts.
- Measured the tree with `git ls-files` and `wc -l`.
- Ran two gates as a baseline: `check-comprehensive-compression-plan` and `check-world-class-token-savings-plan`. Both passed before any change.

Measured snapshot:

| Measure | Value |
| --- | --- |
| Tracked files | 1,106 |
| Checkout size (no `node_modules`) | 25 MB |
| Rust source | 134,244 lines |
| TypeScript/TSX in `src/` | 77,787 lines |
| npm scripts | 136 |
| Node check/report scripts | 172 files, 25,234 lines |
| Test files | 170 |
| Markdown files | 136 |

## What is strong

1. **Honest measurement language.** Measured, estimated, and inferred savings are separate types with separate copy. `compressionDashboard.ts` drops empty sources instead of showing zeros as measured.
2. **Reversible control plane.** Modes, Doctor, Rollback Center, and Off-mode cleanup are first-class, not an afterthought.
3. **Gated engines.** Blocked engines cannot be switched on by accident. `filterActivatableOptimizationEngineIds` and the max-compression allowlist both exclude them.
4. **Local-first boundary.** Remote telemetry is off by default, secrets are redacted, and readiness checks only inspect environment variables.

## Findings, highest impact first

### P0 — 1. The install instructions point at a stale repository name

The `README.md` badge, the README clone command, and the `docs/install.md` clone command used the old `mac-ai-switchboard` GitHub slug. The git remote is `tarunag10/ai-switchboard`. A new user who copied the clone command got a redirect or a 404.

Status: fixed. README and install docs now use the real slug, and `npm run check:repo-slug` fails when a doc points at the old name or when the clone command is missing.

### P0 — 2. The gates test strings, not behavior

`check-leanctx-promotion-gate`, `check-pxpipe-promotion-gate`, `check-chonkify-promotion-gate`, and now `check-llmlingua-promotion-gate` pass when source files contain literal needles such as `live_request_routing: false`. A rename breaks the gate with no real regression. A comment, dead code, or a hard-coded value can satisfy it.

Fix: keep needle checks for docs only. Move behavior contracts into the typed modules and assert them with Vitest, as `optimizationEngines.test.ts` already does. That test is the pattern to copy.

### P0 — 3. God files are outside the size budget

`check:file-size-budget` covers `src-tauri/src/optimization`, `agentSessionPacks`, and four components. Outside it:

| File | Lines |
| --- | --- |
| `src-tauri/src/repo_intelligence.rs` | 6,172 |
| `src-tauri/src/client_adapters_tests.rs` | 5,269 |
| `src-tauri/src/state.rs` | 5,132 |
| `src-tauri/src/tool_manager.rs` | 5,085 |
| `src-tauri/src/pricing.rs` | 4,658 |

Fix: extend the budget to every Rust and TypeScript file with a per-file ceiling, plus a registry of current exceptions that can only shrink. Split `repo_intelligence.rs` by surface (index, packs, symbols, persistence) and move inline test modules into `#[path]` test files.

### P1 — 4. Engines have no shared runtime contract

Seven engines exist. Four are blocked or experimental, and each has its own gate, its own readiness path, and its own copy. There is no common `OptimizationEngineAdapter` with prepare, apply, validate, and fail-open.

Fix: define one adapter interface, then make each engine implement it. This change adds that shape for LLMLingua-2 (`src/lib/llmlinguaAdapter.ts`) with protected-span checks and fail-open. The next step is to move leanctx and pxpipe onto the same interface.

### P1 — 5. Add-on savings rows are template deltas

MarkItDown, Ponytail, Caveman, and Compact Chinese report inferred savings from a fixed template delta. They are labelled inferred, which is good, but they still add to the headline compression total.

Fix: keep inferred rows in the source list but exclude them from the headline total, or show them in a separate lane. Promote a row only when a measured counter exists.

### P1 — 6. No verified installable release

The README states the latest GitHub release is `v0.0.0` while source is `0.0.2`, and the `0.0.2` DMG is unverified. Honest, but it means the product has no trusted download.

Fix: finish the macOS evidence for one build and publish it. One verified build is worth more than more source features.

### P2 — 7. Telemetry SDKs ship in a local-first bundle

`@sentry/react` and `@microsoft/clarity` are runtime dependencies. Both are gated by `remoteTelemetryEnabled()` at call time, so they do not send data in local-only mode. They still add bundle weight and a trust question.

Fix: load them with a dynamic `import()` behind the flag, or compile them out in local-only builds. Then state the result in `docs/threat-model.md`.

### P2 — 8. Documentation sprawl

136 Markdown files include dated implementation plans from July and August 2026 that read as current. `docs/plan-status-ledger.md` helps, but nothing marks a plan as finished.

Fix: a status line at the top of every plan (`active`, `done`, `superseded`) and a single index page. Move finished plans under `docs/archive/`.

### P2 — 9. Test mix

170 test files, heavy Rust coverage, and no installed-app end-to-end proof. README admits this gap.

Fix: one packaged launch smoke on a macOS runner. Not a full suite — start the app, check the runtime health endpoint, exit.

## LLMLingua findings

- The described "AI Tokenizer by Microsoft Research" is not a real repository. There is a `microsoft/Tokenizer` repo, but it only implements BPE tokenization for OpenAI models; it does not compress or reduce token usage. `coder/ai-tokenizer` is a third-party fast tokenizer with no Microsoft link.
- The real match is [microsoft/LLMLingua](https://github.com/microsoft/LLMLingua), MIT licensed. It removes low-value tokens from prompts. LLMLingua-2 is a faster BERT-level encoder trained by distillation.
- Compression is lossy. Applied to code, tool JSON, or file paths it can delete syntax and identifiers. For a coding agent that is a correctness risk, not only a quality risk.
- The repo already tracked this engine as blocked. The gap was enforcement and an adapter contract, not awareness.

## What this change adds

| File | Purpose |
| --- | --- |
| `src/lib/llmlinguaAdapter.ts` | Sidecar request builder, protected-span extractor, reply validator, fail-open rules |
| `src/lib/llmlinguaAdapter.test.ts` | Behavior tests, including the blocked-engine contract |
| `scripts/check-llmlingua-promotion-gate.mjs` | Gate: upstream provenance, no vendored code, no direct network I/O, blocked activation |
| `fixtures/llmlingua-promotion-evidence.json` | Provenance and unpassed gate record |
| `docs/integrations/llmlingua-2-adapter.md` | Adapter contract and the upstream name correction |
| `docs/llmlingua-2-requirements.md` | Adds provenance, readiness names, and the gate command |

The gate runs inside `npm run check:comprehensive-compression-plan`, so CI enforces it.

## Suggested order of work

1. Fix the repository slug (P0-1). One commit.
2. Move behavior gates to type-level tests (P0-2). Start with LLMLingua-2 and leanctx.
3. Extend the file-size budget to all files (P0-3).
4. Extract the shared engine adapter and move one engine onto it (P1-4).
5. Publish one verified release (P1-6) before adding engines.
