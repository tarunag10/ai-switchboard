#!/usr/bin/python3
"""AI Switchboard operator CLI.

Independent of Hermes and any AI inference provider: operates on the local
Switchboard state, systemd --user units, Hermes config files, localhost health
endpoints and metadata-only request logs.

Commands: status, enable, disable, doctor, stats, warm, rotate, watchdog
"""
from __future__ import annotations

import argparse
import gzip
import json
import os
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

try:
    import yaml  # PyYAML is available in /usr/bin/python3 on the host
except Exception:  # pragma: no cover - fallback only for JSON configs
    yaml = None

DEFAULT_BASE = Path(os.environ.get("SWITCHBOARD_HOME", str(Path.home() / ".local/share/ai-switchboard")))
BASE = DEFAULT_BASE
HOST = os.environ.get("SWITCHBOARD_HOST", "127.0.0.1")
UNIT_PREFIX = "ai-switchboard-"
DEFAULT_RETENTION = {
    "max_bytes": 10 * 1024 * 1024,
    "max_age_days": 14,
    "max_backups": 5,
    "compress": True,
}
WARMUP_TEXT = (
    "2026-12-30 INFO worker-7 processed job id=12345 status=ok latency_ms=42 retry=0\n"
    "2026-12-30 WARN cache miss key=user:12345 route=/v1/items payload_bytes=1024\n"
) * 35


def base_dir() -> Path:
    return Path(os.environ.get("SWITCHBOARD_HOME", str(DEFAULT_BASE)))


def now_iso() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def state_path() -> Path:
    return base_dir() / "control" / "state.json"


def action_log_path() -> Path:
    return base_dir() / "control" / "actions.log"


def log_action(message: str) -> None:
    path = action_log_path()
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a", encoding="utf-8") as fh:
        fh.write(f"{now_iso()} {message}\n")
    try:
        os.chmod(path, 0o600)
    except OSError:
        pass


def load_json(path: Path, default: Any = None) -> Any:
    try:
        with path.open("r", encoding="utf-8") as fh:
            return json.load(fh)
    except FileNotFoundError:
        return default


def save_json(path: Path, data: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + ".tmp")
    with tmp.open("w", encoding="utf-8") as fh:
        json.dump(data, fh, indent=2, sort_keys=False)
        fh.write("\n")
    os.replace(tmp, path)
    try:
        os.chmod(path, 0o600)
    except OSError:
        pass


def run_cmd(cmd: list[str], timeout: int = 45) -> subprocess.CompletedProcess[str]:
    return subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)


def skip_systemd() -> bool:
    return os.environ.get("SWITCHBOARD_SKIP_SYSTEMD") == "1"


def unit_name(service: str) -> str:
    return f"{UNIT_PREFIX}{service}.service"


def service_names(state: dict[str, Any]) -> list[str]:
    ports = state.get("ports") or {}
    names = list(ports.keys())
    return names or ["malibu", "tarka"]


def service_port(state: dict[str, Any], service: str) -> int:
    return int((state.get("ports") or {}).get(service, 0))


def systemctl(*args: str, timeout: int = 45) -> subprocess.CompletedProcess[str]:
    return run_cmd(["systemctl", "--user", *args], timeout=timeout)


def unit_active(unit: str) -> bool:
    if skip_systemd():
        return True
    try:
        return systemctl("is-active", "--quiet", unit, timeout=10).returncode == 0
    except Exception:
        return False


def start_unit(unit: str) -> bool:
    if skip_systemd():
        return True
    try:
        return systemctl("start", unit, timeout=120).returncode == 0
    except Exception:
        return False


def stop_unit(unit: str) -> bool:
    if skip_systemd():
        return True
    try:
        return systemctl("stop", unit, timeout=30).returncode == 0
    except Exception:
        return False


def restart_unit(unit: str) -> bool:
    if skip_systemd():
        return True
    try:
        return systemctl("restart", unit, timeout=120).returncode == 0
    except Exception:
        return False


def unit_environment(unit: str) -> dict[str, str]:
    if skip_systemd():
        return {}
    env: dict[str, str] = {}
    try:
        proc = systemctl("show", unit, "-p", "Environment", "--value", timeout=10)
        if proc.returncode == 0:
            for token in proc.stdout.split():
                if "=" in token:
                    k, v = token.split("=", 1)
                    env[k] = v
    except Exception:
        pass
    return env


