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
- **Pre-existing gate failures on `main`** (not introduced by this work):
  `check:god-file-registry` reports `src-tauri/src/optimization/model_routing.rs` at 1,445 lines
  vs ceiling 1,385 (last touched by `ddf8d7e`); needs a split (`P3.4-model`) or an intentional
  registry baseline bump.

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
