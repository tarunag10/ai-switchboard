# AI Switchboard for Linux

AI Switchboard ships a Linux desktop build of the same Tauri app: managed
Headroom runtime, RTK shell-output compression, client routing adapters,
Doctor repairs, Rollback Center, Repo Intelligence, Token X-Ray, and the tray
shell.

## Requirements

- Ubuntu 22.04+ / Debian 12+ / Fedora 36+ (glibc 2.28+), x86_64 or aarch64
- For building from source: Node 22+, Rust (pinned by `rust-toolchain.toml`),
  and the Tauri Linux dependencies:

  ```bash
  sudo apt-get install -y \
    build-essential curl file libayatana-appindicator3-dev librsvg2-dev \
    libssl-dev libwebkit2gtk-4.1-dev libxdo-dev pkg-config wget
  ```

- Optional runtime helpers: `xdg-utils` (`xdg-open` for opening the Headroom
  dashboard and local folders) and `libsecret-tools` (`secret-tool` for the
  desktop keyring). Without `secret-tool`, secrets use the owner-only
  `0600` file store described below.
- Tray icon support requires a desktop panel with StatusNotifier/appindicator
  support (GNOME needs the AppIndicator extension; KDE, XFCE, Cinnamon, and
  MATE work out of the box).

## Build

```bash
npm ci
npm run build:linux            # deb + AppImage + rpm -> dist/linux/ + SHA256SUMS
AI_SWITCHBOARD_LINUX_BUNDLES=deb npm run build:linux
npm run check:linux-bundle     # contract + artifact inspection
```

`scripts/build-linux.sh` runs `tauri build` with `src-tauri/tauri.linux.conf.json`,
which disables the macOS-only Codex probe helper hook and targets `deb`,
`appimage`, and `rpm` with `src-tauri/linux/ai-switchboard.desktop` as the
desktop entry.

## Install

```bash
# System package (registers desktop entry, icons, and x-scheme-handler/headroom)
sudo apt-get install ./dist/linux/AI-Switchboard_<version>_amd64.deb

# Fedora / RHEL family
sudo dnf install ./dist/linux/AI-Switchboard-<version>-1.x86_64.rpm

# Or per-user AppImage install (no root)
./scripts/install-linux.sh dist/linux/AI-Switchboard_<version>_amd64.AppImage
./scripts/install-linux.sh --uninstall
```

### Optional GPG signing

```bash
LINUX_GPG_PRIVATE_KEY=/path/to/key.asc LINUX_ARTIFACT_GPG_KEY=<fingerprint> \
  ./scripts/sign-linux-artifacts.sh dist/linux
gpg --verify dist/linux/SHA256SUMS.asc dist/linux/SHA256SUMS
(cd dist/linux && sha256sum -c SHA256SUMS)
```

Writes `<artifact>.asc` next to each deb/AppImage/rpm plus `SHA256SUMS.asc`. The
release workflow runs the same script when the `LINUX_GPG_PRIVATE_KEY` secret
and `LINUX_ARTIFACT_GPG_KEY` variable are configured; without them it skips
signing and exits 0.

## Files and paths

| Purpose | Path |
| --- | --- |
| Managed runtime + tools + state | `~/.local/share/ai-switchboard` (per-platform app storage; respects `XDG_DATA_HOME`) |
| Legacy storage (migration source, preserved) | `~/.local/share/Mac AI Switchboard`, `~/.local/share/Headroom` |
| Logs | `~/.local/share/headroom/mac-ai-switchboard.log` |
| Login item | `~/.config/autostart/ai-switchboard.desktop` (written by the autostart plugin, `--autostart` argument) |
| Secrets | Desktop Secret Service via `secret-tool` (`application=ai-switchboard`, `service`, `account`), fallback `~/.local/share/ai-switchboard/config/secrets-linux/<service>/<account>` with 0700 dirs / 0600 files |
| WebKitGTK data + cache | `~/.local/share/com.tarunagarwal.mac-ai-switchboard`, `~/.cache/com.tarunagarwal.mac-ai-switchboard` |
| Installed binary (deb/rpm) | `/usr/bin/mac-ai-switchboard` |
| Desktop entry (deb) | `/usr/share/applications/AI Switchboard.desktop` |
| Installed AppImage (user) | `~/.local/bin/ai-switchboard.AppImage` + `~/.local/share/applications/ai-switchboard.desktop` |

The app storage directory is per-platform (`~/.local/share/ai-switchboard` on
Linux, `~/Library/Application Support/AI Switchboard` on macOS). On first launch
after upgrading, storage is copied from the previous `Mac AI Switchboard`
directory (or the older `Headroom` directory) into the new location, recorded in
`config/migrations.json`, and the legacy directories are preserved for one
release as rollback fallbacks.

## macOS → Linux parity matrix

