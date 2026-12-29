# SB-Compress — Switchboard's local token compression engine

SB-Compress is Switchboard's own offline prompt-compression engine. It lives in
`crates/switchboard-core/src/prompt_compression/` (token-aware text engine) and
`crates/switchboard-core/src/compression/` (framed `SBZ1` byte-stream codec),
and is exposed through Tauri commands, the desktop **Compression Studio** panel
and headless CLI flags. It never calls the network and never persists prompt
content; results are returned in memory only.

Headroom remains the managed runtime proxy/compressor for routed LLM traffic.
SB-Compress is the deterministic, user-inspectable engine for compressing
prompts, tool output and context before they are pasted or sent, with explicit
verification evidence for what was kept.

## Modes

| Mode | Passes | Use when |
| --- | --- | --- |
| `lossless` | JSON minify (semantic roundtrip), whitespace normalization | You need identical words and structure, only fewer formatting tokens. |
| `balanced` (default) | Lossless + repeated-line folding + anchor-guarded sentence selection (default target 72% of estimated tokens) | Everyday prompts, logs and tool output where filler prose can go. |
| `aggressive` | Balanced (default target 45%) + reversible identifier alias table | Long repetitive context with long identifiers; target as low as 45% while anchors stay intact. |

An explicit `tokenBudget` overrides the default target. With a huge budget no
sentence is dropped; with a tiny budget every anchor-bearing sentence is still
kept and at least one sentence always survives. The engine never returns a
larger token estimate than the input (it falls back to the original).

## Algorithms

### `switchboard-heuristic-v1` token estimator (`tokens.rs`)

Deterministic, dependency-free approximation of BPE token counts: ~4 characters
per prose token, one token per newline, camelCase/snake_case/digit boundaries
split into sub-pieces, ASCII punctuation clusters cost less than letters, and
non-ASCII characters cost one token each. Token numbers are reported with
confidence `estimated` — they are reproducible but not a vendor tokenizer.

### Lossless JSON minification (`try_minify_json`)

Whole-document JSON objects/arrays are parsed with `serde_json` and emitted
compactly. The output is re-parsed and compared for `Value` equality, so the
verification record reports `jsonValid: true` only on a semantic roundtrip.

### Whitespace normalization (`passes::normalize_whitespace`)

Normalizes CRLF, strips trailing spaces, collapses runs of blank lines to one,
and (outside `lossless`) collapses inline space/tab runs while preserving
leading indentation.

### Repeated-line folding (`passes::fold_repeated_lines`)

Consecutive identical prose lines (≤160 chars, runs of 3+) fold to one line
with an `[xN]` suffix. Headings, fenced code and lines starting with backticks
are left intact; the first occurrence keeps every anchor (numbers, identifiers,
URLs, quotes) so verification still finds all of them.

### Anchor-guarded extractive compression (`anchors.rs`, `passes::build_sentences`, `passes::select_sentences`)

1. Extract anchors: fenced code blocks (verbatim), URLs, double-quoted
   literals, numeric tokens (decimals, thousands separators, times, hex,
   percentages) and code-like identifiers (`snake_case`, `camelCase`,
   mixed alphanumeric).
2. Split prose into sentences on newlines and `.`/`!`/`?` boundaries.
3. Every sentence containing an anchor, a user `keepPhrases` entry, or a
   Markdown heading is **mandatory**.
4. Optional sentences are scored by inverse-document-frequency term salience,
   position priors (opening/closing), constraint keywords (`must`, `never`,
   `required`, `error`, ...) with a length penalty; selection is greedy with a
   Jaccard diversity penalty until the token budget is met.
5. Omitted sentences are counted and marked with `[omitted N sentences]` at the
   end of the prose section; code blocks remain in place.

### Reversible alias table (`passes::alias_repeated_identifiers`)

In `aggressive` mode, prose (never fenced code) replaces identifiers of length
≥10 that repeat ≥3 times with `§1`, `§2`, … and prepends `Legend: §1 = name; …`.
The pass is kept only if the legend pays for itself in estimated tokens.
`verification.identifiersPreserved` checks identifiers after expanding aliases
back through the legend (`alias_table:reversible`).

### `SBZ1` framed byte codec (`compression/`)

