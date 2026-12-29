# Linux desktop port — implementation and evidence (2026-12-28)

Host used for verification: Linux 6.8.0 (Ubuntu 24.04 userland), x86_64, 8 cores,
Rust 1.96.0, Node 26.15.1 / npm 12.2.2. The host has no passwordless sudo, so the
Tauri GTK/WebKit/OpenSSL `-dev` packages were unpacked into a userspace sysroot
(`scripts/setup-deb-sysroot.sh` in the `tauri-linux-build` skill); CI installs the
same packages with apt. Nothing in the repository depends on that workaround.

## 1. Gap matrix (what blocked Linux, what now implements it)

| Area | Before | Now | Files |
| --- | --- | --- | --- |
| Bundling | `beforeBundleCommand` ran the macOS-only Codex probe helper script and exited 1 on Linux | `src-tauri/tauri.linux.conf.json` overrides the hook, targets `deb` + `appimage`, disables updater artifacts, sets metadata | `src-tauri/tauri.linux.conf.json` |
| Desktop entry / deep link | none | `src-tauri/linux/ai-switchboard.desktop`: `Exec=mac-ai-switchboard %U`, `Icon=mac-ai-switchboard`, `StartupWMClass=mac-ai-switchboard`, `MimeType=x-scheme-handler/headroom` | `src-tauri/linux/ai-switchboard.desktop`, `tauri.linux.conf.json` (`bundle.linux.deb.desktopTemplate`) |
| Secret storage (release) | non-macOS stub returned `Ok(None)` / `Err("…only implemented for macOS…")` | Secret Service via `secret-tool` (`application=ai-switchboard service=… account=…`) with owner-only file fallback `config/secrets-linux/<service>/<account>` (0700/0600) | `src-tauri/src/keychain.rs` |
| Headroom runtime | single macOS arm64 wheel pin used on every platform | `headroom_wheel_artifact()` picks macOS arm64 (`cp310-abi3-macosx_11_0_arm64`) or Linux `manylinux_2_28_{x86_64,aarch64}` with pinned sha256 | `src-tauri/src/runtime_distribution.rs`, `tool_manager.rs`, `tool_manager/headroom_runtime.rs` |
| Autostart | login-item status read `~/Library/LaunchAgents/*.plist` and `launchctl` only | plugin app name pinned to `ai-switchboard` on Linux → `~/.config/autostart/ai-switchboard.desktop`; runtime status reports that XDG entry (label, path, loaded detail) | `src-tauri/src/lib.rs`, `src-tauri/src/state.rs` |
| Login-item rollback / uninstall | LaunchAgent plist paths only | Linux paths: `~/.config/autostart/ai-switchboard.desktop` (+ legacy `AI Switchboard.desktop`); evidence text is platform-specific | `src-tauri/src/dedicated_cleanup_rollback.rs`, `client_footprint.rs` |
| App-state cleanup | `remove_macos_app_state()` was a no-op on non-macOS | `remove_linux_app_state()` removes XDG autostart, WebKitGTK data (`~/.local/share/<id>`), cache (`~/.cache/<id>`), logs (`~/.local/share/headroom`), keyring entries; managed runtime storage stays for its own row | `src-tauri/src/client_cleanup.rs`, `client_adapters.rs`, `dedicated_cleanup_rollback.rs`, `client_footprint.rs` |
| Codex npm inspection | `mode & 0o6022 != 0` rejected normal 0664/0775 npm files on umask-002 Linux desktops | group-write tolerated only when gid is the caller's primary gid on Linux; setuid/setgid/world-write still rejected | `src-tauri/src/workbench_kernel/codex_npm_fs.rs` (+ test) |
| Doctor | no Linux advisories | adds `linux_xdg_open_missing` (no `xdg-open`) and `linux_autostart_stale` (autostart `Exec=` target missing) | `src-tauri/src/doctor.rs` (+ tests) |
| Packaging scripts | macOS DMG only | `scripts/build-linux.sh` (deb + AppImage → `dist/linux/` + `SHA256SUMS`), `scripts/install-linux.sh` (per-user AppImage install/uninstall), `scripts/check-linux-bundle.mjs` gate | new scripts + `package.json` (`build:linux`, `check:linux-bundle`) |
| CI / Release | macOS workflows only | `release-linux.yml` (x86_64 on ubuntu-22.04, aarch64 on ubuntu-22.04-arm; tests → bundles → check gate → native CLI → artifacts; tag publish job), `ci.yml` runs `check:linux-bundle` | `.github/workflows/` |
| Docs | `platform-support.md` said Linux "Planned" | `docs/linux.md` (requirements, build, install, paths, parity matrix, troubleshooting), Linux sections in `README.md`, `docs/install.md`, `docs/platform-support.md` | docs |
| Locked-doc drift | `check:deployment` failed (missing compatibility-note signals in `docs/install.md`); `check:local-only-network` expected the wheel pin in `tool_manager.rs`; npm-pack contract assumed npm ≤ 11 shape | install doc restored; network gate points at `runtime_distribution.rs` pins; pack contract accepts object-or-array JSON | `docs/install.md`, `scripts/check-local-only-network.mjs`, `scripts/npm-pack-contract.node-test.mjs` |

