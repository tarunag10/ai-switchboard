# AI Switchboard repository audit — 2026-12-28

Scope: `tarunag10/ai-switchboard` at `0.0.2` (default branch `main`, commit `9358f78`),
audited on a Linux x86_64 host (Ubuntu 24.04, Rust 1.96.0, Node 26.15.1).

## 1. Architecture map

| Layer | Location | Size | Responsibility |
| --- | --- | --- | --- |
| Desktop shell (Tauri v2) | `src-tauri/src/lib.rs` (3,996 lines) | 190 `#[tauri::command]` handlers | Window/tray lifecycle, plugin wiring (single-instance, autostart, updater, notification, dialog, deep-link), IPC surface |
| App state | `src-tauri/src/state.rs` (5,132 lines), `state/` | largest module | Runtime status, mode switching, lifecycle, storage/bootstrap state |
| Tool manager | `src-tauri/src/tool_manager.rs` (5,087 lines) + `tool_manager/*.rs` | 20 tools | Managed Python runtime (python-build-standalone), Headroom venv, RTK, MarkItDown, Ponytail, Caveman, LeanCTX, proxy runtime, repo-memory MCP |
| Local proxy / intercept | `src-tauri/src/proxy_intercept.rs` (3,694 lines) | — | Loopback intercept on `127.0.0.1:6767` forwarding to Headroom backend on dynamic port, session auth, streaming |
| Client adapters | `client_adapters.rs`, `client_detection.rs`, `client_managed_config.rs` (1,220), `client_connectors.rs`, `client_integrations.rs` (1,375) | — | Detect + reversibly configure Claude Code, Codex, Gemini CLI, OpenCode, Cursor, Windsurf, Aider, Continue, Goose, Qwen, Amazon Q, Zed, Grok |
| Doctor / cleanup | `doctor.rs` (1,388), `client_cleanup.rs`, `dedicated_cleanup_rollback.rs`, `rollback_commands.rs` | — | Repair flows, footprint inventory, guarded rollback, uninstall cleanup |
| Repo Intelligence | `repo_intelligence.rs` (6,172 lines), `repo_intelligence_commands.rs`, `scripts/repo-intelligence.mjs` | — | Read-only repo index, context packs, agent handoffs, repo-memory MCP |
| Analytics / savings | `analytics.rs`, `activity_facts.rs` (1,921), `token_xray.rs`, `pricing.rs` (4,658), `optimization/*`, `learning_commands.rs` | — | Token X-Ray, daily briefing, savings attribution, model routing evidence, prompt-cache metrics |
| Platform / runtime dist | `runtime_distribution.rs` (573), `keychain.rs`, `device.rs`, `storage.rs`, `logging.rs`, `external_open.rs`, `process_runner.rs`, `backend_port.rs` | — | Download pins, secrets, paths, subprocess execution |
| Native CLI | `crates/switchboard-core`, `switchboard-runtime`, `switchboard-cli` | 3 crates | Cross-platform `switchboard` CLI (repo-intelligence, harness, router, optimize) |
| Node CLI | `bin/switchboard.mjs` + 182 scripts | 138 npm scripts | Planning surfaces, gates, benchmarks, release evidence |
| Frontend | `src/` (77 non-test `.tsx` components + ~99 `src/lib` modules) | React 19 + Vite + recharts | Tray app shell, 12+ views (`TrayApp.tsx` is a 4,847-line god file), launcher, settings |
| Machine contracts | `connectors/manifest.json`, `schemas/connector.schema.json`, `src-tauri/capabilities/default.json`, `docs/release-truth.json` | — | Connector lifecycle, capability allowlist, release truth |

## 2. Feature inventory (status verified by reading code/tests)

