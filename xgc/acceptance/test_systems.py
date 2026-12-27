"""S2、S4 同口径复核，故意污染真实收据以验证各道门槛。"""

import json
import re
import shutil
import tempfile
import unittest
from pathlib import Path

import systems


class SystemReceipts(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        for scene in ("s2", "s4"):
            source = Path(__file__).parent / scene / "evidence/geometry-20261226"
            for log in source.iterdir():
                shutil.copyfile(log, self.root / log.name)

    def edit(self, name, old, new):
        file = self.root / name
        text = file.read_text(encoding="utf8")
        self.assertIn(old, text)
        file.write_text(text.replace(old, new), encoding="utf8")

    def test_review_all_rounds(self):
        result = systems.verify(self.root)
        self.assertEqual(result["s2"]["gpu_ms"]["median"], 0.412256)
        self.assertEqual(result["s4"]["peak_bytes"]["max"], 395567104)

    def test_incomplete_gpu_is_rejected(self):
        self.edit("script_city_gpu-1.log", "1 passed", "0 passed")
        with self.assertRaises(ValueError):
            systems.verify(self.root)

    def test_missing_cpu_round(self):
        (self.root / "physics_yard_mid-3.log").unlink()
        with self.assertRaises(FileNotFoundError):
            systems.verify(self.root)

    def test_one_run_cannot_replace_another_round(self):
        for stem, suffix in (("script_city_batch_10k", "log"), ("physics_yard_gpu", "log"),
                             ("script_city_gpu-memory", "json")):
            first = self.root / f"{stem}-1.{suffix}"
            second = self.root / f"{stem}-2.{suffix}"
            with self.subTest(stem=stem):
                prior = second.read_bytes()
                try:
                    shutil.copyfile(first, second)
                    with self.assertRaisesRegex(ValueError, "重复"):
                        systems.verify(self.root)
                finally:
                    second.write_bytes(prior)

    def test_cannot_mix_frames_or_memory_from_another_view(self):
        self.edit("physics_yard_gpu-memory-4.json", "76d7c7d3cc0ef5a5", "0000000000000001")
        with self.assertRaises(ValueError):
            systems.verify(self.root)

    def test_incomplete_memory_poll_must_fail(self):
        path = self.root / "physics_yard_gpu-memory-1.json"
        row = json.loads(path.read_text(encoding="utf8"))
        row["nonzero_polls"] = 1
        path.write_text(json.dumps(row), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "内存记录无效"):
            systems.verify(self.root)

    def test_inconsistent_counter_history_must_fail(self):
        path = self.root / "physics_yard_gpu-memory-1.json"
        raw = path.read_text(encoding="utf8")
        for key in ("order", "duration", "budget", "negative", "polls"):
            row = json.loads(raw)
            if key == "order":
                row["changes"].reverse()
            elif key == "duration":
                row["duration_ms"] = row["changes"][-1]["elapsed_ms"] - 1
            elif key == "budget":
                row["budget_bytes"] *= 2
            elif key == "negative":
                row["changes"][0]["dedicated_bytes"] = -1
            else:
                row["polls"] = row["nonzero_polls"] = 10
            path.write_text(json.dumps(row), encoding="utf8")
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "内存记录无效"):
                systems.verify(self.root)

    def test_one_memory_overrun_must_fail(self):
        path = self.root / "script_city_gpu-memory-2.json"
        row = json.loads(path.read_text(encoding="utf8"))
        row["peak_working_set_bytes"] = 990000000
        path.write_text(json.dumps(row), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "peak_bytes"):
            systems.verify(self.root)

    def test_median_over_budget(self):
        for i in range(1, 4):
            path = self.root / f"script_city_batch_10k-{i}.log"
            text = re.sub(r"(S4 script_phase .* p99_ms=)[\d.]+", r"\g<1>1.200",
                          path.read_text(encoding="utf8"))
            path.write_text(text, encoding="utf8")
        with self.assertRaisesRegex(ValueError, "script_ms"):
            systems.verify(self.root)


if __name__ == "__main__":
    unittest.main()
