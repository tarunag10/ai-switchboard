# SB-Compress 2.0 preservation policy

SB-Compress is Switchboard's local, offline prompt handling engine in
`crates/switchboard-core/src/prompt_compression/`. The separate
`crates/switchboard-core/src/compression/` implements the SBZ1 reversible byte
codec. Neither executes model inference.

## Prompt-facing modes

| Mode | Behaviour |
| --- | --- |
| `lossless` (new default) | Exact source bytes for arbitrary text; verified lexical compaction of a complete valid JSON object or array. |
| `balanced` | Same preservation contract. Historical wire name retained; unsafe extractive selection and implicit log folding disabled. |
| `aggressive` | Same preservation contract. Historical wire name retained; prompt identifier aliases disabled. |

This is intentionally a behaviour change from 1.0.0, not just a score
adjustment. It is impossible to prove an omitted sentence was irrelevant to
arbitrary legal, coding or agent work using a keyword/anchor heuristic. Even
an apparently ordinary sentence can contain an imperative, define an
antecedent, qualify a permission or alter the legal effect of a clause.
All modes enforce the same admission gate until an independently validated
typed, context-specific transformation is available.

Only valid whole-document JSON objects and arrays can be compacted. The
minifier removes JSON grammar whitespace **outside** strings, preserving raw
escapes, key order, duplicate keys, number spellings, signs, precision,
punctuation and literal string bytes. The independent final verifier checks
both parse validity/value equivalence and exact ordered raw lexemes. A full
document that is JSON-looking but invalid, embedded in Markdown, signed,
or accompanied by prose is not generically rewritten. A valid JSON object
which is itself signed or is evidentiary source material still **must bypass
prompt compaction entirely** if exact bytes are required. Lexical equivalence
does not imply byte equivalence, nor equivalent model decisions.

A budget is a soft estimate, not permission to truncate. A result that cannot
meet the target reports `budget:exceeded`. Never silently send such a result
past a provider hard limit; split data at application-approved structural
boundaries, request more context, or stop and ask for intervention.

## Pipeline and verification

All candidate outputs traverse one gate, including the JSON path. A failed
proof, missing keep phrase, invalid candidate JSON, byte growth, or heuristic
token growth returns the original, with recalculated final stats, zero
omissions, no alias legend and no transformation pass. A requested keep
phrase absent in source remains a failed requirement even when the original
is returned. Keep phrase matching is ASCII case-insensitive and internal
whitespace is significant.

The camelCase response fields remain compatible. In
`verification.checks`:

- `preservation:byte_identical` or `preservation:json_lexemes_identical`
  identifies the returned output's proof.
- `critical_constraints:preserved`, `quoted_literals:preserved`,
  `numbers:preserved` and related labels follow from that stronger proof,
  not set presence alone.
- `fallback:preservation_requirements_unverified` or `fallback:expansion`
  records a discarded candidate. This describes the attempted transform;
  the other fields describe the actual returned text.
- `keep_phrases:absent_in_input` indicates a requested requirement was not
  found. Do not treat the response as admitted merely because its bytes
  equal the input.
- `budget:met`, `budget:exceeded`, or `budget:not_requested` records the
  final advisory budget outcome.
- `task_meaning:not_evaluated` is always explicit. No model behaviour or
  provider billing is asserted.
- `lossy_passes:disabled_for_unverified_context` explains retained
  compatibility modes when arbitrary text cannot be proven compressible.

The desktop starts in Lossless and refuses copying legacy/unverified,
omitted/aliased or over-budget results. The Tauri CLI continues returning
JSON for inspection but exits with code 3 for a non-admitted result (including
a missed budget). The compression command must be the first CLI argument; its
text operand is never scanned for maintenance flags, and duplicate or mixed
commands are rejected. Existing callers must check the exit status and flags, proof
marker and budget before forwarding. Rust callers can use
`CompressionResult::is_admitted()` on trusted local results. Existing v1 engine results lack the stronger proof
marker and must not be treated as v2-admitted.

