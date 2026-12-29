#!/usr/bin/env python3
"""Local synthetic SB-Compress benchmark. No model inference or prompt uploads."""
import argparse
import csv
import hashlib
import importlib.metadata
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

MODES = ("uncompressed", "lossless", "balanced", "aggressive")
CORE = Path("crates/switchboard-core")
EXAMPLE = Path("examples/sb_compress_benchmark.rs")


def run_crate(checkout, harness, target, example="sb_compress_benchmark"):
    with tempfile.TemporaryDirectory(prefix="sb-compress-bench-") as temporary:
        crate = Path(temporary) / "core"
        shutil.copytree(checkout / CORE, crate,
                        ignore=shutil.ignore_patterns("target", ".git"))
        if example == "sb_compress_benchmark":
            (crate / EXAMPLE).parent.mkdir(exist_ok=True)
            shutil.copyfile(harness, crate / EXAMPLE)
        env = {**os.environ, "CARGO_TARGET_DIR": str(target)}
        proc = subprocess.run(["cargo", "+1.96.0", "run", "--quiet", "--locked",
                               "--manifest-path", str(crate / "Cargo.toml"),
                               "--example", example], env=env, check=True, text=True,
                              stdout=subprocess.PIPE)
        return proc.stdout


def read_rows(raw):
    rows = [json.loads(line) for line in raw.splitlines() if line.strip()]
    by_key = {(row["fixture"], row["mode"]): row for row in rows}
    if len(rows) != len(by_key) or not rows:
        raise ValueError("duplicate or missing benchmark rows")
    fixtures = {row["fixture"] for row in rows}
    if set(by_key) != {(f, mode) for f in fixtures for mode in MODES}:
        raise ValueError("incomplete mode matrix")
    for row in rows:
        for field, text in (("bytesBefore", row["input"]), ("bytesAfter", row["output"])):
            if row[field] != len(text.encode("utf-8")):
                raise ValueError("incorrect byte metric")
    return by_key


def tokenizers(args):
    out = {}
    if args.tiktoken:
        import tiktoken
        for name in args.tiktoken:
            enc = tiktoken.get_encoding(name)
            out["tiktoken:" + name] = (
                lambda text, enc=enc: len(enc.encode_ordinary(text)),
                {"packageVersion": importlib.metadata.version("tiktoken"),
                 "kind": "plain_text_encoding", "encoding": name},
            )
    if args.tokenizer_json:
        from tokenizers import Tokenizer
        for spec in args.tokenizer_json:
            name, path = spec.split("=", 1)
            path = Path(path)
            tok = Tokenizer.from_file(str(path))
            out["local:" + name] = (
                lambda text, tok=tok: len(tok.encode(text, add_special_tokens=False).ids),
                {"packageVersion": importlib.metadata.version("tokenizers"),
                 "kind": "local_tokenizer_json", "sha256": hashlib.sha256(path.read_bytes()).hexdigest()},
            )
    return out


