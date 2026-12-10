# LLMLingua-2 local sidecar adapter

Status: blocked and shadow-only. This page describes the adapter contract, not a shipped feature.

## What the upstream project is

[LLMLingua](https://github.com/microsoft/LLMLingua) is a Microsoft Research project that compresses prompts before they reach an LLM. It scores tokens with a small model and drops the low-value ones. The paper reports up to 20x compression for LLMLingua and a faster BERT-level encoder for LLMLingua-2.

There is no Microsoft repository named "AI Tokenizer". The name in that description does not match a real Microsoft project. LLMLingua is the project that compresses tokens and lowers token usage.

Compression is lossy. It can delete code, numbers, and identifiers. For that reason Switchboard does not place it on the live request path.

## Why it stays blocked

| Gate | State |
| --- | --- |
| Local model installed | Not recorded |
| Quality baseline on golden fixtures | Not recorded |
| Protected content byte-identical | Adapter enforces; no recorded fixture run |
| Fail-open latency | Adapter enforces; cold start not measured |
| Provider-billed counterfactual | Not recorded |

See [../llmlingua-2-requirements.md](../llmlingua-2-requirements.md) and [../../fixtures/llmlingua-promotion-evidence.json](../../fixtures/llmlingua-promotion-evidence.json).

## Adapter boundary

`src/lib/llmlinguaAdapter.ts` owns the contract:

- `buildLlmlinguaCompressRequest(prompt, options)` returns either a skip reason or a sidecar request.
- `applyLlmlinguaCompressResponse(original, response, options)` returns the compressed prompt or the original prompt (fail open).
- `extractProtectedSpans(prompt)` finds fenced code, inline code, URLs, file paths, and secret-like markers.
- `LLMLINGUA_LIVE_ROUTING_ENABLED` is `false`.

The adapter does no network I/O. A user-installed sidecar owns transport and model loading. Readiness uses `LLMLINGUA_2_EXECUTABLE` and `LLMLINGUA_2_PATH` and stays loopback-only.

### Request

```json
{
  "context": "prompt text",
  "rate": 0.5,
  "force_tokens": ["src-tauri/src/state.rs", "https://example.com/docs"],
  "force_reserve_digit": true,
  "drop_consecutive": true
}
```

The field names follow `PromptCompressor.compress_prompt` so a thin sidecar can map them through.

### Reply

```json
{ "ok": true, "compressedPrompt": "shorter text", "latencyMs": 320 }
```

### Fail-open rules

The adapter returns the original prompt when:

- the sidecar returns an error or no prompt;
- the reply takes longer than the latency budget;
- the reply is not smaller;
- any protected span is not byte-identical;
- the estimated ratio misses the requested budget.

Every applied saving is labelled `estimated`. It is never reported as measured until a provider-billed counterfactual pair exists.

## Gate command

```bash
npm run check:llmlingua-promotion-gate
```

This check also runs inside `npm run check:comprehensive-compression-plan`.
