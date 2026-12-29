# OSS-inspired features (2026-12-28)

Implementation status of the suggestions in
[2026-12-28-oss-landscape.md](audits/2026-12-28-oss-landscape.md). Everything
below is local-first, content-free by default, and verified by unit tests plus
the headless CLI of the packaged desktop binary.

## Implemented in this pass

| Feature | Inspiration | Surface | Module |
| --- | --- | --- | --- |
| Request log summary + JSON/JSONL/CSV export | claude-code-router request logs | Transport observations panel (`get_request_log_summary`, `export_request_log`), headless `--print-request-log-summary`, `--export-request-log <json\|jsonl\|csv>` | `src-tauri/src/request_log.rs` (over `transport_observations`) |
| Provider preset catalogue | cc-switch provider presets | `get_provider_presets`, headless `--print-provider-presets` | `src-tauri/src/provider_presets.rs` |
| Provider failover policy + credential pool planning | claude-code-router fallbacks / LiteLLM fallbacks | `get_provider_failover_policy`, `save_provider_failover_policy`, `preview_provider_failover_plan`, headless `--print-provider-failover` | `src-tauri/src/provider_failover.rs` |
| MCP server registry (read-only, redacted) | cc-switch MCP manager | `get_mcp_registry_snapshot`, headless `--print-mcp-registry` | `src-tauri/src/mcp_registry.rs` |
| Skills / commands / agents / prompts inventory | cc-switch Skills & Prompts | `get_skills_prompts_inventory`, headless `--print-skills-inventory` | `src-tauri/src/skills_inventory.rs` |
| Rolling 5-hour usage blocks + threshold alert | ccusage billing blocks | `get_usage_block_snapshot`, `get_usage_alert_settings`, `save_usage_alert_settings`, headless `--print-usage-blocks` | `src-tauri/src/usage_blocks.rs` |
| Savings/usage ledger export (CSV + JSON, confidence preserved) | ccusage reports | `export_savings_ledger`, headless `--export-savings-ledger <json\|csv>` | `src-tauri/src/usage_export.rs` |

### Behaviour notes

- **Request log**: reuses the bounded (256-entry) content-free
  `TransportObservationRecorder`. The summary reports totals, success rate,
  p50/p95 latency (nearest-rank over completed entries), and route/outcome
  buckets. Exports never include bodies, headers, prompts, or secrets. The
  existing panel gained a backend summary line and “Copy JSON” / “Copy CSV”
  clipboard actions.
- **Provider presets**: offline data only (8 presets: Anthropic, OpenAI,
  OpenRouter, DeepSeek, Moonshot, Ollama, vLLM, llama.cpp). Loopback URLs are
  the only `localOnly` entries; presets never read or write credentials or
  client config.
- **Failover**: policy is stored in `<app data>/config/provider-failover.json`
  (validated: ≤8 targets, unique provider/model, 100–599 statuses, 1–8
  attempts). `preview_provider_failover_plan(attemptIndex, status,
  transportFailed, credentialPool)` returns the next target and the credential
  *account label* to use (rotation wraps; labels only, never secret values).
  Aligned with ADR-0007 observe-only routing: it plans, it does not rewrite
  live provider traffic.
- **MCP registry**: reads `~/.claude.json` (global + `projects.*.mcpServers`),
  `~/.claude/settings.json`, `~/.codex/config.toml` (`[mcp_servers.*]`),
  `~/.config/opencode/opencode.json` (`mcp`). Only names, transport, executable
  basename, URL host, and source path are exported; args, env, headers, and
  tokens are dropped. Entries named `repo-memory` / `ai-switchboard` /
  `headroom` are flagged `managedBySwitchboard`.
- **Skills inventory**: scans `~/.claude/{skills,commands,agents}`,
  `~/.codex/prompts`, `~/.config/opencode/{command,skill}`; metadata only
  (name, kind, path, size, mtime), capped at 500 items with a `truncated` flag.
- **Usage blocks**: groups normalized analytics events into rolling 5-hour
  blocks anchored at each block’s first event. With `planLimitTokens` set in
  `<app data>/config/usage-alerts.json`, reports `percentOfLimit` and sets
  `alert: "usage_threshold_reached"` at `thresholdPercent` (default 80);
  without a limit no percentage is invented.
- **Savings ledger export**: CSV/JSON over `NormalizedAnalyticsEventV1` with
  the confidence class preserved verbatim (`measured` / `estimated` /
  `inferred` / `unavailable`).

- **SB-Compress prompt engine**: local, deterministic token-aware compression in
  `crates/switchboard-core/src/prompt_compression` (verified lexical JSON compaction, exact arbitrary-text preservation,
  fail-closed admission, heuristic token estimates and separate reversible
  diagnostic run encoding; unsafe prompt selection and aliasing disabled),
  surfaced in the Optimization view's **Compression Studio** panel, Tauri
  commands (`compress_text`, `estimate_switchboard_tokens`,
  `get_compression_engine_info`) and CLI (`--compress-text`,
  `--print-compression-engine-info`). See
  [docs/compression-engine.md](compression-engine.md). Also includes a framed
  `SBZ1` LZ77 + canonical Huffman byte-stream codec (`compression/`).

## Not implemented (with reasons)

| Suggestion | Status | Reason |
| --- | --- | --- |
| Multi-protocol ingress (OpenAI Responses + Gemini) | Deferred | The intercept already proxies Anthropic Messages and OpenAI `/v1/responses`; adding a Gemini route changes the auth + accounting contract and needs the Headroom upstream to support the path — out of scope for a local-only change without upstream validation. |
| RTK recall integration | Blocked upstream | Pinned `rtk 0.42.4` (verified from the pinned Linux tarball and `rtk --help`) has no `recall` subcommand; revisit when a pinned RTK release ships it. |
| Local virtual keys / daily budgets | Deferred | `proxy_session_auth` already issues per-launch loopback bearer tokens; per-client budgets need a new enforcement point inside the intercept request path and a UI, which is a larger security-sensitive change. |
| Docs add-on bundle (MarkItDown OCR) | Deferred | Needs a new pinned wheel set and Linux/macOS wheel validation before it can be offered safely. |
| Provider failover executed against live traffic | By design | ADR-0007 keeps routing observe-only; the planner is ready to drive a future opt-in executor. |
