# AI Switchboard Site

Landing page for [mac-ai-switchboard.vercel.app](https://mac-ai-switchboard.vercel.app/) and the alias [ai-switchboard.vercel.app](https://ai-switchboard.vercel.app/).

The page mirrors [tarunag10/ai-switchboard](https://github.com/tarunag10/ai-switchboard). Keep the public feature list tied to a named release and distinguish source-checkout features from features verified in an installed build.

## Release and downloads

- Latest published GitHub release: [v0.0.0](https://github.com/tarunag10/ai-switchboard/releases/tag/v0.0.0), published 5 July 2026.
- Documented Apple Silicon DMG: [Mac-AI-Switchboard_0.0.0-signed-notarized-aarch64.dmg](https://github.com/tarunag10/ai-switchboard/releases/download/v0.0.0/Mac-AI-Switchboard_0.0.0-signed-notarized-aarch64.dmg)
- Checksum: [SHA-256 sidecar](https://github.com/tarunag10/ai-switchboard/releases/download/v0.0.0/Mac-AI-Switchboard_0.0.0-signed-notarized-aarch64.dmg.sha256)
- Website candidate: `public/downloads/Mac-AI-Switchboard_0.0.2-signed-notarized-aarch64.dmg` and its `.sha256` file are present in this repository. The candidate's source commit, binary/checksum match, macOS signature, notarization, and installed behavior are not yet verified. Do not describe it as the latest release or as signed/notarized until that evidence is recorded.

The active download button should point to the published GitHub release until the 0.0.2 candidate passes the macOS release checks and is formally released.

## Feature copy

Describe the documented release scope: local-first routing for supported Claude Code/Codex setups, RTK shell-output compression, reversible modes and Doctor guidance, and read-only Repo Intelligence packs. Make clear that provider requests still go to the user's configured providers.

Do not claim that development-branch prompt-cache planning, compaction planning, Token X-Ray, model-routing experiments, add-on attribution, or expanded connector lifecycle support is included in the downloadable release until the candidate is tied to a source commit and installed on macOS. Do not use unproven savings percentages or imply that gated clients are fully managed.

## Current Screenshots

The landing page gallery uses app screenshots from `public/assets/screenshots/`.
Refresh these when the menu bar UI or live feature surfaces materially change.

## Development

```bash
npm install
npm run dev
```

## Build

```bash
npm run build
npm run preview
```

## Deploy

The Vercel project is the no-suffix production site:

```bash
vercel --prod
```

Pushing `main` also updates the connected Vercel deployment when Git integration is active.
