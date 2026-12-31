"""从十份独立进程收据出发，改变一项就能证明拒绝的具体原因。"""

import gzip
import json
import re
import shutil
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

import editor


class EditorReceipts(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "batch"
        shutil.copytree(editor.EVIDENCE, self.root)

    def replace(self, name, text):
        # 同步重算日志摘要，使验证必须走到被破坏的那条语义。
        (self.root / name).write_text(text, encoding="utf8")
        path = self.root / "receipt.json"
        receipt = json.loads(path.read_bytes())
        receipt["runs"][name]["log_sha256"] = editor.sha(text.encode())
        path.write_text(json.dumps(receipt), encoding="utf8")

    def memory(self, **updates):
        name = "memory-4.json"
        row = json.loads((self.root / name).read_bytes())
        row.update(updates)
        self.replace(name, json.dumps(row))
        return row

    def test_complete(self):
        result = editor.verify(self.root)
        self.assertEqual(result["covered_pixels"], 52493)
        self.assertEqual(len(result["peak_bytes"]), 5)
        self.assertEqual(len(result["p99_ms"]), 27)

    def test_archived_fixture_cannot_attest_to_another_build(self):
        path = self.root / "receipt.json"
        receipt = json.loads(path.read_bytes())
        receipt["exe_sha256"] = "f" * 64
        path.write_text(json.dumps(receipt), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "归档程序不符"):
            editor.verify(self.root)

    def test_pinned_build_cannot_attest_to_a_different_project(self):
        path = self.root / "receipt.json"
        receipt = json.loads(path.read_bytes())
        for run in receipt["runs"].values():
            run["inputs"]["project.xgc"] = "0" * 64
        path.write_text(json.dumps(receipt), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "夹具或画面不符"):
            editor.verify(self.root)

    def test_rounded_microseconds_cannot_prove_exact_totals(self):
        old = editor.HERE / "calibration-20261225/s6.log"
        with self.assertRaisesRegex(ValueError, "纳秒样本"):
            editor.timings(old.read_text(encoding="utf8"))

    def test_cannot_repeat_one_run(self):
        self.replace("timing-2.log", (self.root / "timing-1.log").read_text(encoding="utf8"))
        with self.assertRaisesRegex(ValueError, "重复或乱序"):
            editor.verify(self.root)

    def test_log_digest_uses_the_bytes_actually_reviewed(self):
        # 第二次打开可能已读到不同内容，摘要和预算必须来自同一次读取。
        original = Path.read_text
        seen = set()

        def once(path, *args, **kwargs):
            self.assertNotIn(path, seen)
            seen.add(path)
            return original(path, *args, **kwargs)

        with patch.object(Path, "read_text", once):
            editor.verify(self.root)
        self.assertEqual(len(seen), 10)

    def test_cannot_mix_successful_processes_from_two_adapters(self):
        name = "timing-5.log"
        log = (self.root / name).read_text(encoding="utf8")
        self.replace(name, log.replace("RTX 2060", "other"))
        with self.assertRaisesRegex(ValueError, "适配器"):
            editor.verify(self.root)

    def test_permuted_frame_keeps_percentiles_but_breaks_totals(self):
        log = (self.root / "timing-2.log").read_text(encoding="utf8")
        for key, expected in (("select_layout", "布局"), ("viewport_gpu_instanced", "通道之和")):
            values = editor.samples(log, key, 10 if key.startswith("select") else 30)
            start = json.dumps(values)
            values.append(values.pop(0))
            changed = log.replace(start, json.dumps(values))
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, expected):
                editor.timings(changed)

    def test_missing_memory_round(self):
        (self.root / "memory-3.json").unlink()
        with self.assertRaises(FileNotFoundError):
            editor.verify(self.root)

    def test_wrong_process_or_insufficient_polling(self):
        row = self.memory()
        self.memory(pid=row["pid"] + 1)
        with self.assertRaisesRegex(ValueError, "进程与采样"):
            editor.verify(self.root)
        self.memory(pid=row["pid"], nonzero_polls=1)
        with self.assertRaisesRegex(ValueError, "内存记录无效"):
            editor.verify(self.root)

    def test_memory_has_no_median_exemption(self):
        total = editor.BUDGET - self.memory()["peak_sampled_bytes"]
        self.memory(peak_working_set_bytes=total)
        self.assertEqual(max(editor.verify(self.root)["peak_bytes"]), editor.BUDGET)
        self.memory(peak_working_set_bytes=total + 1)
        with self.assertRaisesRegex(ValueError, "峰值工作集"):
            editor.verify(self.root)

    def test_reject_changed_pixel_even_if_coverage_matches(self):
        path = self.root / "viewport.rgba8.gz"
        image = bytearray(gzip.decompress(path.read_bytes()))
        offset = next(i for i in range(4, len(image), 4) if image[i:i+4] != image[:4])
        image[offset] ^= 1
        path.write_bytes(gzip.compress(image))
        with self.assertRaisesRegex(ValueError, "画面不符"):
            editor.verify(self.root)

    def test_cannot_skip_a_measurement_or_fake_a_success(self):
        log = (self.root / "timing-1.log").read_text(encoding="utf8")
        for field in ("inspector_edit_layout n=", "viewport_gpu_shadow_cascade_2 n=",
                      "viewport_cpu_submit rust_test_thread_alloc_calls=", "1 passed",
                      "entities=50000", "directional_shadow_draw_calls: 4", "initial_hash="):
            self.assertIn(field, log)
            with self.subTest(field=field), self.assertRaises(ValueError):
                editor.inspect(log.replace(field, "changed"))

    def test_wrong_raw_value_or_gpu_interval(self):
        log = (self.root / "timing-1.log").read_text(encoding="utf8")
        with self.assertRaisesRegex(ValueError, "p99 与原始"):
            editor.timings(re.sub(r"p99_ms=[\d.]+", "p99_ms=999.999", log, count=1))
        match = re.search(r"viewport_gpu_offsets_ns=(.+)", log)
        offsets = json.loads(match[1])
        offsets[0][-1] += 10_000_000
        with self.assertRaisesRegex(ValueError, "时间跨度"):
            editor.timings(log.replace(match[1], json.dumps(offsets)))

    def test_load_just_over_budget_survives_rounding(self):
        for index in range(1, 4):
            name = f"timing-{index}.log"
            log = (self.root / name).read_text(encoding="utf8")
            line = (f"s6 {editor.LOAD} n=5 p50_ms=500.000 p95_ms=500.000 "
                    f"p99_ms=500.000 raw_ns={[500_000_001] * 5}")
            self.replace(name, re.sub(rf"s6 {editor.LOAD} n=.+", line, log))
            if index < 3:
                editor.verify(self.root)
        with self.assertRaisesRegex(ValueError, "p99 超预算"):
            editor.verify(self.root)


if __name__ == "__main__":
    unittest.main()