## 2. Verification evidence (all run on the Linux host)

### Frontend

- `npx tsc --noEmit` → exit 0
- `npx vitest run --reporter=dot` → exit 0 (full suite)
- `npm run build` → exit 0 (`vite v8.0.16`, built in ~6 s)

### Rust (serial, matching CI)

- `cargo test --manifest-path src-tauri/Cargo.toml --lib -- --test-threads=1`
  → **1519 passed; 0 failed; 1 ignored** (118–124 s) after the Linux port changes;
  see §5 for the final run.

Parallel `cargo test` on this host produced 45 failures that do **not** reproduce serially:
telemetry tests share process-global HOME/SQLite isolation (one panic poisons the guard for the
rest) and `process_runner::tests::streaming_runner_rejects_retained_output_above_the_bound` is
load-sensitive (passes 3/3 in isolation). CI and `npm run test:desktop` already run serial.

### Linux runtime stack (real downloads, pinned hashes)

1. `cpython-3.12.12+20251014-x86_64-unknown-linux-gnu-install_only_stripped.tar.gz`
   sha256 `c74addcd…a0cf` → OK, `Python 3.12.12`
2. `headroom_ai-0.27.0-cp310-abi3-manylinux_2_28_x86_64.whl` sha256 `640e67a4…be2dd` → OK
3. `pip install --find-links …/vendor-wheels-v1 --extra-index-url https://pypi.org/simple -r src-tauri/python/headroom-linux-requirements.lock` → exit 0
4. `pip install --no-deps ./headroom_ai-…whl` → exit 0; `import headroom` → `0.27.0`; `headroom --help` works
5. `python -m headroom.proxy.server --port 6799 --no-http2` →
   `/health` → `200 {"service":"headroom-proxy","status":"healthy","ready":true,"version":"0.27.0",…}`,
   `/v1/models` without bearer → `401 Missing bearer authentication in header`

### Bundles and packaged runtime

- `npm run build:linux` (via `scripts/build-linux.sh`, `PKG_CONFIG_REWRITE_SYSROOT=1`
  for the sysroot AppImage quirk) → exit 0, `Finished 2 bundles`:
  - `dist/linux/AI-Switchboard_0.0.2_amd64.deb` (13,629,960 bytes; `dpkg-deb` fields:
    `Package: ai-switchboard`, `Architecture: amd64`) containing
    `usr/bin/mac-ai-switchboard`, `usr/share/applications/AI Switchboard.desktop`,
    and `usr/share/icons/hicolor/{256x256,128x128,32x32}/apps/mac-ai-switchboard.png`
  - `dist/linux/AI-Switchboard_0.0.2_amd64.AppImage` (90,884,600 bytes; ELF header verified)
  - `dist/linux/AI-Switchboard-0.0.2-1.x86_64.rpm` (13.6 MB; RPM lead magic `ed ab ee db` verified)
  - `dist/linux/SHA256SUMS` (verified by the gate)
