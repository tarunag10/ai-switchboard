# AI Switchboard compression failure investigation and hardening — 2026-12-30

## Root cause (verified)

1. **Cold-start compression timeout bypassed compression on the first substantial request.**
   Headroom 0.27.0 has `HEADROOM_COMPRESSION_TIMEOUT_SECONDS=30` by default. Its Kompress
   ONNX compressor is loaded lazily on first compression: an isolated fresh proxy needed
   **33.2 s** for its first `/v1/compress` call (and the first chat completion after restart hit
   the 30 s timeout: 30,083 ms, `transforms_applied=[]`, `tokens_saved=0`, original forwarded).
   The recorded Malibu request `hr_1798590271_000002` (473,548 tokens, 558 messages) had
   `transforms_applied=[]`, 35,421 ms optimization latency and zero savings.
2. **Default protections skip short Hermes calls.** Malibu’s small requests contain only
   system + user; with default `skip_user_messages=true` and `skip_system_messages`,
   only `router:protected:user_message` is recorded, so zero savings is expected for those
   requests. Compressible content is tool/assistant history or user documents once
   `HEADROOM_COMPRESS_USER_MESSAGES=1` is enabled.
3. **Only Headroom was deployed.** SB-Compress lives in the repo Rust core/desktop surface;
   the Headroom proxy did not invoke it. (A CLI `switchboard compress` surface was added.)
4. **Token accounting in Headroom request logs is mixed-source.** `input_tokens_original`
   is an estimator, `input_tokens_optimized` is provider-reported usage, and `tokens_saved`
   is transform-reported; a no-transform record can show 486→440 while `tokens_saved=0`.
   `switchboard stats` now reports metadata, transform savings and bypass/no-transform count
   separately.
5. **Privacy defaults were loose.** Services ran with `--log-messages` (full prompts and
   responses in JSONL), logs/dirs were 664/775, and there was no retention/rotation.

## Fixes deployed

- Service drop-ins for `local`, `malibu`, `tarka`: `HEADROOM_COMPRESSION_TIMEOUT_SECONDS=120`,
  `HEADROOM_COMPRESS_USER_MESSAGES=1`, `UMask=0077`, `TimeoutStartSec=180` and
  `ExecStartPost=-switchboard warm --port <port>` to load Kompress before traffic.
- Removed `--log-messages` from all three service units; new request logs retain 17 metadata
  keys only (no `request_messages`, `compressed_messages` or `response_content`).
- Logs/directories secured to 700/600; legacy logs archived as gzip (600); retention config
  `config/retention.json` (10 MiB, 14 days, 5 backups, compression); daily user timer and
  30 s watchdog timer enabled.
- New independent CLI `switchboard` (repo `scripts/switchboard_control.py`, installed at
  `~/.local/bin/switchboard`) with `status`, `enable`, `disable`, `doctor`, `stats`, `warm`,
  `rotate`, `watchdog --once`.
- SB-Compress surfaced via `switchboard compress` Rust CLI subcommand for benchmarks;
  regression tests added in `crates/switchboard-cli/tests/compress_contract.rs`.

## Before/after benchmark (Malibu, hardened isolated canary, 9 synthetic categories)

All numbers are measured by `benchmarks/compression/run_benchmark.py`; provider-reported
prompt tokens; answers checked deterministically; 36 requests, 0 errors, 9/9 answers and
anchors/tool structure preserved for every config.

