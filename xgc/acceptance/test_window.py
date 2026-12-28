"""对原始帧做单点扰动，不能靠文件摘要或日志末行过关。"""

from pathlib import Path
import re
from statistics import median
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

from window import EVIDENCE, budgets, inspect, inspect_clicks, verify, verify_click_batch

sys.path.insert(0, str(Path(__file__).resolve().parent / "s6/native"))
import capture
from program_image import digest


class NativeWindowTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with ZipFile(EVIDENCE / "frames.zip") as archive:
            cls.logs = {group: archive.read(f"{group}-1.log") for group in ("base", "head", "act")}

    def change(self, group, pattern, replacement):
        altered = re.sub(pattern, replacement, self.logs[group], count=1)
        self.assertNotEqual(altered, self.logs[group])
        with self.assertRaises(ValueError):
            inspect(altered, group)

    def test_baseline_cannot_replace_editor(self):
        with self.assertRaises(ValueError):
            inspect(self.logs["base"], "head")
        self.change("head", rb"max_latency=Some\(1\)", b"max_latency=None")
        self.change("head", rb"surface_present_mode_wgpu=Immediate", b"surface_present_mode_wgpu=Fifo")

    def test_missing_or_reordered_frame(self):
        self.change("head", rb"s6 native_frame=7 .+\n", b"")
        self.change("head", b"native_gpu_frame=4 ", b"native_gpu_frame=3 ")
        self.change("head", rb"native_frame=2 returned_ns=\d+", b"native_frame=2 returned_ns=1")
        self.change("head", b"native_completed_frames=30", b"native_completed_frames=29")

    def test_real_viewport_and_surface(self):
        self.change("head", b"viewport_indices=6", b"viewport_indices=0")
        self.change("head", rb"surface_extent_px=\[1280, 720\]", b"surface_extent_px=[800, 450]")
        self.change("head", rb"painter_wall_ms=[0-9.]+", b"painter_wall_ms=0.000001")
        self.change("head", rb"surface_pass_ticks=\[\d+, \d+\]", b"surface_pass_ticks=[1, 2]")
        self.change("head", b"xgc-tone-map-pass", b"xgc-instanced-pass")

    def test_event_must_change_the_expected_entity(self):
        self.change("act", b"kind=select selected=1", b"kind=select selected=2")
        self.change("act", b"kind=focus", b"kind=edit")
        self.change("act", rb"kind=edit (.+?) undo=true", rb"kind=edit \1 undo=false")
        self.change("act", rb"kind=redo (.+?) hash=\w+", rb"kind=redo \1 hash=0000000000000001")
        self.change("act", rb"kind=restore (.+?) hash=\w+", rb"kind=restore \1 hash=0000000000000001")
        self.change("act", rb"hwnd=0x\w+", b"hwnd=0xff")
        self.change("act", rb"kind=restore (.+?) x=\d+", rb"kind=restore \1 x=1280")
        self.change("act", rb"s6 action=24 .+\n", b"")
        self.change("act", b"after_release_moves=0", b"after_release_moves=1")
        self.change("act", rb"device_callback_after_close=\w+", b"device_callback_after_close=Unknown")

    def test_median_of_five_and_exact_budget(self):
        batch = verify(EVIDENCE)
        for group, key, limit in [("head", "gpu", 4_000_000), ("head", "ui", 8_000_000),
                                  ("act", "edit_ui", 8_000_000)]:
            prior = batch[group][key]
            values = batch[group][key] = [limit, limit, limit, limit + 1, limit + 1]
            budgets(batch)
            values[2] += 1
            with self.assertRaises(ValueError):
                budgets(batch)
            batch[group][key] = prior

    def test_independent_capture_explains_rejected_frames(self):
        # 正式五轮后另开项目复跑。完成行、世界哈希都正确也不能吞掉输入边界的变化。
        with ZipFile(EVIDENCE / "independent.zip") as archive:
            inspect(archive.read("timing.log"), "head")
            for i in (1, 2, 3, 4):
                inspect(archive.read(f"fresh-{i}.log"), "act")
            for name, count in (("actions.log", 2), ("fresh-5.log", 1)):
                with self.subTest(name=name), self.assertRaisesRegex(ValueError, f"顺延了 {count} 条"):
                    inspect(archive.read(name), "act")
            with self.assertRaisesRegex(ValueError, "未收到完整返回"):
                inspect(archive.read("desk-1.log"), "act")

    def test_new_capture_requires_proof_of_each_native_click(self):
        # 旧样本的顺延计数为零，但没有保留投递时机，不能当作新入口的复验。
        raw = self.logs["act"]
        pid = inspect(raw, "act")[0]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            exe = root / "test.exe"
            exe.write_bytes(b"probe")
            log = root / "trial.log"
            with patch.object(capture, "verify_city"), patch.object(subprocess, "Popen") as start:
                child = start.return_value.__enter__.return_value
                child.pid = int(pid)

                def write_log(**_):
                    start.call_args.kwargs["stdout"].write(raw)
                    return 0

                child.wait.side_effect = write_log
                with self.assertRaisesRegex(ValueError, "点击回执"):
                    capture.capture(exe, root, "actions", log, digest(exe))
                start.assert_called_once()
                self.assertEqual(log.read_bytes(), raw)

    def test_five_paint_runs_and_click_receipts(self):
        archive = EVIDENCE / "paint.zip"
        self.assertEqual(digest(archive), "491ce564facdbff0fe521abc0ba9029a18cc5cb7536d6cf3fdc6bae13b8d96b6")
        results = verify_click_batch(archive)
        self.assertEqual({k: median(v) for k, v in results.items()}, {
            "select_ui": 1949300, "focus_ui": 2046800, "edit_ui": 1808500,
            "undo_ui": 1800200, "redo_ui": 1733500, "restore_ui": 1943000,
        })
        with ZipFile(archive) as logs:
            raw = logs.read("act-1.log")
        line = re.search(rb"(?m)^s6 paint_click=0 .+\n", raw)[0]
        for altered in (b"", line * 2, line.replace(b"click=0", b"click=1"),
                        re.sub(rb"hwnd=\w+", b"hwnd=0xff", line), re.sub(rb"x=\d+", b"x=11", line)):
            with self.subTest(record=altered), self.assertRaisesRegex(ValueError, "点击回执"):
                inspect_clicks(raw.replace(line, altered))

    def test_interruption_preserves_raw_logs_without_completing_batch(self):
        with tempfile.TemporaryDirectory() as tmp, ZipFile(EVIDENCE / "paint.zip") as logs:
            root = Path(tmp) / "run"
            raw = logs.read("act-1.log")

            def process(exe, city, mode, output, expected):
                if output.name == "act-1.log":
                    output.write_bytes(raw)
                    return {}
                output.write_bytes(b"incomplete")
                raise ValueError("采集提前终止")

            with patch.object(capture, "capture", side_effect=process) as launch:
                with self.assertRaisesRegex(ValueError, "提前终止"):
                    capture.batch(None, None, root, "unused")
                with self.assertRaises(FileExistsError):
                    capture.batch(None, None, root, "unused")
                self.assertEqual(launch.call_count, 2)
                self.assertEqual((root / "act-1.log").read_bytes(), raw)
                self.assertEqual((root / "act-2.log").read_bytes(), b"incomplete")
                self.assertFalse((root / "paint.zip").exists())


if __name__ == "__main__":
    unittest.main()