| Area | User-facing surface | Status |
| --- | --- | --- |
| Modes | Full optimization / Headroom only / RTK only / Off, requested vs active mode | Implemented (`state.rs`, `masterActivation.ts`) |
| Routing | Claude Code + Codex managed routing through local intercept; Gemini/OpenCode limited adapters; Aider/Continue/Qwen/Amazon Q/Zed sidecar markers | Implemented with lifecycle gates (`connectors/manifest.json`) |
| Headroom runtime | Managed standalone Python 3.12, pinned `headroom-ai==0.27.0`, venv, bootstrap, in-place upgrade + rollback | Implemented; pins in `runtime_distribution.rs` |
| RTK | Pinned `rtk 0.42.4` install, shell hooks, presets, gain parsing | Implemented |
| Add-ons | MarkItDown, Ponytail, Caveman (+Compact Chinese), LeanCTX, LLMLingua-2, pxpipe, semantic cache | Implemented; promotion gates in `src/lib/*PromotionGate.ts` |
| Doctor | Repairs Headroom reachability, client config, RTK hooks, Codex oversized-turn preflight, repo index, repo-memory MCP, managed connectors; timeline | Implemented (`doctor.rs`) |
| Rollback Center | Footprint inventory, previews, guarded undo-all, allowlisted native restore rows | Implemented (`dedicated_cleanup_rollback.rs`) |
| Token X-Ray / Briefing | Content-free session analysis, daily briefing history (365d), secret-free export | Implemented (`analytics.rs`, `token_xray.rs`) |
| Savings attribution | Measured / estimated / inferred ledger with confidence labels | Implemented (`activity_facts.rs`, `savings*`) |
| Repo Intelligence | Index, packs, manifests, agent handoffs (`--start-session`), MCP server | Implemented (`repo_intelligence.rs`) |
| Repo Memory MCP | Descriptor + lifecycle status + Doctor repair | Implemented; long-running supervision still roadmap |
| Agent Memory | Snapshot, compaction preview/apply/rollback, session handoff | Implemented (`agent_memory_commands.rs`) |
| Workbench / Router | Codex command catalog, workbench sessions, model routing experiments, inference endpoints, gateway profiles, semantic cache | Implemented (`workbench_kernel/`, `inference_endpoint/`) |
| CLI | `switchboard repo-intelligence|harness|workbench|router|optimize` (Node) + native Rust CLI | Implemented (`bin/switchboard.mjs`, `crates/switchboard-cli`) |
| Onboarding | Launcher steps (client setup → install → proxy verify → post-install), master activation | Implemented |
| Settings | Connectors, Headroom advanced, upstream, provider auth, release readiness, transfer, uninstall | Implemented |
| Autostart / tray | Menu-bar/tray shell, login item | Implemented (macOS LaunchAgent / plugin autostart) |
| App updates | Updater plugin + update notifications | Implemented (macOS-signed releases only today) |

Source hygiene: `grep -rn 'TODO|FIXME|unimplemented!|todo!' src-tauri/src src crates bin` → **0 hits**.

## 3. Bugs / risks found (evidence-based)