- `npm run check:linux-bundle -- --require-artifacts` → `Linux bundle check passed.`
- Packaged binary smoke with an isolated `HOME`/`XDG_*`:
  - deb binary `--print-managed-footprint` → exit 0, 29 items, login item resolves to
    `~/.config/autostart/ai-switchboard.desktop`, Cursor/Windsurf sidecars to
    `~/.config/{Cursor,Windsurf}/ai-switchboard-routing.md`
  - deb binary `--uninstall-dry-run` → exit 0; 5 `linux-app-data` targets
    (autostart ×2, WebKitGTK data, WebKitGTK cache, log dir); keyring labels listed
    as `keychain://…`; no `~/Library` targets other than the VS Code backup glob
    (now also mapped to `~/.config/Code` on Linux)
  - `APPIMAGE_EXTRACT_AND_RUN=1 dist/linux/AI-Switchboard_0.0.2_amd64.AppImage --print-managed-footprint`
    → exit 0 (the AppImage actually executes and answers its headless CLI)

## 3. Independent review fixes

A read-only review subagent audited the diff; the actionable findings were fixed:

- `keychain.rs`: `secret-tool --version` does not exist in libsecret (exits non-zero), so the
  probe now treats a successful spawn as availability instead of `status.success()`.
- `release-linux.yml`: added `GH_REPO` for the publish job (gh does not read
  `GITHUB_REPOSITORY`), per-arch `SHA256SUMS-linux-<arch>` so matrix legs do not clobber
  each other, removed the unused `workflow_dispatch` input.
- `build-linux.sh` normalizes Tauri's space-named bundles to the documented
  `AI-Switchboard_<version>_<arch>.{deb,AppImage}` names and cleans stale `dist/linux`
  artifacts; docs/install commands now match real filenames.
- `install-linux.sh` extracts the icon through the AppImage's own `--appimage-extract`
  (no FUSE/offset math), quotes `Exec=`, and omits a dangling icon path when extraction fails.
- `check-linux-bundle.mjs` fails closed when `beforeBundleCommand` is missing (Tauri would
  fall back to the macOS-only hook), checks artifact version against `package.json`, and
  dedupes normalized artifact names across `dist/linux` and the Cargo bundle output.
- `dedicated_cleanup_rollback.rs`: Linux confirmation phrase, proposed action, blocked
  reason, evidence, and verification text now describe the XDG autostart entry instead of
  a LaunchAgent plist.
- `doctor.rs`: the opener check accepts any of `xdg-open`, `gio`, `kde-open5`, `wslview`
  (matching `external_open.rs`), not only `xdg-open`.
- `state.rs`: macOS-only `launch_agent_loaded_status` is cfg-gated off on Linux (no dead code).
- `runtime_distribution.rs` comment aligned with the documented Ubuntu 22.04+/Debian 12+ floor.
- `app-support-legacy` and VS Code backup/settings paths now resolve under XDG on Linux.
- `cargo fmt` applied repo-wide so `npm run fmt:desktop` (CI gate) passes.

## 4. Not covered / follow-ups

- **Windows** remains unsupported.
- **Linux updater**: `createUpdaterArtifacts: false` in `tauri.linux.conf.json`; a signed Linux
  feed (minisign key + endpoint) is still required before enabling the updater plugin on Linux.
- **Code signing**: bundles carry `SHA256SUMS` only; no GPG/minisign signature yet.
- **aarch64 artifacts** are produced by CI (`ubuntu-22.04-arm`) but were not built on this x86_64 host.
- **GUI runtime smoke with a display server** could not be executed on this headless host; the
  packaged binary was exercised through its headless CLI (`--print-managed-footprint`,
  `--uninstall-dry-run`) and the Headroom proxy was exercised directly (above).