def unit_exec_start(unit: str) -> str:
    if skip_systemd():
        return ""
    try:
        proc = systemctl("show", unit, "-p", "ExecStart", "--value", timeout=10)
        if proc.returncode == 0:
            return proc.stdout.strip()
    except Exception:
        pass
    return ""


def health(port: int, timeout: float = 2.0) -> dict[str, Any] | None:
    if not port:
        return None
    url = f"http://{HOST}:{port}/health"
    try:
        with urllib.request.urlopen(url, timeout=timeout) as resp:
            if resp.status != 200:
                return None
            data = json.loads(resp.read().decode("utf-8"))
            return data if isinstance(data, dict) else None
    except Exception:
        return None


def healthy(port: int, timeout: float = 2.0) -> bool:
    data = health(port, timeout=timeout)
    return bool(data and data.get("status") == "healthy" and data.get("ready") is True)


def wait_for_health(port: int, timeout: float = 45.0) -> bool:
    deadline = time.time() + timeout
    while time.time() < deadline:
        if healthy(port, timeout=1.5):
            return True
        time.sleep(0.5)
    return False


def warmup_status(port: int) -> dict[str, Any] | None:
    url = f"http://{HOST}:{port}/debug/warmup"
    try:
        with urllib.request.urlopen(url, timeout=3) as resp:
            if resp.status == 200:
                return json.loads(resp.read().decode("utf-8"))
    except Exception:
        return None
    return None


def compress_probe(port: int, timeout: float = 120.0) -> tuple[bool, float, dict[str, Any] | None]:
    """Run a local /v1/compress probe; no upstream provider call is made."""
    text = ('{"event":"job","status":"ok","latency_ms":42,"items":[1,2,3,4,5]}\n') * 80
    messages = [
        {"role": "system", "content": "You are a concise assistant."},
        {"role": "user", "content": f"Summarise this log. nonce={time.time_ns()}\n" + text},
    ]
    payload = {"messages": messages, "model": "deepseek-v4.1-flash-1214",
               "config": {"compress_user_messages": True}}
    req = urllib.request.Request(
        f"http://{HOST}:{port}/v1/compress",
        data=json.dumps(payload).encode("utf-8"),
        headers={"Content-Type": "application/json"},
    )
    t0 = time.time()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            data = json.loads(resp.read().decode("utf-8"))
        return True, time.time() - t0, data
    except Exception:
        return False, time.time() - t0, None


# ---------------------------------------------------------------------------
# Config manipulation (state profiles, pure YAML/JSON file writes)

def _segments(key: str) -> list[str]:
    return [part for part in key.split(".") if part != ""]


def nested_get(data: Any, key: str) -> Any:
    cur = data
    for seg in _segments(key):
        if isinstance(cur, list):
            cur = cur[int(seg)]
        elif isinstance(cur, dict):
            cur = cur[seg]
        else:
            raise KeyError(key)
    return cur


def nested_set(data: Any, key: str, value: Any) -> None:
    parts = _segments(key)
    cur = data
    for idx, seg in enumerate(parts):
        last = idx == len(parts) - 1
        if isinstance(cur, list):
            i = int(seg)
            if last:
                cur[i] = value
            else:
                cur = cur[i]
        elif isinstance(cur, dict):
            if last:
                cur[seg] = value
            else:
                if seg not in cur or cur[seg] is None:
                    nxt = parts[idx + 1]
                    cur[seg] = [] if nxt.isdigit() else {}
                cur = cur[seg]
        else:
            raise KeyError(key)


def load_config(path: Path) -> tuple[Any, str]:
    text = path.read_text(encoding="utf-8")
    if text.lstrip().startswith("{"):
        try:
            return json.loads(text), "json"
        except Exception:
            if yaml is not None:
                return yaml.safe_load(text) or {}, "yaml-flow"
    if yaml is None:
        raise RuntimeError("PyYAML is required to read YAML config files")
    return yaml.safe_load(text) or {}, "yaml"


