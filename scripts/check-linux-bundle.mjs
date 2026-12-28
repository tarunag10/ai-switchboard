#!/usr/bin/env node
// Linux bundle contract gate for AI Switchboard.
//
// Verifies the Linux packaging contract (tauri.linux.conf.json, desktop entry,
// build/install scripts) and, when artifacts exist (or --require-artifacts is
// passed), inspects the produced .deb / .AppImage.
//
// Usage: node scripts/check-linux-bundle.mjs [--require-artifacts]

import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(scriptDir, "..");
const requireArtifacts = process.argv.includes("--require-artifacts");
const failures = [];
const notes = [];

function read(rel) {
  return fs.readFileSync(path.join(repoRoot, rel), "utf8");
}

function fail(message) {
  failures.push(message);
}

function checkFile(rel) {
  const abs = path.join(repoRoot, rel);
  if (!fs.existsSync(abs)) {
    fail(`Missing ${rel}`);
    return false;
  }
  return true;
}

// 1. Platform config must neutralize the macOS-only bundle hook and target Linux bundles.
if (checkFile("src-tauri/tauri.linux.conf.json")) {
  let config;
  try {
    config = JSON.parse(read("src-tauri/tauri.linux.conf.json"));
  } catch (error) {
    fail(`tauri.linux.conf.json is not valid JSON: ${error.message}`);
  }
  if (config) {
    const hook = config.build?.beforeBundleCommand;
    if (typeof hook !== "string" || hook.trim() === "") {
      fail("tauri.linux.conf.json must define beforeBundleCommand (e.g. \"true\") to override the macOS-only hook");
    } else if (hook.includes("prepare-codex-probe-helper-app.sh")) {
      fail("tauri.linux.conf.json must not run the macOS-only prepare-codex-probe-helper-app.sh hook");
    }
    const targets = config.bundle?.targets ?? [];
    const list = Array.isArray(targets) ? targets : [targets];
    for (const target of ["deb", "appimage", "rpm"]) {
      if (!list.includes(target)) {
        fail(`tauri.linux.conf.json bundle.targets is missing "${target}"`);
      }
    }
    if (config.bundle?.createUpdaterArtifacts === true) {
      fail("tauri.linux.conf.json must disable createUpdaterArtifacts until Linux updater signing exists");
    }
    if (!config.bundle?.linux?.deb?.desktopTemplate) {
      fail("tauri.linux.conf.json must reference a deb desktopTemplate");
    }
  }
}

// 2. Desktop entry contract.
if (checkFile("src-tauri/linux/ai-switchboard.desktop")) {
  const desktop = read("src-tauri/linux/ai-switchboard.desktop");
  for (const signal of [
    "Type=Application",
    "Name=AI Switchboard",
    "Exec=mac-ai-switchboard",
    "Icon=mac-ai-switchboard",
    "StartupWMClass=mac-ai-switchboard",
    "x-scheme-handler/headroom",
  ]) {
    if (!desktop.includes(signal)) {
      fail(`src-tauri/linux/ai-switchboard.desktop is missing "${signal}"`);
    }
  }
}

// 3. Scripts + package.json wiring.
for (const rel of ["scripts/build-linux.sh", "scripts/install-linux.sh", "docs/linux.md"]) {
  checkFile(rel);
}
try {
  const pkg = JSON.parse(read("package.json"));
  if (!pkg.scripts?.["build:linux"]) {
    fail('package.json is missing the "build:linux" script');
  }
  if (!pkg.scripts?.["check:linux-bundle"]) {
    fail('package.json is missing the "check:linux-bundle" script');
  }
} catch (error) {
  fail(`package.json could not be read: ${error.message}`);
}

// 4. Rust source contract: Linux keychain + wheel + autostart seams stay present.
const rustSignals = [
  ["src-tauri/src/keychain.rs", ["target_os = \"linux\"", "secret-tool", "secrets-linux"]],
  ["src-tauri/src/runtime_distribution.rs", ["manylinux_2_28_x86_64", "manylinux_2_28_aarch64"]],
  ["src-tauri/src/state.rs", ["XDG autostart", "\"ai-switchboard\""]],
];
for (const [rel, signals] of rustSignals) {
  if (!checkFile(rel)) continue;
  const source = read(rel);
  for (const signal of signals) {
    if (!source.includes(signal)) {
      fail(`${rel} is missing Linux seam signal: ${signal}`);
    }
  }
}

// 5. Artifact inspection.
const outDir = path.join(repoRoot, "dist", "linux");
const candidateDirs = [outDir, path.join(repoRoot, "src-tauri", "target", "release", "bundle", "deb")];
const debDirs = [outDir, path.join(repoRoot, "src-tauri", "target", "release", "bundle", "deb")];
const appImageDirs = [outDir, path.join(repoRoot, "src-tauri", "target", "release", "bundle", "appimage")];
const rpmDirs = [outDir, path.join(repoRoot, "src-tauri", "target", "release", "bundle", "rpm")];

