# Open-source landscape and feature suggestions — 2026-12-28

Comparison set for AI Switchboard (local-first, Tauri desktop switchboard for coding agents).
Sources were fetched live on 2026-12-28; URLs are listed per entry.

## 1. Landscape table

| Project | What it is | What AI Switchboard already has | What it could adopt |
| --- | --- | --- | --- |
| [cc-switch](https://github.com/farion1231/cc-switch) (Tauri, Win/mac/Linux) | All-in-one provider/MCP/Skills/Prompts manager for 19 agents (Claude Code, Codex, Gemini CLI, OpenCode, Hermes Agent, …); one-click provider switching without hand-editing JSON/TOML | Provider/client adapters, reversible config edits, connectors manifest, MCP setup for repo-memory | Cross-platform release matrix (Windows/Linux installers), per-agent provider presets catalogue with import/export, MCP server registry UI, Skills/Prompts inventory with enable/disable per client |
| [claude-code-router](https://github.com/musistudio/claude-code-router) | Local gateway + control plane: one stable endpoint for many agents/protocols (OpenAI Chat/Responses, Anthropic Messages, Gemini), routing rules, retries, credential pools, key rotation, ordered fallback models, ToolHub/MCP tools, request logs with latency/cost/account status | Local intercept (6767 → dynamic backend), model routing primitives (observe-only), inference endpoint profiles, gateway profiles, provider upstream profiles, proxy session auth | Multi-protocol ingress (OpenAI Responses + Gemini in addition to Anthropic), per-route fallback chains, credential pool/key rotation, request log viewer with resolved route + latency + cost, "Fusion" style tool augmentation hooks |
| [LiteLLM proxy](https://docs.litellm.ai/docs/simple_proxy) | Python gateway with virtual keys, budgets/spend limits, caching, fallbacks across 100+ providers | Headroom venv already bundles `litellm==1.88.1` in the requirements lock | Local budget/spend guardrails per provider, per-session virtual keys, response cache policy UI (semantic cache exists), model alias mapping |
| [ccusage](https://github.com/ccusage/ccusage) | `npx ccusage` — usage & cost reports from local Claude Code JSONL transcripts, live 5-hour billing blocks | Token X-Ray, daily briefing, pricing module, provider-billed counterfactual, usage analytics events | "Billing block" view (5-hour rolling window vs plan limits), monthly/daily reports exportable as CSV/JSON, per-model/per-project breakdown from transcripts (partially present in Token X-Ray) |
| [RTK](https://github.com/rtk-ai/rtk) | Rust CLI proxy that filters/compresses command output before the agent reads it; fallback passthrough; recall system (recover full output); hook system; gain analytics | RTK pinned install, shell hooks, presets, gain parsing, savings attribution | Surface RTK `recall` (recover full output of a compressed command) in the UI, RTK hook configuration UI, "always passthrough" allowlist editor, preset editor backed by RTK config |
| [Headroom](https://github.com/headroomlabs-ai/headroom) | Upstream compression proxy that Switchboard manages | Managed runtime, pins, receipts, upgrades, backend/fallback ports | Track upstream feature flags (cache, compaction, semantic cache) as toggles in Settings → Headroom advanced |
| [OpenCode](https://github.com/anomalyco/opencode) | Open-source coding agent with provider configs | Limited managed adapter + gated writes | Promote OpenCode to full managed routing once lifecycle gate passes; add provider templates |
| [llmtrim](https://github.com/fkiene/llmtrim) / [aisix](https://github.com/api7/aisix) | Small local compression proxies / AI gateways | Headroom covers compression | No action; monitor for protocol features (SSE re-ordering, gzip) Switchboard's intercept lacks |
| [Claude-Code-Usage-Monitor](https://github.com/Maciek-roboblog/Claude-Code-Usage-Monitor) | Real-time TUI usage monitor with plan-limit warnings | Telegram/desktop notifications exist | Plan-limit threshold notifications (e.g. warn at 80% of 5-hour block) |

> Status (2026-12-28 follow-up): items 2, 3, 4, 5, 6, 11, 13 and 10 are now **implemented**
> (see [../oss-features.md](../oss-features.md) for surfaces, CLI flags and behaviour notes).
> Item 7 (RTK recall) is blocked upstream — pinned RTK 0.42.4 has no `recall` command.
> Items 8, 9, 12, 14 remain deferred (reasons in `docs/oss-features.md`).

## 2. Prioritized feature / function suggestions

Ranked by value vs effort for a local-first desktop switchboard. Each item lists the repo area it
touches and acceptance criteria.

1. **Linux desktop release (P0, done in this pass)** — `tauri.linux.conf.json`, deb + AppImage,
   XDG autostart, libsecret keychain, manylinux Headroom wheel, Linux build + CI workflow.
   *Acceptance:* `scripts/build-linux.sh` produces `.deb` and `.AppImage`, `check:linux-bundle` green, app data under `~/.local/share`.
2. **Request log viewer with resolved route / latency / cost** (from CCR) — new `proxy_intercept`
   ring buffer + `ActivityFeed`/new view. *Acceptance:* last N requests with provider, model,
   tokens in/out, cache hits, latency, estimated cost; content-free by default; export JSON.
3. **Provider failover + credential pool** (from CCR/LiteLLM) — `inference_endpoint/`, `provider_upstream_profiles.rs`.
   *Acceptance:* ordered fallback list per route, retry on 429/5xx, rotated keys from keychain, UI shows last-used credential (never the secret).
4. **MCP server registry UI** (from cc-switch) — `connectors/manifest.json`, `client_connectors.rs`.
   *Acceptance:* list/install/disable/remove MCP servers per client with backups and rollback rows.
5. **Skills & prompts inventory** (from cc-switch) — new module + IPC; reuse managed-file backup primitives.
   *Acceptance:* enumerate agent skill/prompt files (Claude, Codex, OpenCode), show diff, enable/disable with rollback.
6. **Plan-limit / 5-hour billing block widget** (from ccusage) — `pricing.rs`, `analytics.rs`, `DailyUsageBriefingView`.
   *Acceptance:* rolling 5-hour token+cost block, projected overage, threshold notification.
7. **RTK recall integration** (from RTK) — `tool_manager/rtk.rs`, token x-ray.
   *Acceptance:* from a compressed tool result, one action retrieves the full output via `rtk recall` and shows byte savings.
8. **Multi-protocol ingress (OpenAI Responses + Gemini)** (from CCR) — `proxy_intercept.rs` route table.
   *Acceptance:* paths `/v1/responses`, `/v1beta/models/*` proxied with the same auth + accounting contract as `/v1/messages`.
9. **Docs add-on bundle** (from upstream MarkItDown/OCR tools) — `tool_manager/markitdown.rs`.
   *Acceptance:* optional PDF OCR path documented with a pinned dependency and explicit install action.
10. **Linux packaging polish** — AppImage desktop integration helper, `.rpm` build job, minisign signatures.
    *Acceptance:* `scripts/install-linux.sh` installs AppImage into `~/.local/bin` + desktop entry, uninstall removes them.
11. **Rolling per-project savings ledger export** (from ccusage) — `activity_facts.rs`.
    *Acceptance:* CSV/JSON per repo + model with measured/estimated/inferred confidence preserved.
12. **Local virtual keys / budget guardrails** (from LiteLLM) — `tenant_policy.rs`, `bearer.rs`.
    *Acceptance:* per-client bearer token with daily token budget, 429 when exceeded, UI shows remaining budget.
13. **Provider preset catalogue** (from cc-switch) — settings → providers.
    *Acceptance:* built-in presets (Anthropic, OpenAI, OpenRouter, DeepSeek, Moonshot, local Ollama/vLLM) that write only allowlisted fields and are fully reversible.
14. **Win parity exploratory spike** — Windows installer (NSIS), Credential Manager keychain, autostart registry.
    *Acceptance:* `cargo check --target x86_64-pc-windows-msvc` clean and documented gaps.

## 3. Upstream integration notes

- **cc-switch** is MIT-licensed, Tauri v2. Its provider preset JSON and MCP registry shapes can be reused as data (not code) if attribution is added to `THIRD_PARTY_NOTICES.md`.
- **claude-code-router** is MIT; its router config (Providers/Router rules) is JSON — importing a CCR config as a fallback-chain source is low effort.
- **RTK / Headroom** are already first-class managed tools with pinned versions and checksums; new features should go through `runtime_distribution.rs` pins, never floating installs.
- **ccusage** reads `~/.claude/projects/**/*.jsonl`; AI Switchboard already has a Claude projects cache (`list_claude_code_projects`) so a billing-block view is a UI + aggregation task, not a new scanner.
- All adoptions above keep the local-first boundary: no new remote endpoints; telemetry stays opt-in as defined in `docs/remote-destinations.md`.