def dump_config(data: Any, fmt: str) -> str:
    if fmt == "json":
        return json.dumps(data, ensure_ascii=False) + "\n"
    if yaml is None:
        raise RuntimeError("PyYAML is required to write YAML config files")
    if fmt == "yaml-flow":
        return yaml.safe_dump(data, sort_keys=False, allow_unicode=True, default_flow_style=True)
    return yaml.safe_dump(data, sort_keys=False, allow_unicode=True)


def backup_config(profile_name: str, config_path: Path) -> Path:
    backups = base_dir() / "snapshots" / "switchboard-backups"
    backups.mkdir(parents=True, exist_ok=True)
    os.chmod(backups, 0o700)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    target = backups / f"{stamp}-{profile_name}{config_path.suffix}"
    shutil.copy2(config_path, target)
    os.chmod(target, 0o600)
    return target


def apply_profile_values(profile_name: str, profile: dict[str, Any], values: dict[str, str]) -> tuple[bool, str]:
    config_path = Path(profile["config"])
    if not config_path.exists():
        return False, f"missing config {config_path}"
    if not values:
        return True, "no managed keys"
    try:
        data, fmt = load_config(config_path)
        backup_config(profile_name, config_path)
        for key, value in values.items():
            nested_set(data, key, value)
        encoded = dump_config(data, fmt)
        mode = config_path.stat().st_mode & 0o777
        tmp = config_path.with_name(config_path.name + ".switchboard.tmp")
        tmp.write_text(encoded, encoding="utf-8")
        os.chmod(tmp, mode)
        os.replace(tmp, config_path)
        # read-back verification
        readback, _ = load_config(config_path)
        for key, value in values.items():
            if nested_get(readback, key) != value:
                return False, f"read-back mismatch for {key}"
        return True, f"updated {len(values)} keys"
    except Exception as exc:
        return False, f"failed to update {config_path}: {exc}"


def profile_entries(state: dict[str, Any]) -> list[tuple[str, dict[str, Any]]]:
    return list((state.get("profiles") or {}).items())


def config_matches(profile: dict[str, Any], expected: dict[str, str]) -> list[str]:
    config_path = Path(profile.get("config", ""))
    mismatches: list[str] = []
    if not config_path.exists():
        return [f"missing config {config_path}"]
    try:
        data, _ = load_config(config_path)
    except Exception as exc:
        return [f"cannot parse {config_path}: {exc}"]
    for key, value in expected.items():
        try:
            actual = nested_get(data, key)
        except Exception:
            actual = "<missing>"
        if actual != value:
            mismatches.append(f"{key}: {actual!r} != {value!r}")
    return mismatches


# ---------------------------------------------------------------------------
# Commands

def cmd_status(args: argparse.Namespace) -> int:
    state = load_json(state_path(), {}) or {}
    enabled = bool(state.get("enabled"))
    print(f"AI Switchboard routing: {'ON' if enabled else 'OFF'}")
    for svc in service_names(state):
        port = service_port(state, svc)
        unit = unit_name(svc)
        active = unit_active(unit)
        ok = healthy(port) if port else False
        print(f"  {svc:7s} {unit} {HOST}:{port} [{'healthy' if ok else ('down' if active else 'inactive')}]")
    return 0 if (not enabled or all(healthy(service_port(state, s)) for s in service_names(state))) else 1


def cmd_enable(args: argparse.Namespace) -> int:
    state = load_json(state_path(), {}) or {}
    if not state.get("profiles"):
        print("error: no profiles in state.json", file=sys.stderr)
        return 1
    # Start and verify all proxies before changing routing.
    for svc in service_names(state):
        port = service_port(state, svc)
        if port and not start_unit(unit_name(svc)):
            print(f"error: failed to start {unit_name(svc)}", file=sys.stderr)
            return 1
        if port and not wait_for_health(port, timeout=45):
            print(f"error: proxy {svc} on {port} not healthy", file=sys.stderr)
            return 1
    # Verify all configs can be parsed before writing anything.
    for name, profile in profile_entries(state):
        expected = profile.get("applied") or {}
        mismatches = config_matches(profile, expected)
        if mismatches:
            print(f"  note: {name} will be applied: {len(expected)} keys", file=sys.stderr)
    for name, profile in profile_entries(state):
        ok, message = apply_profile_values(name, profile, profile.get("applied") or {})
        if not ok:
            print(f"error: {name}: {message}", file=sys.stderr)
            return 1
        log_action(f"enable {name}: {message}")
    state["enabled"] = True
    state["enabled_at"] = state.get("enabled_at") or now_iso()
    state["last_enabled_at"] = now_iso()
    state["updated_at"] = now_iso()
    save_json(state_path(), state)
    log_action("ENABLED via switchboard enable")
    print("AI Switchboard enabled (routing through local Headroom proxies)")
    return 0