| # | Severity | Finding | Evidence | Action |
| --- | --- | --- | --- | --- |
| 1 | Blocker (Linux) | `beforeBundleCommand` runs `scripts/prepare-codex-probe-helper-app.sh`, which hard-exits `1` on non-Darwin → `tauri build` cannot bundle on Linux | `tauri.conf.json`, `scripts/prepare-codex-probe-helper-app.sh:16-19` | Fixed: `src-tauri/tauri.linux.conf.json` overrides `beforeBundleCommand`, targets deb/AppImage |
| 2 | High (Linux) | Release builds on Linux hit the non-macOS keychain stub: reads return `None`, writes return `Err("…only implemented for macOS…")` | `src-tauri/src/keychain.rs` (old `cfg(all(not(debug_assertions), not(target_os = "macos")))` module) | Fixed: Linux Secret Service (`secret-tool`) backend + 0600 file fallback + test |
| 3 | High (Linux) | Headroom install pinned a single macOS wheel URL (`cp310-abi3-macosx_11_0_arm64`) for all platforms | `runtime_distribution.rs:22-25`, used by `tool_manager.rs:822` and `tool_manager/headroom_runtime.rs:638` | Fixed: per-platform wheel picker with pinned manylinux_2_28 wheels + sha256 + matrix test |
| 4 | High (Linux portability) | `codex_npm_fs::require_safe_metadata` rejected any group-writable file (`mode & 0o6022`), which collides with the umask 002 default on Fedora/Ubuntu user-private-group desktops → normal `npm install` trees fail integrity checks | `workbench_kernel/codex_npm_fs.rs:379-394`; reproduced with `umask 0002` on this host | Fixed: group-write tolerated only when gid == caller primary gid on Linux; setuid/setgid/world-write still rejected; test added |
| 5 | Medium | `check:deployment` fails because the rewritten `docs/install.md` lost three deployment-doc signals (`Mac-AI-Switchboard_<version>.dmg`, `Download AI Switchboard for Mac`, `compatibility note visible`) | `scripts/check-deployment-readiness.mjs:254-258` vs `docs/install.md` | Fixed by restoring the compatibility-filename note in `docs/install.md` |
| 6 | Medium | Test suite is not safe under parallel execution: telemetry tests share process-global HOME/DB isolation → cascade poison; `process_runner::tests::streaming_runner_rejects_retained_output_above_the_bound` flakes under CPU load | Verified: parallel `cargo test` → 45 failures; `--test-threads=1` and isolated runs pass | Standardize on serial (`npm run test:desktop`, nextest or `--test-threads=1`); documented |
| 7 | Medium | `check:governance` shells out to `cargo` without the environment that supplies `pkg-config`; fails in any environment missing Tauri dev headers, hiding the real governance result | `scripts/check-governance-docs.mjs` / `package.json` `check:governance` | Documented; CI installs the -dev packages so it is green there |
| 8 | Medium | Product strings hard-code "Mac"/"Mac AI Switchboard" in runtime error copy, logging path, and storage dir (`~/.local/share/Mac AI Switchboard` on Linux) | `startup_error.rs:84,129`, `logging.rs:204-209`, `storage.rs:7` | Partially addressed (Linux docs describe actual paths); full rename needs a migration plan (see §4) |
| 11 | Medium (Linux) | Editor config roots for Cursor/Windsurf were macOS-only (`~/Library/Application Support/...`) in detection, sidecar routing files, footprint, and uninstall targets | `client_paths.rs`, `client_detection.rs:386-392,724-729`, `cursor_native.rs:52-56`, `switchboard_identity.rs:151-159` | Fixed: `cursor_config_root()` / `windsurf_config_root()` map to `~/.config/<App>` on Linux; tests are platform-aware |
| 9 | Low | God files: `src/app/TrayApp.tsx` 3,494 lines, `state.rs` 527 (+6 impl modules), `tool_manager.rs` 621 (+6 impl modules), `repo_intelligence.rs` 314 (+10 submodules), `pricing.rs` 207 (+6 submodules), `lib.rs` 760 (+helpers/tray setup/tests modules) | `benchmarks/god-file-registry-report.json` | **P3.4 landed 2026-12-28:** `model_routing.rs` 891 → 25-line facade + `model_routing/{policy,evidence,routing,helpers}.rs` (≤319); `model_routing_tests.rs` 554 → 17 + `model_routing_tests/{routing,evidence}.rs` (≤358); `telemetry_store.rs` 451 → 342 + `telemetry_store/schema.rs`; `telemetry_store_tests.rs` 751 → 13 + `telemetry_store_tests/{store,evidence,export,metrics}.rs` (≤367); `router_shadow.rs` 1,722 → 222 + `router_shadow/{model,completion,schema,decision_store,load,support}.rs` (≤422); `router_shadow_tests.rs` 890 → 122 + 3 test modules (≤346); `model_routing_evidence.rs` 722 → 109 + `{evidence,references}.rs` (≤360). Watchlist retired except `TrayApp.tsx`. TrayApp extracted `deriveTrayRuntimeHealth` into `src/lib/trayRuntimeHealth.ts` (3,661 → 3,507). `state.rs` 5,179 → 527-line module + `state/app_state_{core,upgrade,runtime,cache,savings,pricing}.rs` (≤556) with tests moved to `state_tests.rs`; `tool_manager.rs` 5,091 → 621 + `tool_manager/impl_{core,bootstrap,upgrade,recovery,inplace,mcp}.rs` (≤430) with tests in `tool_manager_tests.rs`. **Pass 2 (same day):** `repo_intelligence.rs` 6,172 → 314 + 10 submodules (≤426) and `repo_intelligence_tests/*` (6); `pricing.rs` 4,658 → 207 + 6 submodules (≤430) and `pricing_tests/*` (6); `lib.rs` 4,140 → 760 + `runtime_helpers.rs`, `tray_setup.rs`, `lib_tests/*` (6); `client_adapters_tests.rs` 5,248 → 250 + 13 part modules. `state_tests.rs` (2,588) split into 6 part modules and `tool_manager_tests.rs` (2,237) into 6 part modules; TrayApp lifetime-savings derivation extracted to `src/lib/trayLifetimeSavings.ts` (+tests; TrayApp 3,494). **Next:** further `TrayApp.tsx` extraction and the remaining >1.5k modules (`proxy_intercept.rs`, `state/savings.rs`, `activation_commands.rs`, `inference_endpoint/registry.rs`, `models.rs`, `src/lib/repoIntelligence.ts`). |
| 10 | Low | `check:release-ready` / release scripts are macOS-artifact shaped (DMG, codesign, notarization); no Linux release path existed | `.github/workflows/release-macos.yml`, `scripts/build-macos-dmg.sh` | Fixed: Linux build script, workflow, and bundle gate added |