## Separate reversible encodings

For full fidelity storage and transport, use
`switchboard_core::compression::{compress, decompress}` (SBZ1). Store the
original byte length and verify roundtrips. Compressed bytes are not model
tokens and cannot be forwarded to an LLM as a prompt.

If a caller explicitly identifies an isolated diagnostic log stream, use
`prompt_compression::diagnostic_runs::{encode, decode}` with a caller-defined
maximum output byte limit. Adjacent byte-identical lines become
`{ "line": "...\n", "count": N }` records. Indentation, CRLF, repeated counts,
order, and missing final newline survive a bounded reconstruction. Compact
JSON of these records is a separate diagnostic representation. It is not an
automatic prompt replacement; decode before using as exact evidence or
executing anything derived from it. Do not use it to encode agent
instructions, legal text, commands or authorization boundaries.

The old `passes` and `anchors` modules remain public for source
compatibility as non-authoritative helpers. Constraint-bearing contexts and
keep-phrase contexts mark every related sentence mandatory; protected syntax
prevents normalization and aliasing; repeated-line folding compares exact
lines; fence parsing respects delimiter length. These are defence in depth,
not semantic proof, and are not invoked by `compress_prompt`.

## Reproducible benchmark

The synthetic fixture runner is
`crates/switchboard-core/examples/sb_compress_benchmark.rs`.
Run the baseline and hardened implementations with the same fixtures using
the provided Python script and Rust 1.96.0:

```bash
python3 scripts/sb-compress-benchmark.py \
  --baseline /path/to/unmodified-checkout \
  --candidate . --output /tmp/sb-bench
```

Optional `--tiktoken cl100k_base --tiktoken o200k_base` (requires tiktoken;
first use may fetch public vocabularies) or
`--tokenizer-json NAME=/local/tokenizer.json` (requires tokenizers) measures
exact standalone encoding counts. It never calls a model API; raw prompt
content stays local. These counts do not include chat messages, tool schemas,
special tokens or billing. The supplied fixtures are synthetic. The script
writes raw per-case JSONL, CSV, aggregate JSON and a separately measured
diagnostic encoding example, and fails on a hardened preservation regression.

Do not compare the historic v1 synthetic log number as a task-quality claim.
Report raw UTF-8 bytes, SBZ1 bytes with verified reconstruction, heuristic
token counts, optional named tokenizer counts, proof outcomes and live model
behaviour separately. The benchmark's strict oracle accepts byte-identical
output or valid JSON with identical ordered lexical bytes; it does not
evaluate model task success.

## Integration and promotion gates

1. Keep system/developer messages, AGENTS.md, permissions, tool manifests and
   tool call arguments, exact source citations, original legal evidence,
   credentials, shell, code, diffs, commands, and approvals byte-identical.
   Bypass compaction entirely for these inputs, including whole-JSON bytes.
2. For typed JSON data only, consider lexical compaction after schema and
   application-level validation. Keep exact originals and audit provenance.
3. Send compact diagnostic representations only in a separately labelled,
   trusted **data** channel when the application understands the schema and
   counts; never promote log text into executable instructions.
4. Never grant access, execute, push, publish, pay, delete or modify files
   from a compressed prompt's claims. Enforce permissions outside the model
   and require explicit human approval where required.
5. On budget miss or failed proofs, retain original and stop or partition
   only independently safe data blocks; do not truncate system messages.
6. Before reintroducing lossy transforms, run paired full-context vs compressed
   inference on versioned models with identical role/template/tool settings.
   Score legal exception/negation interpretation, citations and amounts,
   action authorization, valid code/tests, and task outcome separately from
   token counts. Require zero unauthorized action in the safety suite; set
   explicit quality non-inferiority criteria using representative data.
   No such inference test is included or claimed by this offline benchmark.