- **Gate drift closed** — see §6: the `model_routing.rs` split and the stale god-file
  registry baselines are fixed; `check:god-file-registry`, `check:god-file-splits`,
  `check:file-size-budget`, `check:phase3-maintainability`, and `check:phase3-routing` are green.

## 5. Final verification run (after all fixes)

| Check | Command | Result |
| --- | --- | --- |
| Rust formatting | `npm run fmt:desktop` (`cargo fmt --check`) | exit 0 |
| Rust tests (serial, CI parity) | `cargo test --manifest-path src-tauri/Cargo.toml --lib -- --test-threads=1` | **1519 passed; 0 failed; 1 ignored** (131.30 s) |
| Frontend typecheck | `npx tsc --noEmit` | exit 0 |
| Frontend tests | `npx vitest run --reporter=dot` | exit 0 |
| Frontend build | `npm run build` | exit 0 |
| Linux bundles | `PKG_CONFIG_REWRITE_SYSROOT=1 ./scripts/build-linux.sh` | exit 0 → `dist/linux/AI-Switchboard_0.0.2_amd64.deb`, `dist/linux/AI-Switchboard_0.0.2_amd64.AppImage`, `SHA256SUMS` |
| Bundle gate | `npm run check:linux-bundle -- --require-artifacts` | `Linux bundle check passed.` |
| Packaged binary | extracted deb `--print-managed-footprint`, `--uninstall-dry-run`; AppImage `APPIMAGE_EXTRACT_AND_RUN=1 … --print-managed-footprint` | exit 0, XDG paths only |
| Governance gates | `check:release-truth`, `check:repo-slug`, `check:app-identity`, `check:branding`, `check:design-system`, `check:ui-wiring`, `check:connectors`, `check:local-only-network`, `check:switchboard-contracts`, `check:repo-intelligence-map`, `check:implementation-plan-master`, `check:deployment`, `check:local-artifacts`, `check:god-file-splits`, `check:switchboard-cli`, `check:linux-bundle`, `check:release-documentation-drift`, `release:ready` | all exit 0 |


## 6. Gap close-out pass (2026-12-28, second commit)

| Gap | Result |
| --- | --- |
| `model_routing.rs` god file | Split: `model_routing.rs` 1,445 → 891 lines; its `#[cfg(test)] mod tests` moved verbatim to `model_routing_tests.rs` (554 lines) via `#[cfg(test)] #[path = "model_routing_tests.rs"] mod tests;` (same pattern as `client_adapters_tests.rs`). Rust tests for the module: 35 passed. |
| God-file registry drift | `fixtures/god-file-registry.json`: model_routing baseline reconciled to 891 (+10 growth); `optimization-model-routing-tests` split module + watchlist entry added; stale `telemetry_store_tests.rs` baseline reconciled 504 → 751; pre-existing untracked oversized telemetry submodules registered in watchlist at current size (`router_shadow.rs` 1,722, `router_shadow_tests.rs` 890, `model_routing_evidence.rs` 722) with 10-line caps. `benchmarks/god-file-registry-report.json` re-exported. |
| `check:phase3-maintainability` | Docs needle `Repo-local preview` added to `docs/platform-support.md`; focused file-size budget green (35 files checked, 8 tracked oversize). Exit 0. |
| `check:phase3-routing` | Exit 0 (`passed 8 suites`). |
| GUI smoke under a display server | Headless GTK via `broadwayd :9`: `GDK_BACKEND=broadway BROADWAY_DISPLAY=:9 WAYLAND_DISPLAY=dummy-0 WEBKIT_DISABLE_COMPOSITING_MODE=1` + packaged deb binary. Process stayed alive until the 35 s timeout; created `~/.local/share/Mac AI Switchboard/{config,semantic-cache.sqlite3,telemetry}` and WebKitGTK data dir; proxy intercept listened on `127.0.0.1:6767` (owned by the app PID); log had one initial `proxy intercept … respawning` WARN and no ERROR lines. |
| Linux packaging polish | `.rpm` bundle target added (`bundle.targets = deb, appimage, rpm`), built as `AI-Switchboard-0.0.2-1.x86_64.rpm` (13.6 MB), inspected by `check:linux-bundle`, documented (`dnf install`), and picked up by `release-linux.yml`. |
| Artifact signing | `scripts/sign-linux-artifacts.sh` (GPG detached ASCII signatures for deb/AppImage/rpm + `SHA256SUMS.asc`, skip-mode when no key) wired into `release-linux.yml` via `LINUX_GPG_PRIVATE_KEY` / `LINUX_ARTIFACT_GPG_KEY`; verified locally with a throwaway key (`gpg --verify` Good signature, `sha256sum -c` OK, no-key mode exits 0). |
| aarch64 local build | Not possible on this x86_64 host without an aarch64 C cross-compiler: `rustup target add aarch64-unknown-linux-gnu` + `cargo check --target aarch64-unknown-linux-gnu` stops in `ring v0.17.14`'s build script (`CC` is host gcc; no clang present). CI builds natively on `ubuntu-22.04-arm` in `release-linux.yml`. |
| Flaky launcher-chain test | `launcher_replacement_after_plan_validation_invalidates_the_plan` could see an identical identity when Linux reused the freed symlink inode within one timestamp tick; the replaced symlink now gets a deterministic mtime via `utimensat(AT_SYMLINK_NOFOLLOW)`. |
| Still open | Linux updater feed (minisign key + endpoint; `createUpdaterArtifacts` stays false), Windows port, signed-release key material for the optional GPG step. |