## 4. Prioritized modifications

Implemented in this pass are marked **[done]**; the rest are recommendations.

1. **[done]** Linux bundle config (`tauri.linux.conf.json`), desktop entry with `x-scheme-handler/headroom`, deb + AppImage targets.
2. **[done]** Linux keychain backend with `secret-tool` + owner-only file fallback.
3. **[done]** Per-platform Headroom wheel pins for Linux x86_64/aarch64.
4. **[done]** Linux autostart: plugin app name `ai-switchboard` + XDG `.desktop` status in runtime status payload.
5. **[done]** `codex_npm_fs` group-write policy for umask-002 desktops.
6. **[done]** Linux build script `scripts/build-linux.sh`, `release-linux.yml` workflow, Linux CI job, `check:linux-bundle` gate.
7. **[done]** `docs/linux.md` (install, paths, parity matrix, uninstall), Linux sections in `README.md`, `docs/install.md`, `docs/platform-support.md`.
8. **[done]** Linux Doctor checks: XDG autostart registration, `xdg-open` availability, Secret Service availability (with file-fallback note), WebKitGTK runtime presence, AppImage vs deb install detection.
9. **[done]** Linux cleanup parity: uninstall removes the XDG autostart entry, app data dir, WebKitGTK data/cache, and log dir; Rollback Center "login item" row resolves to the XDG entry on Linux.
10. **[done]** Editor config roots (`~/.config/Cursor`, `~/.config/Windsurf`, `~/.config/Code`) resolve per-platform in detection, sidecar routing, footprint, uninstall and backup paths (see finding 11).
11. **[done]** Per-platform storage dir (`~/.local/share/ai-switchboard` on Linux, `~/Library/Application Support/AI Switchboard` on macOS) via `storage::APP_STORAGE_DIR_NAME`; `app_data_dir()` migrates from the previous `Mac AI Switchboard` directory and the older `Headroom` directory (copy-preserve-legacy with `config/migrations.json`), footprint/cleanup lists include both legacy dirs, docs updated, and storage tests added.
12. **[done]** `scripts/check-cargo-toolchain.mjs` preflight runs at the head of `check:governance`: it verifies `cargo`, `pkg-config`, `webkit2gtk-4.1/4.0` and `gtk+-3.0` and prints actionable fix instructions (including the no-sudo sysroot recipe) instead of letting cargo fail inside a build script.
13. **[done]** `.cargo/config.toml` sets `RUST_TEST_THREADS = "1"` so a bare `cargo test` follows CI's serial ordering for the shared-env telemetry/process tests (CLI `-- --test-threads=N` still overrides); the `process_runner` retained-output test now uses a 15 s timeout so its capture-limit assertion is not load-sensitive.
14. **[done]** P3.4 optimization split landed: all seven `optimization` god/watchlist files are ≤450-line facades over focused submodules (routing policy/evidence/decisions/helpers, telemetry schema + store, router-shadow types/schema/write/read/support, evidence store/references, and their test modules). Registry baselines re-based (godFiles: 25/342/13 lines), four watchlist entries retired, 22 splitModules registered, `benchmarks/god-file-registry-report.json` regenerated; `check:god-file-registry`, `check:god-file-splits`, `check:file-size-budget`, `check:phase3-maintainability`, `check:phase3-routing` pass and 1,550 Rust tests are green. TrayApp.tsx first extraction: runtime-health/callout derivation → `src/lib/trayRuntimeHealth.ts` with 7 unit tests (3,661 → 3,507 lines). **Next:** split `TrayApp.tsx` (views/handlers), `state_tests.rs`, `tool_manager_tests.rs`, and the remaining >1.5k-line modules (`proxy_intercept.rs`, `state/savings.rs`, `activation_commands.rs`, `inference_endpoint/registry.rs`, `models.rs`, `src/lib/repoIntelligence.ts`).
15. **[done]** Platform-aware copy via backend `get_platform_info` (`src-tauri/src/platform_info.rs`) + `src/lib/platformInfo.ts`; all non-test `AI Switchboard for Mac` literals now go through `platformDisplayName()`, `main.tsx` preloads platform info before importing the app module graph, copy-hygiene test enforces the single literal, 4 helper tests added.
16. **[done, updater feed deferred]** `scripts/sign-linux-artifacts.sh` produces detached GPG signatures (`*.asc`, `SHA256SUMS.asc`) when `LINUX_GPG_PRIVATE_KEY`/`LINUX_ARTIFACT_GPG_KEY` are provided; `release-linux.yml` signs, stages and publishes the deb/AppImage/rpm + native CLI to the GitHub Release. Wiring the Tauri updater to a Linux feed remains deferred until a Linux release cadence exists (the updater plugin stays macOS-shaped).