function findArtifacts(dirs, extension) {
  const byName = new Map();
  for (const dir of dirs) {
    if (!fs.existsSync(dir)) continue;
    for (const name of fs.readdirSync(dir)) {
      // Key on the kebab-case name so "AI Switchboard_…" (Cargo bundle output)
      // and "AI-Switchboard_…" (normalized dist/linux copy) are the same artifact.
      const key = name.replaceAll(" ", "-").toLowerCase();
      if (name.toLowerCase().endsWith(extension) && !byName.has(key)) {
        // First directory wins (dist/linux before the Cargo bundle output).
        byName.set(key, path.join(dir, name));
      }
    }
  }
  return [...byName.values()];
}

const debs = findArtifacts(debDirs, ".deb");
const appImages = findArtifacts(appImageDirs, ".appimage");
const rpms = findArtifacts(rpmDirs, ".rpm");

if (debs.length === 0 && appImages.length === 0 && rpms.length === 0) {
  const message = `No Linux bundle artifacts found in ${candidateDirs.join(" or ")}`;
  if (requireArtifacts) {
    fail(message);
  } else {
    notes.push(`${message} (skipping artifact inspection; run scripts/build-linux.sh first)`);
  }
}

let packageVersion = "";
try {
  packageVersion = JSON.parse(read("package.json")).version ?? "";
} catch {
  // package.json failures are reported above
}

function assertArtifactVersion(filePath) {
  if (!packageVersion) return;
  const name = path.basename(filePath);
  if (!name.includes(`_${packageVersion}_`) && !name.includes(`-${packageVersion}-`)) {
    fail(`${name} does not carry package.json version ${packageVersion}`);
  }
}

for (const deb of debs) {
  assertArtifactVersion(deb);
  let listing = "";
  try {
    listing = execFileSync("dpkg-deb", ["--contents", deb], { encoding: "utf8" });
  } catch (error) {
    fail(`dpkg-deb could not inspect ${path.basename(deb)}: ${error.message}`);
    continue;
  }
  for (const signal of [
    "usr/bin/mac-ai-switchboard",
    "usr/share/applications/AI Switchboard.desktop",
    "usr/share/icons/hicolor/256x256/apps/mac-ai-switchboard.png",
  ]) {
    if (!listing.includes(signal)) {
      fail(`${path.basename(deb)} does not contain ${signal}`);
    }
  }
  try {
    const control = execFileSync("dpkg-deb", ["--field", deb, "Package"], { encoding: "utf8" }).trim();
    const arch = execFileSync("dpkg-deb", ["--field", deb, "Architecture"], { encoding: "utf8" }).trim();
    notes.push(`deb: ${path.basename(deb)} package=${control} arch=${arch}`);
  } catch (error) {
    fail(`dpkg-deb could not read control fields from ${path.basename(deb)}: ${error.message}`);
  }
}

for (const appImage of appImages) {
  assertArtifactVersion(appImage);
  const stat = fs.statSync(appImage);
  const sizeMb = stat.size / (1024 * 1024);
  if (sizeMb < 20) {
    fail(`${path.basename(appImage)} is only ${sizeMb.toFixed(1)} MB; expected a bundled app`);
  }
  const mode = stat.mode & 0o111;
  if (mode === 0) {
    fail(`${path.basename(appImage)} is not executable`);
  }
  const header = Buffer.alloc(4);
  const fd = fs.openSync(appImage, "r");
  fs.readSync(fd, header, 0, 4, 0);
  fs.closeSync(fd);
  if (header.toString("hex") !== "7f454c46") {
    fail(`${path.basename(appImage)} does not start with an ELF header`);
  }
  notes.push(`appimage: ${path.basename(appImage)} ${sizeMb.toFixed(1)} MB`);
}

for (const rpm of rpms) {
  assertArtifactVersion(rpm);
  const stat = fs.statSync(rpm);
  const sizeMb = stat.size / (1024 * 1024);
  if (sizeMb < 10) {
    fail(`${path.basename(rpm)} is only ${sizeMb.toFixed(1)} MB; expected a bundled app`);
  }
  const header = Buffer.alloc(4);
  const fd = fs.openSync(rpm, "r");
  fs.readSync(fd, header, 0, 4, 0);
  fs.closeSync(fd);
  if (header.toString("hex") !== "edabeedb") {
    fail(`${path.basename(rpm)} does not start with the RPM lead magic`);
  }
  notes.push(`rpm: ${path.basename(rpm)} ${sizeMb.toFixed(1)} MB`);
}

// 6. Checksums, when the build script wrote them.
const sumsPath = path.join(outDir, "SHA256SUMS");
if (fs.existsSync(sumsPath)) {
  for (const line of fs.readFileSync(sumsPath, "utf8").split("\n")) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const [expected, ...rest] = trimmed.split(/\s+/);
    const fileName = rest.join(" ").replace(/^\*/, "");
    const filePath = path.join(outDir, fileName);
    if (!fs.existsSync(filePath)) {
      fail(`SHA256SUMS references missing file ${fileName}`);
      continue;
    }
    const actual = crypto.createHash("sha256").update(fs.readFileSync(filePath)).digest("hex");
    if (actual !== expected) {
      fail(`SHA256SUMS mismatch for ${fileName}`);
    }
  }
  notes.push("SHA256SUMS verified");
}

for (const note of notes) {
  console.log(`· ${note}`);
}

if (failures.length > 0) {
  console.error("Linux bundle check failed:");
  for (const failure of failures) {
    console.error(`  - ${failure}`);
  }
  process.exit(1);
}

console.log("Linux bundle check passed.");