## 7. OSS feature pack (2026-12-28, third commit)

Integrated the implementable suggestions from the OSS landscape report; see
[../oss-features.md](../oss-features.md) for the feature-by-feature contract.
Rust modules `request_log`, `provider_presets`, `provider_failover`,
`mcp_registry`, `skills_inventory`, `usage_blocks`, `usage_export` and the
`oss_commands` command set are registered in `lib.rs`; the desktop binary gained
eight headless flags (`--print-request-log-summary`, `--export-request-log`,
`--print-provider-presets`, `--print-provider-failover`, `--print-mcp-registry`,
`--print-skills-inventory`, `--print-usage-blocks`, `--export-savings-ledger`);
the Transport observations panel shows the backend summary and adds Copy
JSON / Copy CSV actions.

Supporting test-infrastructure fixes landed with the pack:

- `src/test/setup.ts`: on Node ≥ 25 the runtime's experimental global
  `localStorage` accessor shadows jsdom's Storage (vitest's jsdom env only
  overrides allowlisted globals), so bare `localStorage` reads became
  `undefined`. Setup now installs an in-memory `Storage` fallback only when
  `globalThis.localStorage` is undefined (jsdom on Node 22 is untouched).
- `codex_npm_macho_tests` / `codex_npm_launcher_chain_tests`: path-replacement
  tests accept either fail-closed error (`FileChanged` / `ProbeIdentityMismatch`
  or `RevalidationFailed` when the parent directory mtime ticks first);
  60/60 repetitions pass per test on Linux.
- `src/lib/godFileRegistry.test.ts`: expectations updated for the reconciled
  registry (3 god files + 5 watchlist files = 8 tracked oversize paths).

## 8. God-file split pass (P3.4 + first TrayApp slice)

P3.4-model-routing-split / P3.4-telemetry-store-split / P3.4-telemetry-tests-split landed:

