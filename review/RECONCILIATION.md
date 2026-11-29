# AI Switchboard release reconciliation review

Reviewed 29 November 2026. No commit, push, release, or deployment was made.

## Findings

- Latest GitHub Release: `v0.0.0`, published 5 July 2026. It includes an Apple Silicon DMG and SHA-256 sidecar. Release notes document Apple notarization acceptance, stapler validation, Gatekeeper acceptance, and the DMG digest `705b90e69deffbadf11e5f9566e40b393debec440d37b89636b621306e549eab`.
- Current app manifests (`package.json`, `src-tauri/tauri.conf.json`) and the source truth record say `0.0.2`.
- Website repository assets contain `0.0.0`, `0.0.1`, and `0.0.2` DMGs with checksum sidecars. The `0.0.2` sidecar states `466d5f7058be1117a463b755c5b3a23c44bea8e03965e222a577bfcdf0b98794`; the DMG bytes were not available for independent hashing in this review. No GitHub Release `v0.0.2` exists.
- The live Vercel aliases, candidate source commit, candidate signatures/notarization, and candidate installed behavior are not established by the checked-in record.

## Proposed repository changes

The uncommitted app-repository edits clarify release truth, install instructions, and source-versus-artifact claims. `docs/feature-availability.md` provides the feature matrix and Mac verification steps. `docs/release-truth.json` now records the website artifact separately and marks its unknowns explicitly.

The website repository was not available as a local Git checkout in this workspace. A ready-to-review patch and proposed replacements for the two relevant files are included here:

- `review/site-proposal/site.patch`
- `review/site-proposal/proposed/README.md`
- `review/site-proposal/proposed/src/main.tsx`

The patch points the download CTA to the only published release (`v0.0.0`), identifies `0.0.2` as a candidate, removes unsupported live/verified and quantified-savings claims, and narrows feature copy to documented scope. It also keeps the local `0.0.2` DMG and checksum assets in the site repository for a later release decision. Apply it from the website repository root only after reviewing the patch against its current `main`.

## macOS owner checks

The hardware-dependent checks are listed in `docs/feature-availability.md`: independently hash and mount the exact DMG; verify nested code signatures, Developer ID team, Gatekeeper, and stapled notarization; install a quarantined copy on a clean supported Apple Silicon account; confirm app version and first-run behavior; exercise core modes, Doctor, rollback, relaunch, and uninstall; and verify both production aliases serve the exact reviewed DMG/checksum. Reboot-level proof requires an actual reboot and must remain unclaimed until recorded.

## Review notes

The `.0.0` and `.0.2` artifacts must not be treated as interchangeable. The former has documented release-level trust evidence but no current installed smoke confirmation. The latter is a website-hosted candidate whose binary provenance and macOS trust/install evidence are outstanding. No marketing feature inventory for the `.0.2` binary should be described as verified until it is tied to an exact source revision and tested on Mac hardware.
