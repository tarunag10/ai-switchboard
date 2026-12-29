# Installing AI Switchboard for Mac

AI Switchboard for Mac is distributed as a macOS DMG. The latest published GitHub Release is [v0.0.0](https://github.com/tarunag10/ai-switchboard/releases/tag/v0.0.0), dated 5 July 2026; its release notes document Developer ID signing, Apple notarization, stapler validation, and Gatekeeper acceptance. A separate `0.0.2` DMG and checksum are present in the website repository, but the current release record does not bind that file to a source commit or verify its signature, notarization, installation, or runtime behavior. Until those checks are recorded, use the published release page for the documented artifact and do not describe the website-hosted `0.0.2` build as verified.

The app is local-first, not offline-only. Claude, OpenAI, and other model calls still go to the configured provider accounts. Switchboard mode, client config edits, Doctor repairs, add-ons, telemetry defaults, and Repo Intelligence metadata live on your Mac.

## Recommended User Install

Public download copy should read **Download AI Switchboard for Mac** and link to the exact GitHub Release. Keep the compatibility note visible next to any raw asset filename: release DMGs may still be named `Mac-AI-Switchboard_<version>.dmg` until the updater, smoke-test, and install automation have a proven migration path. Linux downloads are covered in [Linux install](#linux-deb-and-appimage).

For the latest published release:

1. Open the [v0.0.0 GitHub Release](https://github.com/tarunag10/ai-switchboard/releases/tag/v0.0.0) and download `Mac-AI-Switchboard_0.0.0-signed-notarized-aarch64.dmg` for Apple Silicon. Verify it against the adjacent `.sha256` release asset before opening it. This is the latest published release, not the current source version.
2. Open the DMG and drag **AI Switchboard for Mac** into **Applications**. Current compatibility bundles may still appear as **Mac AI Switchboard** in Finder and `/Applications`.
3. Launch the app from Applications.
4. On first launch, approve the local runtime install. The app downloads a self-contained Python runtime and managed tools into `~/Library/Application Support/AI Switchboard` (existing `Mac AI Switchboard` storage is migrated on first launch).
5. Choose **Full optimization**, **Headroom only**, **RTK only**, or **Off mode**.

Public download copy should use the label **Download AI Switchboard for Mac**, identify the exact version and link to its GitHub Release. The `Mac-AI-Switchboard_<version>.dmg` naming pattern is illustrative; use the actual signed release asset filename, including architecture and signing suffixes where present, and keep the compatibility note visible for the legacy bundle name. Do not call the website-hosted `0.0.2` candidate the current release until its source commit and macOS checks are recorded. See [feature availability](feature-availability.md) for what may be claimed about each build.

## Website-hosted 0.0.2 candidate

The website repository contains `Mac-AI-Switchboard_0.0.2-signed-notarized-aarch64.dmg` (14,089,861 bytes) and a SHA-256 sidecar that states `466d5f7058be1117a463b755c5b3a23c44bea8e03965e222a577bfcdf0b98794`. The checksum text is published, but the DMG bytes have not been independently hashed in this review, and the release record does not identify the source commit. The filename is not proof of signing or notarization. Do not promote this file as a verified public release until the checks in [feature availability](feature-availability.md) are completed on macOS.

## Current Source Install

To test the current source independently of a published signed DMG:

```bash
git clone https://github.com/tarunag10/ai-switchboard.git
cd ai-switchboard
npm install
cat > .env <<'EOF'
HEADROOM_LOCAL_ONLY="1"
VITE_HEADROOM_LOCAL_ONLY="1"
VITE_HEADROOM_REMOTE_TELEMETRY="0"
EOF
npm run tauri dev
```

Use this path for development and testing only. A source run does not replace a signed and notarized DMG for normal users.

## Local Unsigned DMG

For a local macOS-only test build:

```bash
npm install
npm run build:mac:local-install
```

That script builds a local DMG, installs the canonical bundle at `/Applications/AI Switchboard.app`, ad-hoc signs the installed bundle for local execution, runs `npm run smoke:installed:local`, and opens the installed app. Set `MAC_AI_SWITCHBOARD_SKIP_OPEN=1` when you want the same local evidence without launching the app window.

Local unsigned DMGs are build output, not source artifacts. They are ignored by git under `src-tauri/target/` and should not be committed as a substitute for a GitHub Release.

You can manually verify a local DMG:

```bash
hdiutil verify "src-tauri/target/release/bundle/dmg/Mac AI Switchboard_<version>_aarch64.dmg"
shasum -a 256 "src-tauri/target/release/bundle/dmg/Mac AI Switchboard_<version>_aarch64.dmg"
```

Local unsigned evidence is useful for internal testing, but it is not release-gate evidence and does not replace `npm run smoke:installed -- --confirm` for signed and notarized builds.

## Linux (deb and AppImage)

AI Switchboard also ships a Linux desktop build. The Linux bundle contains the
same Tauri app, the managed Headroom/RTK runtime bootstrap, Linux Secret Service
keyring support (`secret-tool`, with an owner-only `0600` file fallback), XDG
autostart, and tray integration through libayatana-appindicator.

Supported: Ubuntu 22.04+ / Debian 12+ / Fedora 36+ on x86_64 or aarch64
(glibc 2.28+ is required by the pinned Headroom `manylinux_2_28` wheel).

From a source checkout:

```bash
npm install
npm run build:linux          # deb + AppImage + rpm -> dist/linux/
npm run check:linux-bundle   # bundle contract + artifact inspection
```

Install the `.deb` (recommended for most desktops; registers the
`x-scheme-handler/headroom` deep link and desktop entry; launch at login stays
opt-in and writes `~/.config/autostart/ai-switchboard.desktop` only when
enabled):

```bash
sudo apt-get install ./dist/linux/AI-Switchboard_<version>_amd64.deb
# Fedora / RHEL family:
sudo dnf install ./dist/linux/AI-Switchboard-<version>-1.x86_64.rpm
```

Or install the AppImage into your user account without root:

```bash
./scripts/install-linux.sh dist/linux/AI-Switchboard_<version>_amd64.AppImage
```

The user installer copies the AppImage to `~/.local/bin/ai-switchboard.AppImage`
and writes `~/.local/share/applications/ai-switchboard.desktop`. Uninstall with
`./scripts/install-linux.sh --uninstall`.

Linux first-run footprint:

- `~/.local/share/ai-switchboard` — managed runtimes, tools, logs, receipts,
  backups, caches, and Repo Intelligence summaries.
- `~/.local/share/Mac AI Switchboard` and `~/.local/share/Headroom` — preserved
  legacy storage after first-launch migration.
- `~/.local/share/Headroom` — preserved legacy storage after migration.
- `~/.config/autostart/ai-switchboard.desktop` — only when launch at login is on.
- `~/.local/share/com.tarunagarwal.mac-ai-switchboard` and
  `~/.cache/com.tarunagarwal.mac-ai-switchboard` — WebKitGTK website data/cache.
- Keyring entries in the desktop Secret Service (`secret-tool`), or the
  owner-only file store `~/.local/share/ai-switchboard/config/secrets-linux`
  when no Secret Service is running.

Settings → Uninstall and Rollback Center remove the XDG autostart entry, the
WebKitGTK data/cache, and the log directory in the "app state" row; managed
runtime storage is removed only by the dedicated "managed storage" row.

See [Linux desktop](linux.md) for the full parity matrix and troubleshooting.

## Signed DMG Build

Maintainers with Apple Developer credentials can build a release DMG:

```bash
npm install
npm run build:mac:dmg
```

Run `npm run release:ready -- --strict` before sharing any public build. The readiness check runs branding guards, validates the release report schema, reports concrete blockers, and checks signing/notarization environment requirements.

See [macOS release docs](macos-release.md) for required secrets and release workflow details.

For read-only agent context sharing, see [Repo Memory MCP](repo-memory-mcp.md). It explains the Mode Inspector install action, `npm run check:repo-memory-mcp`, and how supported coding agents should consume bounded Repo Intelligence packs without mutating repos or connector config.

For per-tool support status, see [Connector Support](connectors.md). Claude
Code, Codex, Gemini CLI, OpenCode, Windsurf, Zed AI, Goose's allowlisted
endpoint fields, and Grok/xAI's documented endpoint are managed routing
targets; Goose also has a managed read-only Repo Memory MCP bridge. Aider and
Continue have allowlisted provider/config routing alongside their managed
sidecars; credentials, accounts, and model selection remain manual. Qwen Code
and Amazon Q remain sidecar-only, while Cursor stays schema-gated until its
reversible native lifecycle is fully proven.

## Shareable Build Checklist

Do not share a public DMG until all gates are true:

1. `npm run release:ready -- --strict` reports no environment blockers.
2. The DMG is signed and notarized with Developer ID credentials.
3. Rust backend validation ready: `npm run fmt:desktop` and `npm run test:desktop` pass locally or in CI for the release commit.
4. Updater signing is configured with `HEADROOM_UPDATER_PUBLIC_KEY` and `HEADROOM_UPDATER_ENDPOINTS`.
5. `npm run smoke:preflight` passes and writes `dist/smoke-preflight-summary.md`.
6. The DMG is installed as the canonical bundle at `/Applications/AI Switchboard.app`, with `Contents/Info.plist` present inside the app bundle.
7. `docs/beta-smoke-test.md` is run against the installed app.
8. `npm run smoke:installed -- --confirm` records `dist/installed-smoke-summary.md`, including Switchboard modes, degraded-mode Doctor guidance, managed connector automation gates, manual workflow, config creation plan, Repo Intelligence recipes, Savings calculator copyable summary, per-tool agent handoffs, and Codex compression recovery.
9. Record reboot-level proof without fabricating it: run `npm run smoke:reboot-level:arm`, reboot the Mac, then run `npm run smoke:reboot-level:record`. The record command refuses to create a marker unless the macOS boot session changed and the app installed in `/Applications` passes codesign, Gatekeeper, and notarization-stapler validation. For confirmed installed smoke, set `MAC_AI_SWITCHBOARD_PUBLIC_ARTIFACT_PATH=/absolute/path/to/release.dmg` to bind the smoke summary to the tested DMG. Finally run `npm run smoke:reboot-level:local` and `npm run smoke:reboot-level:local:check`.

## First-Run Footprint

AI Switchboard for Mac may write:

- `~/Library/Application Support/AI Switchboard` for managed runtimes, tools, logs, receipts, backups, caches, and Repo Intelligence summaries.
- `~/Library/Application Support/Mac AI Switchboard` and `~/Library/Application Support/Headroom` may remain as preserved legacy storage after first-launch migration.
- `~/.claude/settings.json` plus `~/.claude/hooks/` when Claude Code routing or RTK hooks are enabled.
- `~/.codex/config.toml` and shell profile managed blocks when Codex routing is enabled.
- macOS Keychain entries for app/session secrets.
- `~/Library/LaunchAgents/` only if launch at login is enabled.

Managed edits are fenced and reversible. Use **Off** mode or Doctor repair flows to remove routing hooks and return clients to direct provider behavior.

Before uninstalling, use **Settings -> Uninstall -> Copy dry-run** or run
`mac-ai-switchboard --uninstall-dry-run` from a local build to preview the
managed cleanup targets. The report includes legacy Headroom and current
Switchboard bundle IDs, app support storage, LaunchAgents, macOS WebKit/cache
data, managed shell/config blocks, managed backups, and Switchboard-owned
Keychain service metadata. See [Recovery and Uninstall](recovery.md) for the
full cleanup boundary.

Connector support is intentionally explicit: Claude Code, Codex, Gemini CLI,
OpenCode, Windsurf, Zed AI, Goose's allowlisted endpoint fields, and Grok/xAI's
documented endpoint have managed setup/verify/repair coverage for their proven
routing surfaces. Goose also has managed setup/verify/repair coverage for the
read-only Repo Memory MCP bridge. Cursor has guided settings discovery plus
dry-run target/marker preview while native/provider writes stay blocked. Aider
and Continue have fixture-backed allowlisted provider/config writes with
backup, verification, rollback, and Off cleanup. Qwen Code and Amazon Q
Developer CLI retain managed sidecars while their native provider state remains
manual.

For oversized Codex payload failures such as `413 Payload Too Large`, see [Codex Compression Troubleshooting](codex-compression-troubleshooting.md).

If Codex reports `The '' model is not supported when using Codex with a ChatGPT account`, treat it as a Codex model/provider configuration issue rather than a Headroom compression issue. Use Doctor to repair the Codex provider block, then choose a Codex-supported ChatGPT model before retrying.

## CLI Preview

The generated npm tarball contains a runnable, provider-neutral Node CLI for
cross-platform Repo Intelligence and local planning workflows. Its packed
entrypoint and two runtime scripts can run directly after extraction without a
dependency install. The package is not a full source distribution, desktop app
bundle, or native executable package. Because the shared app manifest still
declares frontend dependencies, it is also not an offline self-contained npm
installation: a normal package install may need registry access.

From a source checkout, use:

```bash
npm run switchboard -- repo-intelligence <repo-path> --manifest
npm run switchboard -- repo-intelligence <repo-path> --agent codex --format markdown
```

The compatibility path remains supported:

```bash
npm run repo:intelligence -- <repo-path> --manifest
```

### Native Rust CLI

The standalone Rust CLI is source-built and read-only. It exposes exactly three
portable commands through standard input and output:

```bash
cargo run --manifest-path crates/switchboard-cli/Cargo.toml -- harness status
cargo run --manifest-path crates/switchboard-cli/Cargo.toml -- router endpoint plan < endpoint-plan.json
cargo run --manifest-path crates/switchboard-cli/Cargo.toml -- workbench session serialize < session.json
```

The packed Node CLI does not include this native executable. It can delegate
only these native-capable commands when `SWITCHBOARD_NATIVE_CLI` is set to an
external absolute executable path:

```bash
SWITCHBOARD_NATIVE_CLI=/absolute/path/to/switchboard \
  switchboard harness status --native
SWITCHBOARD_NATIVE_CLI=/absolute/path/to/switchboard \
  switchboard router endpoint plan --native < endpoint-plan.json
SWITCHBOARD_NATIVE_CLI=/absolute/path/to/switchboard \
  switchboard workbench session serialize --native < session.json
```

`switchboard harness status` reports the provider-neutral Workbench contract
separately from executable availability: the contract exists, no native
executable is bundled, and native Workbench execution requires the external
absolute `SWITCHBOARD_NATIVE_CLI` path.

The bridge does not guess installation paths or invoke a shell. Legacy
`router <repo-path> --native` forms and all `optimize --native` forms are
rejected. If `SWITCHBOARD_NATIVE_CLI` is unset or unusable, it fails closed.

Linux and Windows native CLI support is source/CI-supported only. No native
installer or prebuilt native CLI artifact is currently shipped. Desktop app
packaging, runtime management, repair, uninstall, bundle, and keychain
workflows remain macOS-only. See [Platform support](platform-support.md).

For a repository-local or CI source build of the native CLI, use:

```bash
npm run build:native-cli
```

This invokes the locked Cargo manifest and produces a local Cargo build. It is
not an installer, package publisher, platform artifact download, or automatic
`SWITCHBOARD_NATIVE_CLI` configuration step.
