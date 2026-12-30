# Compression benchmark

Synthetic benchmark suite covering coding agents, long-context conversations, legal
reasoning, repository analysis, terminal output, structured tool calls, JSON/XML,
streaming responses and multi-turn agent workflows.

Build the local compressor CLI once:

```sh
cd crates/switchboard-cli && cargo build --offline
```

Run against a hardened proxy instance (example: isolated canary port 6789):

```sh
/usr/bin/python3 benchmarks/compression/run_benchmark.py \
  --provider malibu --proxy-port 6789 \
  --output /tmp/bench.json
```

Configs compared: direct provider endpoint, Headroom proxy (`/v1/compress` + chat),
SB-Compress local pre-pass (`switchboard compress`), and combined SB-Compress → Headroom.
The script reports provider-reported prompt tokens, compression latency, end-to-end
latency, TTFT for the streaming case, transforms, anchor preservation, tool-call ID
preservation, and deterministic answer correctness. Nothing is estimated or fabricated.