def cmd_disable(args: argparse.Namespace) -> int:
    state = load_json(state_path(), {}) or {}
    if not state.get("profiles"):
        print("error: no profiles in state.json", file=sys.stderr)
        return 1
    failures = []
    for name, profile in profile_entries(state):
        original = profile.get("original") or {}
        ok, message = apply_profile_values(name, profile, original)
        if not ok:
            failures.append(f"{name}: {message}")
            continue
        mismatches = config_matches(profile, original)
        if mismatches:
            failures.append(f"{name}: {', '.join(mismatches[:3])}")
            continue
        log_action(f"disable {name}: restored {len(original)} keys")
    if failures:
        print("error: restore failed: " + "; ".join(failures), file=sys.stderr)
        return 1
    for svc in service_names(state):
        stop_unit(unit_name(svc))
    state["enabled"] = False
    state["updated_at"] = now_iso()
    save_json(state_path(), state)
    log_action("DISABLED via switchboard disable; direct provider routing restored")
    print("AI Switchboard disabled (original direct provider routing restored)")
    return 0


def _doctor_checks(state: dict[str, Any]) -> list[tuple[str, bool, str, bool]]:
    """Return (name, ok, detail, fatal) tuples."""
    checks: list[tuple[str, bool, str, bool]] = []
    enabled = bool(state.get("enabled"))
    checks.append(("state", bool(state.get("profiles")), "state profiles present", True))
    if not state.get("profiles"):
        return checks
    names = service_names(state)
    # Config endpoint checks for current mode
    expected_key = "applied" if enabled else "original"
    for name, profile in profile_entries(state):
        expected = profile.get(expected_key) or {}
        mismatches = config_matches(profile, expected)
        checks.append((
            f"config:{name}",
            not mismatches,
            f"{len(expected) - len(mismatches)}/{len(expected)} managed endpoints match {expected_key}",
            True,
        ))
    if enabled:
        for svc in names:
            port = service_port(state, svc)
            unit = unit_name(svc)
            active = unit_active(unit)
            checks.append((f"service:{svc}", active, f"{unit} {'active' if active else 'inactive'}", True))
            h = health(port) if port else None
            ok_health = bool(h and h.get("status") == "healthy" and h.get("ready"))
            detail = f"HTTP 200 healthy v{h.get('version', '?')}" if ok_health else "health check failed"
            checks.append((f"health:{svc}", ok_health, detail, True))
            wu = warmup_status(port) if (ok_health and port) else None
            if wu:
                required = ["kompress", "smart_crusher", "magika"]
                bad = [k for k in required if str((wu.get(k) or {}).get("status", "null")) not in ("loaded", "disabled")]
                checks.append((f"warmup:{svc}", not bad, "loaded" if not bad else f"not loaded: {','.join(bad)}", False))
            env = unit_environment(unit)
            timeout = env.get("HEADROOM_COMPRESSION_TIMEOUT_SECONDS")
            try:
                timeout_ok = timeout is not None and float(timeout) >= 60
            except ValueError:
                timeout_ok = False
            checks.append((f"timeout:{svc}", timeout_ok,
                           f"HEADROOM_COMPRESSION_TIMEOUT_SECONDS={timeout or 'default(30)'}", True))
            exec_start = unit_exec_start(unit)
            raw_logging = "--log-messages" in exec_start
            checks.append((f"privacy:{svc}", not raw_logging,
                           "--log-messages disabled" if not raw_logging else "--log-messages enabled", True))
    # File permissions and logs
    logs_dir = base_dir() / "logs"
    if logs_dir.exists():
        dmode = logs_dir.stat().st_mode & 0o777
        checks.append(("perms:logs-dir", dmode & 0o077 == 0 or dmode in (0o700, 0o750, 0o755),
                       f"mode {oct(dmode)[2:]}", False))
        bad = [f.name for f in logs_dir.iterdir()
               if f.is_file() and (f.stat().st_mode & 0o022)]
        checks.append(("perms:logs", not bad,
                       "no group/world-writable logs" if not bad else f"writable by group/world: {','.join(bad[:4])}", False))
    ret = base_dir() / "config" / "retention.json"
    checks.append(("retention", ret.exists(), f"{ret} {'present' if ret.exists() else 'missing'}", False))
    return checks


