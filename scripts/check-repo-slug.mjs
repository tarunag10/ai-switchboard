#!/usr/bin/env node
// Docs check: every Markdown doc must use the real GitHub slug, and the
// install copy must keep a working clone command.
import fs from "node:fs";
import path from "node:path";

const root = process.cwd();
const canonicalSlug = "tarunag10/ai-switchboard";
const canonicalUrl = `https://github.com/${canonicalSlug}`;

// `(?![-\w])` keeps look-alike repos such as `tarunag10/Mac-AI-Switchboard-site`
// out of the failure list. Only the old repository slug must fail.
const stalePatterns = [
  /github\.com\/tarunag10\/mac-ai-switchboard(?![-\w])/i,
  /tarunag10%2Fmac--ai--switchboard/i,
  /tarunag10\/mac-ai-switchboard(?![-\w])/i,
];

const required = [
  {
    file: "README.md",
    needles: [canonicalUrl, `${canonicalUrl}.git`],
    message: "README.md must link the repository and show the clone command with the real slug",
  },
  {
    file: "docs/install.md",
    needles: [`${canonicalUrl}.git`],
    message: "docs/install.md must show the clone command with the real slug",
  },
];

const skipDirs = new Set([
  "node_modules",
  ".git",
  "target",
  "dist",
  "build",
  "coverage",
]);
const docExtensions = new Set([".md", ".mdx"]);

function collectDocs(directory) {
  const found = [];
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (skipDirs.has(entry.name) || entry.name.startsWith(".")) continue;
      found.push(...collectDocs(path.join(directory, entry.name)));
      continue;
    }
    if (!entry.isFile()) continue;
    if (!docExtensions.has(path.extname(entry.name).toLowerCase())) continue;
    found.push(path.join(directory, entry.name));
  }
  return found;
}

const failures = [];
const docs = [
  ...collectDocs(root).map((file) => path.relative(root, file)),
  "README.md",
].filter((file, index, all) => all.indexOf(file) === index);

for (const relative of docs) {
  const lines = fs.readFileSync(path.join(root, relative), "utf8").split("\n");
  lines.forEach((line, index) => {
    const stale = stalePatterns.some((pattern) => pattern.test(line));
    if (!stale) return;
    failures.push(
      `${relative}:${index + 1}: stale repository slug "${line.trim()}" -> use ${canonicalSlug}`,
    );
  });
}

for (const rule of required) {
  const absolute = path.join(root, rule.file);
  if (!fs.existsSync(absolute)) {
    failures.push(`${rule.file}: missing file`);
    continue;
  }
  const contents = fs.readFileSync(absolute, "utf8");
  for (const needle of rule.needles) {
    if (!contents.includes(needle)) {
      failures.push(`${rule.file}: ${rule.message} (missing ${needle})`);
    }
  }
}

if (failures.length > 0) {
  console.error("repository slug check failed:");
  for (const failure of failures) console.error(`- ${failure}`);
  process.exit(1);
}

console.log(
  JSON.stringify(
    { ok: true, canonicalSlug, scannedFiles: docs.length, rule: "docs must use the real GitHub slug" },
    null,
    2,
  ),
);
