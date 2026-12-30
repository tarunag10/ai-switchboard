import importlib.util
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("run_benchmark", ROOT / "benchmarks" / "compression" / "run_benchmark.py")
rb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rb)


class BenchmarkCaseTests(unittest.TestCase):
    def test_nine_categories_are_present_and_self_consistent(self):
        cases = rb.build_cases()
        self.assertEqual(len(cases), 9)
        self.assertEqual(len({c["id"] for c in cases}), 9)
        categories = " ".join(" ".join(c["categories"]) for c in cases).lower()
        for required in ["coding agents", "long-context conversations", "legal reasoning",
                         "repository analysis", "terminal output", "structured tool calls",
                         "json and xml", "streaming responses", "multi-turn agent workflows"]:
            self.assertIn(required, categories)
        for case in cases:
            self.assertTrue(case["expected"])
            self.assertTrue(case["anchors"])
            self.assertTrue(rb.check_anchors(case, case["messages"]), case["id"])
            self.assertTrue(rb.check_tool_structure(case, case["messages"]), case["id"])
        self.assertTrue([c for c in cases if c.get("stream")])

    def test_message_text_includes_tool_calls_and_content(self):
        text = rb.message_text([
            {"role": "assistant", "content": None, "tool_calls": [{"id": "call_x"}]},
            {"role": "tool", "tool_call_id": "call_x", "content": "payload"},
        ])
        self.assertIn("call_x", text)
        self.assertIn("payload", text)


if __name__ == "__main__":
    unittest.main()
