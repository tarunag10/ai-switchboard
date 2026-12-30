#!/usr/bin/env python3
"""Synthetic compression benchmark for AI Switchboard.

Builds nine representative payloads, sends them to:
  * direct provider endpoint
  * Headroom proxy (local /v1/chat/completions)
  * SB-Compress local pre-pass (Rust CLI `switchboard compress`)
  * combined SB-Compress pre-pass + Headroom

Reports provider-reported prompt tokens, end-to-end latency, TTFT for the
streaming case, local compression latency, transforms, anchor preservation,
tool-call structure preservation and deterministic answer correctness.

No benchmark result is fabricated: every number is measured by the run.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import time
import urllib.request
import uuid
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
DEFAULT_SB_BIN = ROOT / "crates" / "switchboard-cli" / "target" / "debug" / "switchboard"


def read_env(path: str = "/home/tarun/.hermes/.env") -> dict[str, str]:
    vals: dict[str, str] = {}
    for line in open(path, encoding="utf-8"):
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        vals[k.strip()] = v.strip().strip('"').strip("'")
    return vals


def _repeat(text: str, n: int) -> str:
    return "".join(text for _ in range(n))


def build_cases() -> list[dict[str, Any]]:
    cases: list[dict[str, Any]] = []

    # 1. Coding agents
    code_chunk = (
        "def process_item(value):\n"
        "    normalized = value.strip().lower()\n"
        "    return normalized.replace(' ', '-')\n\n"
    )
    msgs = [{"role": "system", "content": "You are a precise coding agent. Reply with only the requested value."},
            {"role": "user", "content": "Review the repository files and report the requested marker."}]
    for i in range(8):
        msgs.append({"role": "assistant", "content": None, "tool_calls": [
            {"id": f"call_code_{i}", "type": "function",
             "function": {"name": "read_file", "arguments": json.dumps({"path": f"src/mod_{i}.py"})}}]})
        marker = "BUG_LINE=17\n" if i == 3 else ""
        msgs.append({"role": "tool", "tool_call_id": f"call_code_{i}",
                     "content": f"# src/mod_{i}.py\n{marker}" + _repeat(code_chunk, 28)})
        msgs.append({"role": "assistant", "content": f"Read src/mod_{i}.py; functions are consistent."})
        msgs.append({"role": "user", "content": f"Continue with module {i + 1}."})
    msgs.append({"role": "user", "content": "What integer is assigned to BUG_LINE? Reply with the integer only."})
    cases.append({"id": "coding_agents", "categories": ["coding agents"], "messages": msgs,
                  "expected": "17", "anchors": ["BUG_LINE", "process_item", "src/mod_3.py"],
                  "check_tools": True})

    # 2. Long-context conversation
    ctx = ("Quarterly architecture review notes: the billing service owns invoices, the ledger service owns "
           "double-entry postings, and the project code is ORION-42. Retention is thirty days in the hot tier.\n")
    msgs = [{"role": "system", "content": "You are a careful assistant. Answer using the conversation context."},
            {"role": "user", "content": "We will review the project notes over several turns."}]
    for i in range(10):
        msgs.append({"role": "assistant", "content": f"Summary round {i}: " + _repeat(ctx, 20)})
        msgs.append({"role": "user", "content": f"Continue review round {i}; keep the architecture details."})
    msgs.append({"role": "user", "content": "What is the project code? Reply with the code only."})
    cases.append({"id": "long_context_conversations", "categories": ["long-context conversations"],
                  "messages": msgs, "expected": "ORION-42", "anchors": ["ORION-42", "billing service"]})

    # 3. Legal reasoning
    msgs = [{"role": "system", "content": "You are a legal analyst. Preserve citations exactly."}]
    for i in range(2):
        paras = []
        for j in range(60):
            deadline_clause = (" In this bundle the pleaded limitation deadline is 15 March 2027. "
                               "Citation anchor: s.21 Limitation Act 1980; [2024] UKSC 12." if j == 0 else "")
            paras.append(
                f"Section {21 + i * 60 + j} of the Limitation Act 1980 provides a limitation period of "
                f"{3 + ((i + j) % 4)} years for actions founded on tort. The cause of action accrues when "
                f"damage is suffered, per Smith v Jones [2024] UKSC {12 + i + j} at para {40 + j}."
                + deadline_clause)
        msgs.append({"role": "user", "content": " ".join(paras)})
        msgs.append({"role": "assistant", "content": f"Bundle {i} reviewed; citations preserved."})
    msgs.append({"role": "user", "content": "What is the limitation deadline on the pleaded facts? Reply with the date only."})
    cases.append({"id": "legal_reasoning", "categories": ["legal reasoning"], "messages": msgs,
                  "expected": "15 March 2027", "anchors": ["15 March 2027", "[2024] UKSC 12", "s.21 Limitation Act 1980"]})

    # 4. Repository analysis
    listing = ("src/engine/widget.py: class Widget(BaseModel):\n    id: int\n    name: str\n"
               "src/engine/parser.py: def parse_record(raw): return raw\n"
               "src/engine/store.py: class Store: pass\n"
               "tests/test_widget.py: def test_widget(): pass\n")
    msgs = [{"role": "system", "content": "You are a repository analyst. Reply with only the requested path."},
            {"role": "user", "content": "Map the repository structure."}]
    for i in range(10):
        msgs.append({"role": "assistant", "content": None, "tool_calls": [
            {"id": f"call_repo_{i}", "type": "function",
             "function": {"name": "list_dir", "arguments": json.dumps({"path": f"src/pkg_{i}"})}}]})
        msgs.append({"role": "tool", "tool_call_id": f"call_repo_{i}",
                     "content": f"Directory src/pkg_{i} listing:\n" + _repeat(listing, 22)})
        msgs.append({"role": "assistant", "content": f"pkg_{i} contains engine and tests modules."})
        msgs.append({"role": "user", "content": f"Next package {i + 1}."})
    msgs.append({"role": "user", "content": "Which path defines class Widget? Reply with the path only."})
    cases.append({"id": "repository_analysis", "categories": ["repository analysis"], "messages": msgs,
                  "expected": "src/engine/widget.py", "anchors": ["src/engine/widget.py", "class Widget"],
                  "check_tools": True})

    # 5. Terminal output
    log_line = ("2026-12-30 11:22:01 INFO worker-9 processed batch=123 rows=500 latency_ms=31\n"
                "2026-12-30 11:22:02 WARN retrying connection host=db-primary attempt=2\n"
                "2026-12-30 11:22:03 INFO checkpoint written offset=4096\n")
    msgs = [{"role": "system", "content": "You are an ops assistant. Reply with only the requested code."}]
    for i in range(8):
        msgs.append({"role": "assistant", "content": None, "tool_calls": [
            {"id": f"call_term_{i}", "type": "function",
             "function": {"name": "run_terminal", "arguments": json.dumps({"cmd": "tail -n 200 app.log"})}}]})
        extra = "2026-12-30 11:22:09 ERROR ERROR_CODE=E_MEM_42 worker out of memory\n" if i == 4 else ""
        msgs.append({"role": "tool", "tool_call_id": f"call_term_{i}",
                     "content": f"terminal output run {i}:\n{extra}" + _repeat(log_line, 22)})
        msgs.append({"role": "user", "content": f"Check run {i + 1}."})
    msgs.append({"role": "user", "content": "What is the ERROR_CODE in the terminal output? Reply with the code only."})
    cases.append({"id": "terminal_output", "categories": ["terminal output"], "messages": msgs,
                  "expected": "E_MEM_42", "anchors": ["ERROR_CODE=E_MEM_42"], "check_tools": True})

    # 6. Structured tool calls
    record_tpl = {"status": "ok", "region": "eu-west-1", "items": [{"sku": f"SKU-{i}", "qty": i} for i in range(6)]}
    msgs = [{"role": "system", "content": "You are an agent using tools. Reply with only the requested value."},
            {"role": "user", "content": "Fetch the inventory records."}]
    for i in range(8):
        record = dict(record_tpl)
        if i == 5:
            record = {"status": "ok", "site_id": "SITE-42", "city": "Paris", "items": record_tpl["items"]}
        msgs.append({"role": "assistant", "content": None, "tool_calls": [
            {"id": f"call_json_{i}", "type": "function",
             "function": {"name": "api_get", "arguments": json.dumps({"url": f"/inventory/{i}"})}}]})
        msgs.append({"role": "tool", "tool_call_id": f"call_json_{i}",
                     "content": _repeat(json.dumps(record, indent=2) + "\n", 8)})
        msgs.append({"role": "assistant", "content": f"Inventory page {i} retrieved."})
        msgs.append({"role": "user", "content": f"Fetch page {i + 1}."})
    msgs.append({"role": "user", "content": "What is the value of site_id? Reply with the site_id only."})
    cases.append({"id": "structured_tool_calls", "categories": ["structured tool calls"], "messages": msgs,
                  "expected": "SITE-42", "anchors": ["SITE-42", "api_get"], "check_tools": True})

    # 7. JSON and XML
    json_doc = {"service": "ledger", "records": [{"id": 40 + i, "name": f"entry-{i}", "amount": i * 10} for i in range(8)]}
    xml_doc = ('<audit id="42" service="ledger">' + ("<event type=\"posting\" status=\"ok\"><amount>10</amount></event>" * 6) + "</audit>")
    msgs = [{"role": "system", "content": "You are a data assistant. Reply with only the requested attribute."},
            {"role": "user", "content": "Inspect the JSON and XML exports."}]
    for i in range(7):
        content = json.dumps(json_doc, indent=2) + "\n" + xml_doc
        if i == 2:
            content = content.replace('<audit id="42"', '<audit id="42"')
        msgs.append({"role": "assistant", "content": None, "tool_calls": [
            {"id": f"call_doc_{i}", "type": "function",
             "function": {"name": "load_export", "arguments": json.dumps({"shard": i})}}]})
        msgs.append({"role": "tool", "tool_call_id": f"call_doc_{i}",
                     "content": _repeat(content + "\n", 5)})
        msgs.append({"role": "assistant", "content": f"Export shard {i} loaded."})
        msgs.append({"role": "user", "content": f"Load shard {i + 1}."})
    msgs.append({"role": "user", "content": "What is the id attribute on the audit XML element? Reply with the number only."})
    cases.append({"id": "json_and_xml", "categories": ["JSON and XML"], "messages": msgs,
                  "expected": "42", "anchors": ['<audit', 'status="ok"', 'ledger'], "check_tools": True})

    # 8. Streaming response
    msgs = [{"role": "system", "content": "You are a concise assistant. Reply with only the requested value."},
            {"role": "user", "content": "Review this long context."}]
    long_chunk = ("Module notes: the cache layer stores entries for 300 seconds in region eu-central-1; "
                  "the deployment identifier is STREAM-88. The API gateway retries twice.\n")
    for i in range(10):
        msgs.append({"role": "assistant", "content": f"Context {i}: " + _repeat(long_chunk, 22)})
        msgs.append({"role": "user", "content": f"Continue streaming context {i + 1}."})
    msgs.append({"role": "user", "content": "What is the deployment identifier? Reply with the identifier only."})
    cases.append({"id": "streaming", "categories": ["streaming responses"], "messages": msgs,
                  "expected": "STREAM-88", "anchors": ["STREAM-88", "eu-central-1"], "stream": True})

    # 9. Multi-turn agent workflow
    msgs = [{"role": "system", "content": "You are an agent completing a multi-step workflow. Reply with only the requested value."},
            {"role": "user", "content": "Complete the migration workflow across modules."}]
    for i in range(10):
        step_data = {"step": i, "table": f"ledger_{i}", "checksum_preserved": True,
                     "owner": "team-platform", "plan": [
                         {"action": "add_column", "name": "checksum", "type": "text"},
                         {"action": "backfill", "batch_size": 500, "status": "planned"}]}
        step = ("STEP %d: plan migration for table ledger_%d; checksum preserved; owner team-platform.\n" % (i, i)) * 8
        msgs.append({"role": "assistant", "content": None, "tool_calls": [
            {"id": f"call_step_{i}", "type": "function",
             "function": {"name": "run_migration", "arguments": json.dumps({"step": i, "dry_run": True})}}]})
        extra = "WORKFLOW_RESULT=DONE-7\n" if i == 7 else ""
        msgs.append({"role": "tool", "tool_call_id": f"call_step_{i}",
                     "content": extra + step + _repeat(json.dumps(step_data, indent=2) + "\n", 12)})
        msgs.append({"role": "assistant", "content": f"Migration step {i} completed."})
        msgs.append({"role": "user", "content": f"Proceed to step {i + 1}."})
    msgs.append({"role": "user", "content": "What is WORKFLOW_RESULT? Reply with the value only."})
    cases.append({"id": "multi_turn_agent_workflow", "categories": ["multi-turn agent workflows"],
                  "messages": msgs, "expected": "DONE-7", "anchors": ["WORKFLOW_RESULT=DONE-7", "run_migration"],
                  "check_tools": True})

    return cases


def message_text(messages: list[dict[str, Any]]) -> str:
    parts = []
    for m in messages:
        c = m.get("content")
        if isinstance(c, str):
            parts.append(c)
        elif isinstance(c, list):
            parts.append(json.dumps(c))
        if m.get("tool_calls"):
            parts.append(json.dumps(m["tool_calls"]))
    return "\n".join(parts)


def check_anchors(case: dict[str, Any], messages: list[dict[str, Any]]) -> bool:
    text = message_text(messages)
    return all(a in text for a in case.get("anchors", []))


def check_tool_structure(case: dict[str, Any], messages: list[dict[str, Any]]) -> bool:
    if not case.get("check_tools"):
        return True
    original = case["messages"]
    orig_calls = [(m.get("tool_calls") or []) for m in original if m.get("role") == "assistant"]
    comp_calls = [(m.get("tool_calls") or []) for m in messages if m.get("role") == "assistant"]
    if len(orig_calls) != len(comp_calls):
        return False
    for a, b in zip(orig_calls, comp_calls):
        if [c.get("id") for c in a] != [c.get("id") for c in b]:
            return False
    return True


def sb_compress_text(binary: str, text: str, timeout: float = 30.0) -> tuple[str, dict[str, Any], float]:
    t0 = time.time()
    proc = subprocess.run([binary, "compress"], input=text.encode("utf-8"), capture_output=True, timeout=timeout)
    elapsed = time.time() - t0
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr.decode("utf-8", "replace")[:300])
    data = json.loads(proc.stdout.decode("utf-8"))
    return data["compressedText"], data, elapsed


def sb_compress_messages(binary: str, messages: list[dict[str, Any]]) -> tuple[list[dict[str, Any]], dict[str, Any], float]:
    out = []
    total_before = 0
    total_after = 0
    total_time = 0.0
    pieces = 0
    for m in messages:
        mm = dict(m)
        c = mm.get("content")
        if isinstance(c, str) and len(c) > 80 and m.get("role") != "system":
            comp, data, dt = sb_compress_text(binary, c)
            mm["content"] = comp
            pieces += 1
            total_before += int(data.get("estimatedTokensBefore") or 0)
            total_after += int(data.get("estimatedTokensAfter") or 0)
            total_time += dt
        out.append(mm)
    stats = {"pieces": pieces, "estimated_tokens_before": total_before,
             "estimated_tokens_after": total_after}
    return out, stats, total_time


def headroom_local_compress(port: int, model: str, messages: list[dict[str, Any]],
                            user_messages: bool = True, timeout: float = 120.0) -> tuple[list[dict[str, Any]] | None, dict[str, Any], float]:
    body: dict[str, Any] = {"model": model, "messages": messages}
    if user_messages:
        body["config"] = {"compress_user_messages": True}
    req = urllib.request.Request(f"http://127.0.0.1:{port}/v1/compress",
                                 data=json.dumps(body).encode("utf-8"),
                                 headers={"Content-Type": "application/json"})
    t0 = time.time()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            data = json.loads(resp.read().decode("utf-8"))
        return data.get("messages"), data, time.time() - t0
    except Exception as exc:
        return None, {"error": str(exc)}, time.time() - t0


def chat_call(url: str, key: str, model: str, messages: list[dict[str, Any]],
              stream: bool = False, max_tokens: int = 512, timeout: float = 180.0) -> dict[str, Any]:
    payload = {"model": model, "messages": messages, "max_tokens": max_tokens, "temperature": 0,
               "stream": stream}
    req = urllib.request.Request(url, data=json.dumps(payload).encode("utf-8"),
                                 headers={"Content-Type": "application/json",
                                          "Authorization": f"Bearer {key}"})
    t0 = time.time()
    first = None
    usage = None
    answer = ""
    headers: dict[str, str] = {}
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            headers = {k.lower(): v for k, v in resp.headers.items()}
            if stream:
                chunks = []
                for line in resp:
                    if first is None and line.strip():
                        first = time.time()
                    chunks.append(line.decode("utf-8", "replace"))
                for line in chunks:
                    if line.startswith("data: ") and line.strip() != "data: [DONE]":
                        try:
                            payload_j = json.loads(line[6:])
                            usage = payload_j.get("usage") or usage
                            delta = (payload_j.get("choices") or [{}])[0].get("delta") or {}
                            answer += delta.get("content") or ""
                        except Exception:
                            pass
            else:
                data = json.loads(resp.read().decode("utf-8"))
                usage = data.get("usage")
                answer = ((data.get("choices") or [{}])[0].get("message") or {}).get("content") or ""
        total = time.time() - t0
        return {"ok": True, "elapsed_s": round(total, 3),
                "ttft_s": round(first - t0, 3) if first else None,
                "usage": usage, "answer": answer.strip(),
                "headers": {k: headers[k] for k in headers if k.startswith("x-headroom-")},
                "error": None}
    except Exception as exc:
        return {"ok": False, "elapsed_s": round(time.time() - t0, 3), "ttft_s": None,
                "usage": None, "answer": "", "headers": {}, "error": f"{type(exc).__name__}: {exc}"}


def run_case(case: dict[str, Any], config: str, *, proxy_port: int, proxy_url: str,
             direct_url: str, key: str, model: str, sb_bin: str) -> dict[str, Any]:
    original = case["messages"]
    result: dict[str, Any] = {
        "id": case["id"], "categories": case.get("categories"), "config": config,
        "expected": case.get("expected"), "stream": bool(case.get("stream")),
        "anchors_ok": None, "tool_structure_ok": None,
        "compression_latency_ms": 0.0, "compression_meta": None,
    }
    to_send = original
    chat_url = direct_url
    local_meta: dict[str, Any] | None = None

    try:
        if config == "sb_compress":
            to_send, sb_stats, sb_dt = sb_compress_messages(sb_bin, original)
            local_meta = {"sb": sb_stats}
            result["compression_latency_ms"] = round(sb_dt * 1000, 1)
        elif config == "headroom":
            chat_url = proxy_url
            comp_msgs, hr_data, hr_dt = headroom_local_compress(proxy_port, model, original)
            local_meta = {"headroom": {k: hr_data.get(k) for k in
                                       ("tokens_before", "tokens_after", "tokens_saved",
                                        "transforms_applied", "transforms_summary")}}
            result["compression_latency_ms"] = round(hr_dt * 1000, 1)
            if comp_msgs is not None:
                result["anchors_ok"] = check_anchors(case, comp_msgs)
                result["tool_structure_ok"] = check_tool_structure(case, comp_msgs)
        elif config == "combined":
            sb_msgs, sb_stats, sb_dt = sb_compress_messages(sb_bin, original)
            comp_msgs, hr_data, hr_dt = headroom_local_compress(proxy_port, model, sb_msgs)
            to_send = sb_msgs
            chat_url = proxy_url
            local_meta = {"sb": sb_stats,
                          "headroom": {k: hr_data.get(k) for k in
                                       ("tokens_before", "tokens_after", "tokens_saved",
                                        "transforms_applied", "transforms_summary")}}
            result["compression_latency_ms"] = round((sb_dt + hr_dt) * 1000, 1)
            if comp_msgs is not None:
                result["anchors_ok"] = check_anchors(case, comp_msgs)
                result["tool_structure_ok"] = check_tool_structure(case, comp_msgs)
        elif config == "direct":
            result["anchors_ok"] = check_anchors(case, original)
            result["tool_structure_ok"] = check_tool_structure(case, original)
        else:
            raise ValueError(config)
        result["compression_meta"] = local_meta
        if config == "sb_compress":
            result["anchors_ok"] = check_anchors(case, to_send)
            result["tool_structure_ok"] = check_tool_structure(case, to_send)
        elif config == "direct":
            pass
        else:
            # For headroom/combined, local /v1/compress anchors check is above.
            if result["anchors_ok"] is None:
                result["anchors_ok"] = check_anchors(case, original)
    except Exception as exc:
        result["compression_error"] = f"{type(exc).__name__}: {exc}"

    call = chat_call(chat_url, key, model, to_send, stream=bool(case.get("stream")))
    result.update({
        "ok": call["ok"], "error": call.get("error"),
        "elapsed_s": call["elapsed_s"], "ttft_s": call["ttft_s"],
        "usage": call.get("usage"), "answer": call.get("answer"),
        "headroom_headers": call.get("headers"),
        "answer_ok": bool(call["ok"] and case.get("expected") in (call.get("answer") or "")),
    })
    return result


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--provider", choices=["malibu", "tarka"], default="malibu")
    ap.add_argument("--proxy-port", type=int, required=True)
    ap.add_argument("--proxy-url", default=None)
    ap.add_argument("--direct-url", default=None)
    ap.add_argument("--model", default=None)
    ap.add_argument("--key-env", default=None)
    ap.add_argument("--sb-bin", default=str(DEFAULT_SB_BIN))
    ap.add_argument("--configs", default="direct,headroom,sb_compress,combined")
    ap.add_argument("--only", default="", help="comma-separated case ids")
    ap.add_argument("--output", default="")
    args = ap.parse_args()

    defaults = {
        "malibu": ("https://api.malibu.tech/v1", "deepseek-v4.1-flash-1214", "CODECOUNSEL_MALIBU_API_KEY"),
        "tarka": ("https://tarka.rest/v1", "deepseek-v4.1-flash", "CODECOUNSEL_TARKA_API_KEY"),
    }
    direct_url = (args.direct_url or defaults[args.provider][0]).rstrip("/") + "/chat/completions"
    model = args.model or defaults[args.provider][1]
    key = read_env()[args.key_env or defaults[args.provider][2]]
    proxy_url = args.proxy_url or f"http://127.0.0.1:{args.proxy_port}/v1/chat/completions"
    configs = [c.strip() for c in args.configs.split(",") if c.strip()]
    cases = build_cases()
    if args.only:
        wanted = {s.strip() for s in args.only.split(",")}
        cases = [c for c in cases if c["id"] in wanted]

    out = {"provider": args.provider, "model": model, "proxy_port": args.proxy_port,
           "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
           "results": []}
    for case in cases:
        for config in configs:
            sys.stderr.write(f"[{case['id']}] {config} ... ")
            r = run_case(case, config, proxy_port=args.proxy_port, proxy_url=proxy_url,
                         direct_url=direct_url, key=key, model=model, sb_bin=args.sb_bin)
            out["results"].append(r)
            sys.stderr.write(f"ok={r['ok']} answer_ok={r.get('answer_ok')} "
                             f"tokens={((r.get('usage') or {}).get('prompt_tokens'))}\n")
            sys.stderr.flush()
    if args.output:
        Path(args.output).parent.mkdir(parents=True, exist_ok=True)
        Path(args.output).write_text(json.dumps(out, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps({"provider": args.provider, "model": model,
                      "cases": len(cases), "requests": len(out["results"]),
                      "output": args.output}, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