def pct(before, after):
    return None if not before else round(100 * (before - after) / before, 2)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--baseline", type=Path, help="Unmodified repository checkout")
    p.add_argument("--candidate", type=Path, default=Path(__file__).resolve().parents[1])
    p.add_argument("--baseline-jsonl", type=Path)
    p.add_argument("--candidate-jsonl", type=Path)
    p.add_argument("--diagnostics-json", type=Path)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--tiktoken", action="append", default=[],
                   help="Optional named encoding; may download public tokenizer data on first use")
    p.add_argument("--tokenizer-json", action="append", default=[],
                   help="Optional local tokenizer: NAME=/path/to/tokenizer.json")
    args = p.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    harness = args.candidate.resolve() / CORE / EXAMPLE
    if args.baseline_jsonl and args.candidate_jsonl:
        a = args.baseline_jsonl.read_text()
        b = args.candidate_jsonl.read_text()
        diagnostic = json.loads(args.diagnostics_json.read_text()) if args.diagnostics_json else None
    elif args.baseline and not args.baseline_jsonl and not args.candidate_jsonl:
        with tempfile.TemporaryDirectory(prefix="sb-target-") as target:
            a = run_crate(args.baseline.resolve(), harness, Path(target) / "baseline")
            b = run_crate(args.candidate.resolve(), harness, Path(target) / "hardened")
            diagnostic = json.loads(run_crate(args.candidate.resolve(), harness, Path(target) / "hardened", "sb_diagnostic_runs"))
    else:
        p.error("supply --baseline or both --baseline-jsonl and --candidate-jsonl")
    baseline, candidate = read_rows(a), read_rows(b)
    if set(baseline) != set(candidate):
        raise ValueError("fixture matrices differ")
    for key in baseline:
        if baseline[key]["input"] != candidate[key]["input"]:
            raise ValueError(f"fixture drift: {key}")
        if baseline[key]["heuristicBefore"] != candidate[key]["heuristicBefore"]:
            raise ValueError(f"estimator drift: {key}")
    encodings = tokenizers(args)
    details = []
    for stage, matrix in (("baseline", baseline), ("hardened", candidate)):
        for key, r in matrix.items():
            row = {k: v for k, v in r.items() if k not in ("input", "output", "result")}
            row["stage"] = stage
            row["byteSavingsPercent"] = pct(r["bytesBefore"], r["bytesAfter"])
            row["heuristicSavingsPercent"] = pct(r["heuristicBefore"], r["heuristicAfter"])
            row["tokenizers"] = {}
            for name, (count, _) in encodings.items():
                before, after = count(r["input"]), count(r["output"])
                row["tokenizers"][name] = {"before": before, "after": after, "savingsPercent": pct(before, after)}
            details.append(row)
    summary = []
    for stage in ("baseline", "hardened"):
        for mode in MODES:
            rows = [r for r in details if r["stage"] == stage and r["mode"] == mode]
            sums = {key: sum(r[key] for r in rows) for key in ("bytesBefore", "bytesAfter", "heuristicBefore", "heuristicAfter")}
            row = {"stage": stage, "mode": mode, "cases": len(rows), **sums,
                   "byteSavingsPercent": pct(sums["bytesBefore"], sums["bytesAfter"]),
                   "heuristicSavingsPercent": pct(sums["heuristicBefore"], sums["heuristicAfter"]),
                   "strictPreservation": sum(r["strictPreservation"] for r in rows),
                   "requiredSpansPresent": sum(r["requiredSpansPresent"] for r in rows),
                   "falsePositiveSpanChecks": sum(r["reportedChecksPass"] is True and not r["requiredSpansPresent"] for r in rows),
                   "falsePositiveStrictChecks": sum(r["reportedChecksPass"] is True and not r["strictPreservation"] for r in rows),
                   "requestedBudgets": sum(r["budget"] is not None for r in rows),
                   "budgetsMet": sum(r["budgetMet"] is True for r in rows),
                   "tokenizers": {}}
            for name in encodings:
                before = sum(r["tokenizers"][name]["before"] for r in rows)
                after = sum(r["tokenizers"][name]["after"] for r in rows)
                row["tokenizers"][name] = {"before": before, "after": after, "savingsPercent": pct(before, after)}
            summary.append(row)
    for r in details:
        if r["stage"] == "hardened" and not (r["strictPreservation"] and r["requiredSpansPresent"] and r["sbz1Roundtrip"]):
            raise AssertionError(f"preservation regression: {r['fixture']} {r['mode']}")
    (args.output / "baseline.jsonl").write_text(a)
    (args.output / "hardened.jsonl").write_text(b)
    (args.output / "details.json").write_text(json.dumps(details, indent=2, ensure_ascii=False) + "\n")
    sbz = [r for r in details if r["stage"] == "hardened" and r["mode"] == "uncompressed"]
    diagnostics_metrics = None
    if diagnostic:
        diagnostics_metrics = {k: v for k, v in diagnostic.items() if k not in ("input", "output")}
        diagnostics_metrics["byteSavingsPercent"] = pct(diagnostic["inputBytes"], diagnostic["encodedBytes"])
        diagnostics_metrics["tokenizers"] = {}
        for name, (count, _) in encodings.items():
            before, after = count(diagnostic["input"]), count(diagnostic["output"])
            diagnostics_metrics["tokenizers"][name] = {"before": before, "after": after, "savingsPercent": pct(before, after)}
        (args.output / "diagnostic-run.json").write_text(json.dumps(diagnostic, indent=2) + "\n")
    report = {
        "fixtureCount": len(baseline) // len(MODES), "meaningEvaluation": "not_run",
        "tokenizerNote": "Exact for standalone strings and named local encodings only; no chat framing, billing, or live inference.",
        "tokenizers": {k: v[1] for k, v in encodings.items()},
        "summary": summary,
        "byteCodec": {"inputBytes": sum(r["bytesBefore"] for r in sbz), "encodedBytes": sum(r["sbz1Bytes"] for r in sbz),
                      "roundtrips": sum(r["sbz1Roundtrip"] for r in sbz)},
        "diagnosticEncoding": diagnostics_metrics,
    }
    (args.output / "summary.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    with (args.output / "details.csv").open("w", newline="") as stream:
        keys = ["stage", "fixture", "mode", "bytesBefore", "bytesAfter", "byteSavingsPercent",
                "heuristicBefore", "heuristicAfter", "heuristicSavingsPercent",
                "strictPreservation", "requiredSpansPresent", "reportedChecksPass", "budget", "budgetMet", "sbz1Bytes", "meaningEvaluation"]
        columns = keys + [f"{name}:{field}" for name in encodings for field in ("before", "after", "savingsPercent")]
        writer = csv.DictWriter(stream, fieldnames=columns)
        writer.writeheader()
        for r in details:
            writer.writerow({**{k: r[k] for k in keys}, **{f"{name}:{field}": value for name, counts in r["tokenizers"].items() for field, value in counts.items()}})
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
