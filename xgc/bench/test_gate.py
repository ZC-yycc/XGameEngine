"""回归门禁必须拒绝漏测、缩小规模和可重复的退化。"""
import json
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path


class Workflow(unittest.TestCase):
    def test_push_and_pr_use_release_comparison(self):
        path = Path(__file__).resolve().parents[2] / ".github/workflows/xgc.yml"
        workflow = path.read_text(encoding="utf8")
        self.assertIn("bench/gate.py", workflow)
        self.assertIn("github.event.pull_request.base.sha", workflow)
        self.assertIn("github.event.before", workflow)


class Gate(unittest.TestCase):
    def test_parse_durations_and_require_real_work(self):
        import gate
        line = ("test query_1m_reads ... M0 query_1m_reads reads=1000000 sum=499999500000 "
                "median=1ms min=800µs max=2ms "
                "samples=[800µs, 900µs, 950µs, 990µs, 1ms, 1.2ms, 1.3ms, 1.4ms, 2ms]")
        result = line + "\ntest result: ok. 1 passed; 0 failed; 0 ignored;"
        self.assertEqual(gate.parse("query_1m_reads", result)["median_ns"], 1000000)
        for broken in [result.replace("1000000", "1000"), result.replace("1 passed", "0 passed"),
                       result.replace("1ms min", "3ms min"), result + line,
                       result.replace("800µs, ", ""), result.replace("2ms]", "0ns]")]:
            with self.assertRaises(ValueError):
                gate.parse("query_1m_reads", broken)

    def test_alternation_and_repeated_slowdown(self):
        import gate
        calls = []

        def sample(side, name):
            calls.append(side)
            return {"median_ns": 106 if side == "head" else 100}

        result = gate.compare("transform_100k", sample)
        self.assertEqual(calls[:4], ["base", "head", "head", "base"])
        self.assertEqual(len(calls), 20)
        self.assertTrue(result["failed"])

    def test_regression_preserves_evidence_before_nonzero_exit(self):
        import gate
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for side in ("base", "head"):
                (root / side).touch()

            def binaries(workspace):
                side = "head" if workspace == gate.HERE else "base"
                return {package: root / side for package, _ in gate.WORKLOADS.values()}

            def sample(exe, name):
                return {"median_ns": 120 if exe.name == "head" else 100}

            with patch.object(gate, "build", binaries), patch.object(gate, "measure", sample), \
                    patch.object(gate.subprocess, "check_output", return_value="test"), \
                    patch.dict(gate.os.environ, {"GITHUB_ACTIONS": ""}), patch("builtins.print"):
                with self.assertRaises(SystemExit):
                    gate.run(root, root)
            rows = json.loads((root / "test.json").read_text(encoding="utf8"))["results"]
            self.assertEqual(set(rows), set(gate.WORKLOADS))
            self.assertTrue(all(row["failed"] and len(row["pairs"]) == 10 for row in rows.values()))

    def test_one_outlier_and_five_percent_boundary_are_not_regressions(self):
        import gate
        for head in [[105] * 5, [99, 100, 500, 99, 101], [109] * 5 + [100] * 5]:
            values = iter(head)
            def sample(side, name):
                return {"median_ns": next(values) if side == "head" else 100}
            result = gate.compare("transform_100k", sample)
            self.assertFalse(result["failed"])
            self.assertEqual(len(result["pairs"]), len(head))


if __name__ == "__main__":
    unittest.main()
