import importlib.util
import json
import os
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("switchboard_control", ROOT / "scripts" / "switchboard_control.py")
sb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sb)


class SwitchboardControlTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.base = Path(self.tmp.name) / "sb"
        (self.base / "control").mkdir(parents=True)
        self.hermes = Path(self.tmp.name) / "hermes"
        self.hermes.mkdir()
        self.cfg = self.hermes / "config.yaml"
        self.cfg.write_text(
            "model:\n  base_url: https://api.malibu.tech/v1\n"
            "providers:\n  codecounsel-malibu:\n    api: https://api.malibu.tech/v1\n"
            "api_key: secret-kept\n"
            "max_tokens: 4096\n",
            encoding="utf-8",
        )
        self.state = {
            "enabled": True,
            "ports": {},
            "profiles": {
                "default": {
                    "home": str(self.hermes),
                    "config": str(self.cfg),
                    "applied": {
                        "model.base_url": "http://127.0.0.1:6767/v1",
                    },
                    "original": {
                        "model.base_url": "https://api.malibu.tech/v1",
                    },
                }
            },
        }
        sb.save_json(self.base / "control" / "state.json", self.state)
        os.environ["SWITCHBOARD_HOME"] = str(self.base)
        os.environ["SWITCHBOARD_SKIP_SYSTEMD"] = "1"

    def tearDown(self):
        self.tmp.cleanup()
        os.environ.pop("SWITCHBOARD_HOME", None)
        os.environ.pop("SWITCHBOARD_SKIP_SYSTEMD", None)

    def test_nested_paths_support_list_indexes(self):
        data = {"model": {"base_url": "x"}, "custom_providers": [{"base_url": "y"}]}
        sb.nested_set(data, "custom_providers.0.base_url", "z")
        self.assertEqual(sb.nested_get(data, "custom_providers.0.base_url"), "z")
        self.assertEqual(sb.nested_get(data, "model.base_url"), "x")

    def test_enable_and_disable_restore_direct_routing_and_preserve_other_keys(self):
        self.assertEqual(sb.main(["enable"]), 0)
        import yaml
        data = yaml.safe_load(self.cfg.read_text(encoding="utf-8"))
        self.assertEqual(data["model"]["base_url"], "http://127.0.0.1:6767/v1")
        self.assertEqual(data["api_key"], "secret-kept")
        self.assertTrue(json.loads((self.base / "control" / "state.json").read_text())["enabled"])

        self.assertEqual(sb.main(["disable"]), 0)
        data = yaml.safe_load(self.cfg.read_text(encoding="utf-8"))
        self.assertEqual(data["model"]["base_url"], "https://api.malibu.tech/v1")
        self.assertEqual(data["api_key"], "secret-kept")
        self.assertEqual(data["max_tokens"], 4096)
        self.assertFalse(json.loads((self.base / "control" / "state.json").read_text())["enabled"])
        backups = list((self.base / "snapshots" / "switchboard-backups").glob("*default.yaml"))
        self.assertGreaterEqual(len(backups), 2)
        self.assertEqual(backups[-1].stat().st_mode & 0o777, 0o600)

    def test_stats_are_metadata_only_and_count_bypasses(self):
        logs = self.base / "logs"
        logs.mkdir(parents=True)
        recs = [
            {"input_tokens_original": 100, "input_tokens_optimized": 60, "tokens_saved": 40,
             "transforms_applied": ["router:kompress:0.55"], "optimization_latency_ms": 5, "total_latency_ms": 10, "cache_hit": True},
            {"input_tokens_original": 200, "input_tokens_optimized": 200, "tokens_saved": 0,
             "transforms_applied": [], "optimization_latency_ms": 30, "total_latency_ms": 40, "error": None},
        ]
        (logs / "requests-malibu.jsonl").write_text("\n".join(json.dumps(r) for r in recs) + "\n")
        t = sb.collect_stats()
        self.assertEqual(t["requests"], 2)
        self.assertEqual(t["tokens_saved"], 40)
        self.assertEqual(t["bypass_requests"], 1)
        self.assertEqual(t["savings_percent"], 13.33)
        self.assertEqual(t["transforms"]["router:kompress:0.55"], 1)

    def test_rotate_truncates_and_keeps_bounded_backups(self):
        logs = self.base / "logs"
        logs.mkdir(parents=True)
        log = logs / "requests-malibu.jsonl"
        log.write_text("x" * 100 + "\n")
        cfg = {"max_bytes": 10, "max_age_days": 14, "max_backups": 2, "compress": True}
        first = sb.rotate_logs(cfg, now=time.time())
        self.assertEqual(len(first), 1)
        self.assertEqual(log.read_text(), "")
        self.assertTrue(any(logs.glob("requests-malibu.jsonl.*.gz")))
        for i in range(3):
            log.write_text("y" * 100 + "\n")
            sb.rotate_logs(cfg, now=time.time() + i + 1)
        self.assertLessEqual(len(list(logs.glob("requests-malibu.jsonl.*.gz"))), 2)
        for f in logs.iterdir():
            self.assertEqual(f.stat().st_mode & 0o777, 0o600)

    def test_doctor_passes_for_clean_disabled_state(self):
        # disabled state uses original endpoints; retention present; secure perms
        st = json.loads((self.base / "control" / "state.json").read_text())
        st["enabled"] = False
        sb.save_json(self.base / "control" / "state.json", st)
        logs = self.base / "logs"
        logs.mkdir(parents=True)
        os.chmod(logs, 0o700)
        (logs / "requests-malibu.jsonl").write_text("{}\n")
        os.chmod(logs / "requests-malibu.jsonl", 0o600)
        sb.save_json(self.base / "config" / "retention.json", dict(sb.DEFAULT_RETENTION))
        self.assertEqual(sb.main(["doctor"]), 0)

    def test_watchdog_falls_back_to_direct_routing_when_no_proxy_is_healthy(self):
        import unittest.mock as mock
        with mock.patch.object(sb, "healthy", return_value=False), \
             mock.patch.object(sb, "wait_for_health", return_value=False), \
             mock.patch.object(sb, "restart_unit", return_value=True):
            rc = sb.main(["watchdog", "--once"])
        self.assertEqual(rc, 0)
        st = json.loads((self.base / "control" / "state.json").read_text())
        self.assertFalse(st["enabled"])
        import yaml
        data = yaml.safe_load(self.cfg.read_text(encoding="utf-8"))
        self.assertEqual(data["model"]["base_url"], "https://api.malibu.tech/v1")
        wd = json.loads((self.base / "control" / "watchdog-state.json").read_text())
        self.assertTrue(all(v.get("attempts") for v in wd.values()))


if __name__ == "__main__":
    unittest.main()