| Capability | Linux implementation | Status |
| --- | --- | --- |
| App data dir | `dirs::data_local_dir()` → `$XDG_DATA_HOME` / `~/.local/share`, legacy `Headroom` migration retained | Supported |
| Keychain | Release builds use Secret Service (`secret-tool lookup/store/clear`), fallback to 0600 file store; debug builds keep the file dev store | Supported |
| Autostart | `tauri-plugin-autostart` with app name `ai-switchboard` → XDG `.desktop`; runtime status reports the XDG entry path/existence | Supported |
| Notifications | `tauri-plugin-notification` (libnotify / desktop portal) | Supported (needs a notification daemon) |
| Tray | Tauri tray icon via libayatana-appindicator | Supported when the panel exposes StatusNotifier |
| Open links/files | `xdg-open`, `gio open`, `kde-open5`, `wslview` chain in `external_open.rs` | Supported |
| Deep link `headroom://` | desktop entry `MimeType=x-scheme-handler/headroom` + deep-link plugin | Supported on deb; user-installed AppImage writes the same MIME line |
| Managed Python runtime | `python-build-standalone` 3.12.12 `x86_64/aarch64-unknown-linux-gnu`, pinned sha256 | Supported |
| Headroom wheel | `headroom_ai-0.27.0-cp310-abi3-manylinux_2_28_{x86_64,aarch64}.whl`, pinned sha256 | Supported (glibc ≥ 2.28) |
| Headroom requirements | `src-tauri/python/headroom-linux-requirements.lock` (skips torch/sentence-transformers/hnswlib) | Supported |
| RTK | Pinned `rtk 0.42.4` `x86_64-unknown-linux-musl` / `aarch64-unknown-linux-gnu` with sha256 | Supported |
| Shell integration | `~/.zshrc` / `~/.bashrc` managed blocks per detected `$SHELL` (defaults to bash on Linux) | Supported |
| Editor config roots | Cursor/Windsurf use `~/.config/Cursor` and `~/.config/Windsurf` on Linux (macOS keeps `~/Library/Application Support/...`) across detection, sidecar routing files, footprint, and uninstall targets | Supported |
| Doctor | Shared checks plus Linux advisories: missing `xdg-open`, stale autostart entry | Supported |
| Uninstall / Rollback Center | "login item" row removes `~/.config/autostart/ai-switchboard.desktop`; "app state" row removes autostart, WebKitGTK data/cache, logs, keyring entries; "managed storage" row removes runtime storage; `--print-managed-footprint` / `--uninstall-dry-run` report Linux XDG paths | Supported |
| Updater | Disabled in the Linux bundle (`createUpdaterArtifacts: false`) until a Linux feed is signed | Not yet |
| Code signing | `SHA256SUMS` from `build-linux.sh`; optional GPG detached signatures via `scripts/sign-linux-artifacts.sh` (wired into `release-linux.yml`) | Optional |

## Headless CLI exports

The desktop binary answers a few headless flags without opening a window (useful
for scripts and CI smoke tests):

```bash
mac-ai-switchboard --print-request-log-summary
mac-ai-switchboard --export-request-log csv        # json | jsonl | csv
mac-ai-switchboard --print-provider-presets
mac-ai-switchboard --print-provider-failover
mac-ai-switchboard --print-mcp-registry
mac-ai-switchboard --print-skills-inventory
mac-ai-switchboard --print-usage-blocks
mac-ai-switchboard --export-savings-ledger json    # json | csv
```

See [oss-features.md](oss-features.md) for what each command returns.

## Trust and privacy

Same local-first boundary as macOS: no new remote destinations, provider
traffic goes to the configured accounts, telemetry stays opt-in as documented
in [remote-destinations.md](remote-destinations.md).

## Troubleshooting

- **Tray icon missing (GNOME)**: install the "AppIndicator and KStatusNotifierItem
  Support" extension, or launch from the app grid and keep the window open.
- **"No supported opener found"**: install `xdg-utils`; Doctor reports the same
  warning as `linux_xdg_open_missing`.
- **Secrets in files instead of keyring**: install `libsecret-tools` and make
  sure a Secret Service provider is running in the session (gnome-keyring or
  KWallet); existing file-stored secrets are migrated on the next write.
- **Autostart does nothing after moving the binary/AppImage**: the autostart
  entry points at the executable path at the time it was enabled; toggle
  Launch at login off/on again. Doctor flags a stale `Exec=` target.
- **Generic window icon or icon missing in the dock (Wayland)**: Wayland
  matches windows to `.desktop` files by app id (the binary name,
  `mac-ai-switchboard`) while the deb installs the entry as
  `AI Switchboard.desktop`; `StartupWMClass` only covers X11. X11 sessions,
  GNOME with XWayland, and the per-user AppImage installer (which writes
  `ai-switchboard.desktop`) are unaffected.
- **GLIBC version error from the Headroom wheel**: the pinned Linux wheel needs
  glibc 2.28+; upgrade to Ubuntu 22.04+/Debian 12+.