def cmd_doctor(args: argparse.Namespace) -> int:
    state = load_json(state_path(), {}) or {}
    checks = _doctor_checks(state)
    failed = 0
    warnings = 0
    for name, ok, detail, fatal in checks:
        status = "PASS" if ok else ("FAIL" if fatal else "WARN")
        if not ok:
            if fatal:
                failed += 1
            else:
                warnings += 1
        print(f"[{status}] {name}: {detail}")
    print(f"doctor: {len(checks) - failed - warnings} passed, {warnings} warnings, {failed} failed")
    return 0 if failed == 0 else 1


def _iter_request_logs() -> list[Path]:
    logs = base_dir() / "logs"
    return sorted(logs.glob("requests-*.jsonl"))


def collect_stats() -> dict[str, Any]:
    totals: dict[str, Any] = {
        "requests": 0, "original_tokens": 0, "optimized_tokens": 0,
        "tokens_saved": 0, "errors": 0, "cache_hits": 0,
        "bypass_requests": 0, "optimization_latency_ms_sum": 0.0,
        "optimization_latency_count": 0, "total_latency_ms_sum": 0.0,
        "total_latency_count": 0, "transforms": {}, "services": {},
    }
    for path in _iter_request_logs():
        service = path.name.replace("requests-", "").replace(".jsonl", "")
        s = {"requests": 0, "original_tokens": 0, "optimized_tokens": 0, "tokens_saved": 0}
        try:
            lines = path.read_text(encoding="utf-8").splitlines()
        except OSError:
            continue
        for line in lines:
            try:
                rec = json.loads(line)
            except Exception:
                continue
            totals["requests"] += 1
            s["requests"] += 1
            orig = int(rec.get("input_tokens_original") or 0)
            opt = int(rec.get("input_tokens_optimized") or 0)
            saved = int(rec.get("tokens_saved") or 0)
            totals["original_tokens"] += orig
            totals["optimized_tokens"] += opt
            totals["tokens_saved"] += saved
            s["original_tokens"] += orig
            s["optimized_tokens"] += opt
            s["tokens_saved"] += saved
            if rec.get("error"):
                totals["errors"] += 1
            if rec.get("cache_hit"):
                totals["cache_hits"] += 1
            if orig > 0 and saved == 0 and not rec.get("transforms_applied"):
                totals["bypass_requests"] += 1
            ol = float(rec.get("optimization_latency_ms") or 0)
            if ol > 0:
                totals["optimization_latency_ms_sum"] += ol
                totals["optimization_latency_count"] += 1
            tl = float(rec.get("total_latency_ms") or 0)
            if tl > 0:
                totals["total_latency_ms_sum"] += tl
                totals["total_latency_count"] += 1
            for t in (rec.get("transforms_applied") or []):
                totals["transforms"][t] = totals["transforms"].get(t, 0) + 1
        totals["services"][service] = s
    if totals["original_tokens"]:
        totals["savings_percent"] = round(
            totals["tokens_saved"] / totals["original_tokens"] * 100.0, 2)
    else:
        totals["savings_percent"] = 0.0
    totals["avg_optimization_latency_ms"] = round(
        totals["optimization_latency_ms_sum"] / max(1, totals["optimization_latency_count"]), 1)
    totals["avg_total_latency_ms"] = round(
        totals["total_latency_ms_sum"] / max(1, totals["total_latency_count"]), 1)
    return totals