17. **[done]** Production compression engine shipped: SB-Compress (`crates/switchboard-core/src/prompt_compression/` — heuristic token estimator `switchboard-heuristic-v1`, lossless JSON minify, whitespace normalization, repeated-line folding, anchor-guarded extractive sentence selection, reversible identifier alias table, verification evidence) plus the framed `SBZ1` LZ77 + canonical Huffman byte codec (`crates/switchboard-core/src/compression/`). Exposed via Tauri commands (`compress_text`, `estimate_switchboard_tokens`, `get_compression_engine_info`), headless CLI (`--compress-text`, `--compression-mode`, `--token-budget`, `--print-compression-engine-info`) and the Optimization view **Compression Studio** panel, documented in `docs/compression-engine.md` with measured CLI examples (synthetic logs 98.8%, anchored prose 58.9%, pretty JSON 28.6% estimated token savings). Verified by 101 core crate tests (including randomized property tests across modes), 5 command tests, 22 frontend tests and full Rust/Vitest suites; all governance gates green.

## 5. Test inventory (as run on Linux, this host)

- `npx tsc --noEmit` → clean.
- `npx vitest run` → green (full suite, ~133 s).
- `npm run build` → green (Vite, 6.3 s).
- `cargo check --tests` → green.
- `cargo test --lib -- --test-threads=1` → 1519 passed, 0 failed, 1 ignored (final run in `docs/audits/2026-12-28-linux-port.md` §5).
- Governance gates (`check:release-truth`, `check:repo-slug`, `check:app-identity`, `check:branding`, `check:design-system`, `check:ui-wiring`, `check:connectors`, `check:local-only-network`, `check:switchboard-contracts`, `check:repo-intelligence-map`, `check:implementation-plan-master`, `check:deployment`, `check:release-documentation-drift`, `check:local-artifacts`, `check:god-file-registry`, `check:god-file-splits`, `check:file-size-budget`, `check:switchboard-cli`, `check:linux-bundle`, `release:ready`, `check:governance`, `check:phase3-maintainability`, `check:phase3-routing`) → all green on Linux (Tauri dev headers via the userspace sysroot for the cargo-backed checks).