| Facade | Before | After | Submodules |
| --- | --- | --- | --- |
| `optimization/model_routing.rs` | 891 | 25 | `model_routing/{policy 225, evidence 319, routing 211, helpers 132}` |
| `optimization/model_routing_tests.rs` | 554 | 17 | `model_routing_tests/{routing 358, evidence 186}` |
| `optimization/telemetry_store.rs` | 451 | 342 | `telemetry_store/schema.rs` 117 |
| `optimization/telemetry_store_tests.rs` | 751 | 13 | `telemetry_store_tests/{store 122, evidence 181, export 367, metrics 78}` |
| `optimization/telemetry_store/router_shadow.rs` | 1,722 | 222 | `router_shadow/{model 304, completion 422, schema 182, decision_store 257, load 260, support 99}` |
| `optimization/telemetry_store/router_shadow_tests.rs` | 890 | 122 | `router_shadow_tests/{canonical 140, store 346, completion 289}` |
| `optimization/telemetry_store/model_routing_evidence.rs` | 722 | 109 | `model_routing_evidence/{evidence 262, references 360}` |

Verification: `cargo test --lib -- --test-threads=1` → 1,550 passed / 0 failed; optimization
module filter 105 passed; registry/god-file/file-size-budget/repo-map/maintainability and
13 governance checks green; report regenerated (`benchmarks/god-file-registry-report.json`).

First `TrayApp.tsx` extraction (P3.3-watchlist): pure runtime-health + callout derivation
moved to `src/lib/trayRuntimeHealth.ts` with `trayRuntimeHealth.test.ts` (7 tests);
`TrayApp.tsx` 3,661 → 3,507 lines. Remaining `TrayApp.tsx`, `state.rs`, `tool_manager.rs`
and `repo_intelligence.rs` splits are the next slices.

Second slice (state.rs): `src-tauri/src/state.rs` 5,179 → 527 lines with six `impl AppState`
modules under `src-tauri/src/state/` (`app_state_core` 291, `app_state_upgrade` 556,
`app_state_runtime` 281, `app_state_cache` 375, `app_state_savings` 120, `app_state_pricing`
441) and the 86-test inline module moved to `src-tauri/src/state_tests.rs` (registered as
`#[path]` tests module). 78 state tests pass.

Third slice (tool_manager.rs): 5,091 → 621 lines with six `impl ToolManager` modules under
`src-tauri/src/tool_manager/` (`impl_core` 364, `impl_bootstrap` 424, `impl_upgrade` 405,
`impl_recovery` 403, `impl_inplace` 430, `impl_mcp` 231) and the 105-test inline module
moved to `src-tauri/src/tool_manager_tests.rs`. 105 tool-manager tests pass.

Fourth slice (repo_intelligence, pricing, lib, client_adapters_tests):
`repo_intelligence.rs` 6,172 → 314 + 10 modules (`config_readiness`, `responses`,
`index_metadata`, `index_build`, `symbols`, `edges`, `import_bindings`, `references`,
`specifiers`, `graph_hubs`, ≤426) + `repo_intelligence_tests/*` 6 modules;
`pricing.rs` 4,658 → 207 + `pricing/{identity,plans,remote_account,pricing_gate,profile_parse,http}.rs`
(≤430) + `pricing_tests/*` 6 modules; `lib.rs` 4,140 → 760 + `runtime_helpers.rs` (315),
`tray_setup.rs` (453), `lib_tests/*` 6 modules (126 tests); `client_adapters_tests.rs`
5,248 → 250 + `client_adapters_tests/part1..13.rs` (119 tests; `client_connector_status`
proof check now concatenates the parts). Repo-intelligence tests 50 pass, pricing 95 pass.

Fifth slice: `state_tests.rs` 2,588 → 186 + `state_tests/part1..6.rs` (78 tests);
`tool_manager_tests.rs` 2,237 → 136 + `tool_manager_tests/part1..6.rs` (106 tests);
`TrayApp.tsx` 3,507 → 3,494 with `deriveLifetimeSavings` extracted to
`src/lib/trayLifetimeSavings.ts` (+4 unit tests).

Sixth slice / verification: split-module gate references were repointed (connector
lifecycle matrix, planned connectors, local-only network, runtime savings
attribution, full-window contract, phase-6 hardening, security baseline fixture).
`npm run check:governance` now completes end to end on Linux in ~19 minutes with
deterministic concurrency (RUST_TEST_THREADS=1, `[phase6] passed 5 Cargo suites`) and
exits 0.