def cmd_stats(args: argparse.Namespace) -> int:
    totals = collect_stats()
    if getattr(args, "json", False):
        print(json.dumps(totals, indent=2, sort_keys=True))
        return 0
    print("AI Switchboard compression stats (metadata-only logs)")
    print(f"requests: {totals['requests']}  errors: {totals['errors']}  cache_hits: {totals['cache_hits']}")
    print(f"tokens: original={totals['original_tokens']} optimized={totals['optimized_tokens']} "
          f"saved={totals['tokens_saved']} ({totals['savings_percent']}%)")
    print(f"latency_ms: avg_optimization={totals['avg_optimization_latency_ms']} "
          f"avg_total={totals['avg_total_latency_ms']}")
    print(f"bypass/no-transform requests: {totals['bypass_requests']}")
    for svc, s in sorted(totals["services"].items()):
        pct = round(s["tokens_saved"] / s["original_tokens"] * 100.0, 2) if s["original_tokens"] else 0.0
        print(f"  {svc}: requests={s['requests']} saved={s['tokens_saved']} ({pct}%)")
    top = sorted(totals["transforms"].items(), key=lambda kv: -kv[1])[:8]
    if top:
        print("transforms: " + ", ".join(f"{k}={v}" for k, v in top))
    return 0


def cmd_warm(args: argparse.Namespace) -> int:
    state = load_json(state_path(), {}) or {}
    names = service_names(state)
    targets: list[int] = []
    if getattr(args, "port", None):
        targets = [int(args.port)]
    else:
        targets = [service_port(state, s) for s in names if service_port(state, s)]
    if not targets:
        print("error: no proxy ports configured", file=sys.stderr)
        return 1
    failed = 0
    for port in targets:
        if not wait_for_health(port, timeout=45):
            print(f"error: port {port} not healthy", file=sys.stderr)
            failed += 1
            continue
        ok, elapsed, data = compress_probe(port)
        if not ok or not data or int(data.get("tokens_saved") or 0) <= 0:
            print(f"warn: warm probe on {port} failed/zero savings ({elapsed:.2f}s)", file=sys.stderr)
            failed += 1
        else:
            print(f"warm {port}: {elapsed:.2f}s tokens_saved={data.get('tokens_saved')} "
                  f"transforms={str(data.get('transforms_applied'))[:50]}")
    return 0 if failed == 0 else 1


def retention_config() -> dict[str, Any]:
    path = base_dir() / "config" / "retention.json"
    cfg = dict(DEFAULT_RETENTION)
    loaded = load_json(path, None)
    if isinstance(loaded, dict):
        cfg.update(loaded)
    else:
        path.parent.mkdir(parents=True, exist_ok=True)
        save_json(path, cfg)
        try:
            os.chmod(path, 0o600)
        except OSError:
            pass
    return cfg