| case | direct tok | headroom tok (save%) | SB tok (save%) | combined tok (save%) | all answers |
|---|---:|---:|---:|---:|---|
| coding_agents | 5417 | 5417 (0.0%) | 4353 (19.6%) | 4353 (19.6%) | PASS |
| long_context_conversations | 8243 | 8243 (0.0%) | 6513 (21.0%) | 6513 (21.0%) | PASS |
| legal_reasoning | 6504 | 6504 (0.0%) | 6504 (0.0%) | 6504 (0.0%) | PASS |
| repository_analysis | 14029 | 8814 (37.2%) | 9919 (29.3%) | 6091 (56.6%) | PASS |
| terminal_output | 13456 | 2327 (82.7%) | 13448 (0.1%) | 2323 (82.7%) | PASS |
| structured_tool_calls | 10773 | 5431 (49.6%) | 8424 (21.8%) | 5233 (51.4%) | PASS |
| json_and_xml | 12993 | 7597 (41.5%) | 10865 (16.4%) | 11230 (13.6%) | PASS |
| streaming | 7889 | 7889 (0.0%) | 929 (88.2%) | 929 (88.2%) | PASS |
| multi_turn_agent_workflow | 14267 | 8748 (38.7%) | 10816 (24.2%) | 6536 (54.2%) | PASS |

Aggregate (9 cases):

```
direct: tokens=93571 savings=0.00% comp_ms_sum=0 avg=0 max=0 answers=9/9 anchors=9/9 tools=9/9 errors=0 ttft_s=1.509 stream_elapsed=1.568
headroom: tokens=60970 savings=34.84% comp_ms_sum=137422 avg=15269 max=25734 answers=9/9 anchors=9/9 tools=9/9 errors=0 ttft_s=1.661 stream_elapsed=1.692
sb_compress: tokens=71771 savings=23.30% comp_ms_sum=1525 avg=169 max=224 answers=9/9 anchors=9/9 tools=9/9 errors=0 ttft_s=1.349 stream_elapsed=1.359
combined: tokens=49712 savings=46.87% comp_ms_sum=66388 avg=7376 max=21200 answers=9/9 anchors=9/9 tools=9/9 errors=0 ttft_s=1.643 stream_elapsed=1.672
```

Before/after cold-start evidence: default proxy first compression timeout 30,083 ms →
`tokens_saved=0`; after warm+timeout change a warm probe completed in 8.12 s and first
benchmark Headroom requests compressed (overall 34.84% provider-token reduction, all
answers/anchors/tool-call IDs preserved).

### Tarka confirmation smoke tests

- Direct `https://tarka.rest/v1` and proxy `127.0.0.1:6771` inference returned HTTP 200;
  live post-deployment simple calls returned content and usage (direct 9→2 and 35→9 tokens;
  proxy same) and streaming works through the proxy.
- Coding case (direct/headroom/SB/combined): all answered `17`; prompt tokens 5428 / 5428 /
  4364 / 4364 (SB and combined saved 19.6%).
- Legal case: all four configs answered `15 March 2027`; all preserved anchors; no proxy
  savings on the dense citation payload.
- Structured case: Tarka returned reasoning-only or empty `content` for direct too (model
  response style); Headroom still reduced prompt tokens 10,784→5,457.

## Emergency bypass / recovery verification (live)

`switchboard disable` then `switchboard enable` run in one transaction:

- disable restored all original direct endpoints: `True`
- enable reapplied all proxy endpoints: `True`
- unrelated config preserved: `True` (35 keys before/after;
  sessions 65→65; state.db present)
- direct provider inference after disable: Malibu HTTP 200
  (1.3 s), Tarka HTTP 200
  (1.49 s)
- proxy inference after enable: Malibu HTTP 200
  (3.08 s), Tarka HTTP
  200 (4.11 s)
- watchdog killed/recovered local service in one bounded pass (`switchboard watchdog --once`);
  automatic direct-route fallback covered by unit test.

## Known limitations

- Headroom Kompress (CPU ONNX) takes seconds for large prose (avg 15.3 s across the 9-case
  benchmark; max 25.7 s); timeout is now 120 s. SB-Compress local pass is much faster
  (avg 169 ms) but less aggressive alone; combined gives best savings.
- Headroom token log fields still mix estimator/provider token counts; use `tokens_saved`
  and `switchboard stats` bypass count for accounting.
- Tarka structured synthetic answer returned empty content from the model itself; not a
  proxy failure.
- Service watchdogs repair local proxy health; per-request fallback relies on Hermes'
  configured fallback provider and automatic direct-route restore when all proxies fail.