For callers that want actual byte compression (storage, transport, fixtures),
`switchboard_core::compression` provides a deterministic framed stream: `SBZ1`
magic, method byte, original length, greedy LZ77 matcher (32 KiB window,
bounded hash chains, max match 258) + canonical Huffman coder over a fixed
513-symbol alphabet with a stored fallback, validated decoding and corruption
fuzzing (truncation, bit flips, garbage) in 16 tests.

## Verification evidence

Every result carries `verification`:

- `anchorsPreserved` — fenced code blocks, URLs, quoted literals and keep
  phrases are present in the output;
- `numbersPreserved`, `identifiersPreserved` — all extracted numbers and
  identifiers (after alias expansion) are present;
- `jsonValid` — `true`/`false` for whole-JSON input, `null` otherwise;
- `checks` — human-readable per-check labels shown in the UI checklist;
- `confidence` — always `"estimated"` for token counts.

The result JSON is camelCase and matches the TypeScript contract in
`src/lib/compressionStudio.ts`.

## Surfaces

- **Desktop UI:** Optimization view → **Compression Studio** panel
  (`src/components/CompressionStudioPanel.tsx`), with mode selection, optional
  token budget, comma/newline keep-phrases, before/after token/char/byte stats,
  verification checklist, applied passes, legend, copy output and error states.
- **Tauri commands:** `compress_text(text, options) -> JSON string`,
  `estimate_switchboard_tokens(text)`, `get_compression_engine_info()` in
  `src-tauri/src/prompt_compression_commands.rs`.
- **CLI:**

  ```bash
  mac-ai-switchboard --print-compression-engine-info
  mac-ai-switchboard --compress-text "Filler sentence. Set port 8080." \
    --compression-mode balanced --token-budget 12
  ```

- **Library API:** `switchboard_core::prompt_compression::{compress_prompt,
  estimate_tokens, engine_info, CompressionOptions, CompressionMode}`.

## Tests

- `crates/switchboard-core/src/prompt_compression/{tokens,anchors,passes,tests}.rs`
  — 36 unit + property tests, including 80 randomized documents × 3 modes
  checking anchor/number/identifier invariants, lossless word-sequence
  preservation and non-expansion, plus 40 randomized JSON roundtrips.
- `crates/switchboard-core/src/compression/tests.rs` — 16 roundtrip, bounds and
  corruption-fuzz tests for the `SBZ1` byte codec.
- `src-tauri/src/prompt_compression_commands.rs` — 5 command contract tests.
- `src/lib/compressionStudio.test.ts` +
  `src/components/CompressionStudioPanel.test.tsx` — 22 frontend tests.

Run locally:

```bash
cd crates/switchboard-core && cargo test
npx vitest run src/lib/compressionStudio.test.ts src/components/CompressionStudioPanel.test.tsx
```

## Measured examples (CLI smoke, synthetic fixtures)

Run from the built binary with `--compress-text`; token counts use
`switchboard-heuristic-v1` (estimated):

| Fixture | Mode | Tokens before → after | Savings | Passes | Verification |
| --- | --- | --- | --- | --- | --- |
| 120 identical anchored log lines + done line | balanced | 1593 → 19 | 98.8% | `log_fold` | anchors/numbers/identifiers preserved |
| Same log lines | lossless | 1593 → 1593 | 0.0% | none | preserved |
| 3× prose paragraph with 8 anchors, budget 80 | balanced | 433 → 178 | 58.9% | `whitespace_normalize`, `extractive_anchor_guard` | all anchors, numbers, identifiers and keep phrase preserved |
| 25-item JSON user array, pretty printed | lossless / balanced / aggressive | 801 → 572 | 28.6% | `json_minify` | semantic JSON roundtrip `jsonValid: true` |

These fixtures are synthetic and illustrative; deterministic property tests cover
randomized documents and JSON inputs, and the engine never returns a larger
token estimate than the input.

## Limitations

- Token counts are heuristic estimates, not provider-exact tokenizer counts.
- Compression is extractive (sentence selection, folding, aliasing), not a
  learned abstractive summarizer; this keeps it deterministic, offline and
  verifiable.
- Sentence salience uses a compact English stopword list; non-English prose is
  still anchor-guarded and budgeted, but salience ranking is less informed.
- Whole-JSON minification serializes maps with sorted keys (`serde_json`
  default), preserving JSON semantics rather than original key order.