def rotate_logs(cfg: dict[str, Any], now: float | None = None) -> list[str]:
    now = now or time.time()
    logs_dir = base_dir() / "logs"
    rotated: list[str] = []
    if not logs_dir.exists():
        return rotated
    max_bytes = int(cfg.get("max_bytes", DEFAULT_RETENTION["max_bytes"]))
    max_age = float(cfg.get("max_age_days", DEFAULT_RETENTION["max_age_days"])) * 86400
    max_backups = int(cfg.get("max_backups", DEFAULT_RETENTION["max_backups"]))
    compress = bool(cfg.get("compress", True))
    for path in sorted(logs_dir.iterdir()):
        if not path.is_file() or not (path.name.endswith(".jsonl") or path.name.endswith(".log")):
            continue
        st = path.stat()
        if st.st_size == 0:
            continue
        age = now - st.st_mtime
        if st.st_size <= max_bytes and age <= max_age:
            continue
        stamp = datetime.fromtimestamp(now, timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        suffix = ".gz" if compress else ""
        archive = logs_dir / f"{path.name}.{stamp}{suffix}"
        data = path.read_bytes()
        if compress:
            with gzip.open(archive, "wb") as gz:
                gz.write(data)
        else:
            archive.write_bytes(data)
        os.chmod(archive, 0o600)
        # copytruncate preserves the writer's inode
        with path.open("r+b") as fh:
            fh.truncate(0)
        os.chmod(path, 0o600)
        rotated.append(archive.name)
        backups = sorted(logs_dir.glob(f"{path.name}.*" + (".gz" if compress else "")))
        for old in backups[:-max_backups] if max_backups > 0 else []:
            try:
                old.unlink()
            except OSError:
                pass
    return rotated


def cmd_rotate(args: argparse.Namespace) -> int:
    cfg = retention_config()
    rotated = rotate_logs(cfg)
    print(f"retention: max_bytes={cfg['max_bytes']} max_age_days={cfg['max_age_days']} "
          f"max_backups={cfg['max_backups']}")
    print("rotated: " + (", ".join(rotated) if rotated else "none"))
    log_action(f"log rotation: {len(rotated)} file(s)")
    return 0


def _watchdog_state() -> dict[str, Any]:
    return load_json(base_dir() / "control" / "watchdog-state.json", {}) or {}


def _save_watchdog(state: dict[str, Any]) -> None:
    save_json(base_dir() / "control" / "watchdog-state.json", state)


def cmd_watchdog(args: argparse.Namespace) -> int:
    cfg = retention_config()  # ensures config dir exists; no rotation here
    state = load_json(state_path(), {}) or {}
    if not state.get("enabled"):
        print("watchdog: switchboard disabled; nothing to monitor")
        return 0
    wd = _watchdog_state()
    now = time.time()
    window = 600.0
    max_attempts = 3
    cooldown = 300.0
    cutoff = now - window
    results: list[tuple[str, int, bool]] = []
    for svc in service_names(state):
        port = service_port(state, svc)
        unit = unit_name(svc)
        healthy_now = healthy(port, timeout=1.5)
        if healthy_now:
            results.append((svc, port, True))
            continue
        svc_state = wd.setdefault(svc, {"attempts": [], "circuit_open_until": 0.0})
        attempts = [t for t in svc_state.get("attempts", []) if t >= cutoff]
        if float(svc_state.get("circuit_open_until", 0.0)) > now:
            results.append((svc, port, False))
            continue
        if len(attempts) < max_attempts:
            attempts.append(now)
            svc_state["attempts"] = attempts
            svc_state["last_restart_at"] = now_iso()
            restart_unit(unit)
            ok = wait_for_health(port, timeout=35) if port else False
            svc_state["last_result"] = "healthy" if ok else "unhealthy"
            if not ok and len(attempts) >= max_attempts:
                svc_state["circuit_open_until"] = now + cooldown
                log_action(f"watchdog circuit OPEN for {svc} after {len(attempts)} bounded restart attempts")
            results.append((svc, port, ok))
        else:
            svc_state["circuit_open_until"] = now + cooldown
            results.append((svc, port, False))
    _save_watchdog(wd)
    all_ok = all(ok for _, _, ok in results)
    any_ok = any(ok for _, _, ok in results)
    for svc, port, ok in results:
        print(f"watchdog: {svc} {HOST}:{port} {'healthy' if ok else 'unhealthy'}")
    if not all_ok and not any_ok:
        # Automatic fallback: restore direct routing without Hermes/provider calls.
        log_action("watchdog: no healthy proxies; automatic direct-route fallback")
        rc = cmd_disable(argparse.Namespace())
        print("watchdog: automatic fallback to direct provider routing")
        return rc
    if not all_ok:
        # Leave per-provider fallback / circuit breaker in place; exit 1 to signal attention.
        return 1
    return 0


def cmd_config_local(args: argparse.Namespace) -> int:
    # helper for tests/verification
    print(base_dir())
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="switchboard", description="AI Switchboard operator CLI")
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("status", help="show routing and proxy health").set_defaults(func=cmd_status)
    sub.add_parser("enable", help="start proxies and route through Switchboard").set_defaults(func=cmd_enable)
    sub.add_parser("disable", help="restore direct provider routing").set_defaults(func=cmd_disable)
    sub.add_parser("doctor", help="run health/config/privacy checks").set_defaults(func=cmd_doctor)
    p_stats = sub.add_parser("stats", help="show metadata-only compression stats")
    p_stats.add_argument("--json", action="store_true")
    p_stats.set_defaults(func=cmd_stats)
    p_warm = sub.add_parser("warm", help="warm compressors before traffic")
    p_warm.add_argument("--port", type=int, default=0)
    p_warm.set_defaults(func=cmd_warm)
    sub.add_parser("rotate", help="rotate logs by retention policy").set_defaults(func=cmd_rotate)
    p_wd = sub.add_parser("watchdog", help="bounded health checks and automatic fallback")
    p_wd.add_argument("--once", action="store_true", help="single pass (for systemd timer)")
    p_wd.set_defaults(func=cmd_watchdog)
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    sys.exit(main())
