# Feature availability and release claims

Status reviewed: 29 November 2026. This document separates repository source from downloadable artifacts. A feature in `main` is not evidence that the same feature is in a DMG.

## Distribution facts

| Item | Evidence | Status |
| --- | --- | --- |
| Latest GitHub Release | `v0.0.0`, published 5 July 2026; Apple Silicon DMG and checksum are attached. Release notes record Apple notarization accepted, stapler validation passed, and Gatekeeper accepted. | Published; trust evidence documented, not a current installed-app test. |
| Website-hosted DMG | `0.0.2`, 14,089,861 bytes, present in `tarunag10/Mac-AI-Switchboard-site/public/downloads/` with a checksum sidecar stating `466d5f7058be1117a463b755c5b3a23c44bea8e03965e222a577bfcdf0b98794`. | Candidate only. Source commit and binary-to-checksum match are unverified. |
| Website production alias | Repository points at `mac-ai-switchboard.vercel.app` and `ai-switchboard.vercel.app`. | Live delivery of the current file and checksum is unverified. |

## What can be said about the downloadable build

The `0.0.2` filename and sidecar establish that a candidate file and a checksum statement exist in the site repository. They do not prove which source commit produced the DMG, whether the checksum matches the bytes, or whether the app passes macOS signature, notarization, Gatekeeper, and first-run checks. Therefore this review cannot certify a feature-by-feature inventory for that binary. Until the hardware checks below are complete, public copy must not claim that any `0.0.2` feature is verified as shipped.

For the published `v0.0.0` release, the tagged source and release record document an Apple Silicon DMG and baseline Switchboard scope: local Headroom routing for supported Claude Code/Codex setups, RTK shell-output compression, reversible modes/Doctor guidance, and read-only Repo Intelligence context packs. Treat these as documented release scope, not independently confirmed installed behavior. The published release notes do not support claims that later `0.0.2` source work is part of that binary.

## Current source features that need artifact binding

The current app source is version `0.0.2` (see `package.json` and `src-tauri/tauri.conf.json`). Its README and implementation describe expanded connector lifecycle controls, local Token X-Ray and savings attribution, prompt-cache and compaction planning, Repo Intelligence and handoffs, and optional add-ons. These are source-checkout capabilities. Without the candidate DMG's source revision and installed-app confirmation, label them **in development / not verified in the downloadable build**.

Treat experimental, shadow, blocked, or gated paths as unavailable for general product claims. In particular: planned or shadow-only compression engines, exact-match opt-in cache paths, model-routing primitives that lack live promotion evidence, connector native writes that remain gated, and long-running Repo Memory MCP supervision are not general live features. Check `docs/connectors.md`, `docs/token-optimization-addons-implementation-plan.md`, and `docs/repo-intelligence-plan.md` for their individual status.

## Public copy approved by this evidence

> AI Switchboard is a local-first macOS app for managing supported coding-agent routes, RTK shell-output compression, and read-only repository context packs. The latest published GitHub release is v0.0.0. A v0.0.2 website build is staged, but its source revision, macOS signing/notarization, and installed behavior are still being verified.

Do not publish quantified savings (including the website mockup's “68%” figure), call an unverified route “active”, describe a connector as fully managed where only guided setup or a sidecar is supported, or call the website candidate signed/notarized until evidence is linked to that artifact.

## macOS checks still required

Run on a Mac before relabelling the website candidate as a release:

1. Download the exact site-hosted DMG and independently compare `shasum -a 256` with the sidecar; record the file name, size, checksum, and site commit.
2. Mount and validate the DMG (`hdiutil verify`); inspect the app and nested helper signatures with `codesign --verify --deep --strict --verbose=2` and `codesign -dv --verbose=4`; confirm the expected Developer ID team and hardened runtime.
3. Check Gatekeeper and notarization (`spctl --assess --type execute --verbose=4`; `xcrun stapler validate` on the app). If the ticket is not stapled, query Apple's notarization service with the correct credentials and staple only after acceptance.
4. Install on a clean supported Apple Silicon macOS account, open the quarantined DMG app from Applications, capture first-launch dependency downloads and permissions, and confirm the app's reported version is `0.0.2`.
5. Exercise core workflows and safety boundaries: Claude/Codex setup where supported, RTK, Repo Intelligence, Off mode, Doctor repair, rollback, relaunch, and uninstall. Test both a fresh install and upgrade from the previous public build if upgrade is claimed.
6. For reboot-level claims, record the app installed and signed before reboot, reboot, then verify Doctor/Rollback/uninstall evidence without manually fabricating markers.
7. Open both production aliases and verify the page, DMG, checksum, content type, and downloaded bytes match the reviewed site repository commit. Record the deployment ID and exact asset digest.

A source build or static website build cannot replace these installed-artifact checks.
