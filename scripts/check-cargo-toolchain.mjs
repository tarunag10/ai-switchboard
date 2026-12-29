#!/usr/bin/env node
// Preflight for `npm run check:governance`: the phase gates shell out to
// `cargo test` for the Tauri crate, which needs `pkg-config` plus the
// GTK/WebKitGTK development files. Without them cargo fails deep in a build
// script with an opaque error; this helper reports the missing piece up front
// with the fix (see docs/linux.md for the userspace sysroot recipe on hosts
// without sudo).

import { spawnSync } from "node:child_process";

const failures = [];

function succeeds(command, args = []) {
  const result = spawnSync(command, args, { encoding: "utf8" });
  return !result.error && result.status === 0;
}

function probe(command, args = []) {
  const result = spawnSync(command, args, { encoding: "utf8" });
  if (result.error || result.status !== 0) {
    return null;
  }
  return (result.stdout || "").trim();
}

const cargo = probe("cargo", ["--version"]);
if (!cargo) {
  failures.push(
    "cargo was not found on PATH. Install Rust (https://rustup.rs) or add ~/.cargo/bin to PATH before running check:governance.",
  );
}

const pkgConfig = probe("pkg-config", ["--version"]);
if (!pkgConfig) {
  failures.push(
    "pkg-config was not found on PATH. Tauri builds need pkg-config plus GTK/WebKitGTK dev packages (Ubuntu: libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev; see docs/linux.md for the no-sudo sysroot recipe).",
  );
} else if (!succeeds("pkg-config", ["--exists", "webkit2gtk-4.1"]) && !succeeds("pkg-config", ["--exists", "webkit2gtk-4.0"])) {
  failures.push(
    "pkg-config cannot find webkit2gtk-4.1 (or 4.0). Install libwebkit2gtk-4.1-dev and libgtk-3-dev, or source the userspace sysroot env described in docs/linux.md before running check:governance.",
  );
} else if (!succeeds("pkg-config", ["--exists", "gtk+-3.0"])) {
  failures.push(
    "pkg-config cannot find gtk+-3.0. Install libgtk-3-dev or source the userspace sysroot env described in docs/linux.md.",
  );
}

if (failures.length > 0) {
  console.error("check:governance toolchain preflight failed:");
  for (const failure of failures) {
    console.error(`- ${failure}`);
  }
  process.exit(1);
}

console.log(
  `cargo toolchain ok (${cargo}; pkg-config ${pkgConfig}; webkit2gtk + gtk3 detected)`,
);
