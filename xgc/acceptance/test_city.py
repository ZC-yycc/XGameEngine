"""S1 从完整批次和中断现场回归，不允许摘要通过就略过工作量、帧序和预算复核。"""

import copy
import json
from pathlib import Path
import re
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import city
import cold
from s1 import startup, window


class CityReceipts(unittest.TestCase):
    def test_changed_renderer_never_runs_even_if_cached_hash_matches(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            exe = root / "city"
            exe.write_bytes(b"abc")
            player = root / "player"
            player.write_bytes(b"abc")
            expected = city.digest(exe)

            def startup_done(*_):
                exe.write_bytes(b"abC")

            with patch.object(city, "digest", return_value=expected), \
                    patch("program_image.digest", return_value=expected), \
                    patch.object(startup, "capture", startup_done), \
                    patch.object(city, "sample", side_effect=AssertionError("执行了错误的渲染程序")), \
                    self.assertRaisesRegex(ValueError, "程序"):
                city.capture(root / "out", dict(player=player, render=exe, window=exe, cli=player))
            self.assertFalse((root / "out/receipt.json").exists())

    @classmethod
    def setUpClass(cls):
        archive = zipfile.ZipFile(city.EVIDENCE)
        cls.addClassCleanup(archive.close)
        cls.root = zipfile.Path(archive)
        cls.first = (cls.root / "gpu-01.log").read_text(encoding="utf8")
        cls.row = json.loads(cls.first.split("S1_RESULT ")[1].splitlines()[0])
        cls.pid = int(re.search(r"S1_FIXTURE assets-(\d+)", cls.first)[1])
        cls.adapter = cls.row["adapter_info"]
        cls.memory = json.loads((cls.root / "memory-01.log").read_bytes())

    def test_interrupted_load_cannot_be_completed_by_a_quick_repeat(self):
        with zipfile.ZipFile(city.EVIDENCE.with_name("load-interrupted-20261228.zip")) as archive:
            root = zipfile.Path(archive)
            pairs = root / "images"
            inputs = json.loads((pairs / "pairs.json").read_bytes())["inputs"]
            first = pairs / "head/first"
            slow = cold.record(first / "native-200000-3.log", "S1_COLD ")
            self.assertGreater(slow["ms"]["to_first_frame"], cold.BUDGET)
            with self.assertRaisesRegex(SystemExit, "超.*1 份"):
                cold.verify(first, 5, city_inputs=inputs, reference=window.VISIBILITY)
            cold.verify(pairs / "head/repeat", 5, city_inputs=inputs, reference=window.VISIBILITY)
            for count, cooked in cold.ORDER:
                path = root / "fixed" / cold.filename(4, count, cooked)
                with self.assertRaisesRegex(ValueError, "唯一成功记录"):
                    cold.record(path, "S1_COLD ")

    def test_load_order_and_player_identity(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in self.root.root.namelist():
                if name.startswith("load/"):
                    self.root.root.extract(name, tmp)
            root = Path(tmp) / "load"
            path = root / "images/pairs.json"
            pairs = json.loads(path.read_bytes())
            player = pairs["sha256"]["head"]
            with self.assertRaisesRegex(ValueError, "播放器"):
                startup.verify(root, "0" * 64)
            log = root / "images/head/repeat/native-50000-1.log"
            text = log.read_text(encoding="utf8")
            log.write_text(text.replace(pairs["runs"][0]["image"], "other.exe"), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "文件名"):
                startup.verify(root, player, window.VISIBILITY)
            log.write_text(re.sub(r'"finished_ns":\d+', '"finished_ns":1', text), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "乱序"):
                startup.verify(root, player, window.VISIBILITY)

    def test_changed_material_or_draw_counts(self):
        for key, field in (("workload", "material_counts"), ("workload", "packed_points_from_source"),
                           ("draw_calls", "directional_shadow"), ("evidence", "points_changed_pixels"),
                           ("submitted_instances", "main")):
            changed = copy.deepcopy(self.row)
            changed[key][field] = 0
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, key):
                city.inspect(self.first, "gpu", 50000, changed, self.adapter, self.pid)

    def test_no_timestamp_in_cpu_process(self):
        with self.assertRaisesRegex(ValueError, "CPU 进程"):
            city.timings(self.row, "cpu")

    def test_missing_gpu_channel(self):
        row = copy.deepcopy(self.row)
        del row["gpu"]["pass_ms"]["directional_cascade_2"]
        with self.assertRaisesRegex(ValueError, "七通道"):
            city.timings(row, "gpu")

    def test_pass_starts_determine_span_even_with_correct_durations(self):
        row = copy.deepcopy(self.row)
        row["gpu"]["offsets_ns"][0][-1] += 1
        with self.assertRaisesRegex(ValueError, "时间跨度"):
            city.timings(row, "gpu")

    def test_reordering_preserves_percentiles_but_breaks_totals(self):
        row = copy.deepcopy(self.row)
        values = row["ms"][city.CPU]["samples"]
        values.append(values.pop(0))
        with self.assertRaisesRegex(ValueError, "区间"):
            city.timings(row, "gpu")
        row = copy.deepcopy(self.row)
        values = row["gpu"]["pass_ms"]["instanced"]["samples"]
        values.append(values.pop(0))
        with self.assertRaisesRegex(ValueError, "通道之和"):
            city.timings(row, "gpu")

    def test_percentiles_extremes_and_sample_precision(self):
        for field in ("p50", "p95", "p99", "min", "max"):
            data = dict(self.row["ms"][city.CPU])
            data[field] += 0.000001
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, field):
                city.distribution(data, "cpu")
        data = copy.deepcopy(self.row["ms"][city.CPU])
        data["samples"][0] += 0.0000001
        with self.assertRaisesRegex(ValueError, "纳秒"):
            city.distribution(data, "cpu")

    def test_memory_pid_and_timeline(self):
        row = copy.deepcopy(self.memory)
        with self.assertRaisesRegex(ValueError, "进程不符"):
            city.inspect(json.dumps(row), "memory", 50000, self.row, self.adapter, row["pid"] + 1)
        row["poll_ms"].pop()
        with self.assertRaises(AssertionError):
            city.inspect(json.dumps(row), "memory", 50000, self.row, self.adapter, row["pid"])

    def test_window_requires_the_reference_light_count(self):
        text = (self.root / "window-01.log").read_text(encoding="utf8")
        ref = copy.deepcopy(self.row)
        ref["workload"]["packed_points_from_source"] = 8
        with self.assertRaisesRegex(ValueError, "场景和固定步配置"):
            window.verify(text, "window", 50000, ref)

    def test_dropped_window_frame_or_changed_readback(self):
        text = (self.root / "window-01.log").read_text(encoding="utf8")
        for marker in ("S1_FRAME 77 ", "S1_PIXELS ", "S1_DRAWS "):
            with self.subTest(marker=marker), self.assertRaises(ValueError):
                window.verify(text.replace(marker, "missing ", 1), "window", 50000, self.row)

    def test_single_outlier_fails_without_median_exemption(self):
        for key, limit in (("cpu", 6_700_000), ("vram", 3_000_000_000), ("gpu_sum", 11_000_000),
                           ("gpu_span", 11_000_000)):
            values = [limit] * 5
            city.check_budget(200000, key, values)
            values[1] += 1
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "超预算"):
                city.check_budget(200000, key, values)


if __name__ == "__main__":
    unittest.main()
