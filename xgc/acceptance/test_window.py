"""对原始帧做单点扰动，不能靠文件摘要或日志末行过关。"""

import json
from pathlib import Path
import re
from statistics import median
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch
from zipfile import ZipFile

from window import EVIDENCE, budgets, inspect, inspect_clicks, verify, verify_pairs, verify_stage_pair, verify_window_batch

sys.path.insert(0, str(Path(__file__).resolve().parent / "s6/native"))
import capture
from patch_display import patch_display_app
from prepare import HERE, isolate_lock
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

    def test_profile_keeps_display_holes_and_uses_original_frame_numbers(self):
        import profile_export
        profile = profile_export.report(EVIDENCE / "continuity.zip", "continuous-1.log")
        frames = profile["frames"]
        self.assertEqual(len(frames), 60)
        with ZipFile(EVIDENCE / "continuity.zip") as archive:
            log = archive.read("continuous-1.log").decode("utf8")
            receipt = json.loads(archive.read("receipt.json"))
        self.assertEqual(profile["binary"], receipt["binary_sha256"])
        self.assertEqual(profile["log"], receipt["runs"]["continuous-1.log"]["sha256"])
        pairs = re.findall(r"(?m)^s6 display_frame=(\d+) .*?first_pixel_out=(\d+)", log)
        self.assertEqual(len(pairs),len(frames))
        for row, (index, pixel) in zip(frames, pairs):
            self.assertEqual(row["present_id"], int(index)+1)
            self.assertEqual(row["pixel"] is not None,int(pixel)>0)
            self.assertGreater(row["gpu"],0)
            self.assertGreater(row["update"],0)
        self.assertTrue(any(row["pixel"] is None for row in frames))
        self.assertTrue(any(row["pixel"] for row in frames))
        with self.assertRaises(ValueError):
            profile_export.report(EVIDENCE / "continuity.zip", "absent.log")

    def test_baseline_cannot_replace_editor(self):
        with self.assertRaises(ValueError):
            inspect(self.logs["base"], "head")
        self.change("head", rb"max_latency=Some\(1\)", b"max_latency=None")
        self.change("head", rb"surface_present_mode_wgpu=Immediate", b"surface_present_mode_wgpu=Fifo")

    def test_present_return_is_not_display_evidence(self):
        # 即使 CPU 和 GPU 的三十帧均完整，也不能替代驱动的逐帧回报。
        with self.assertRaises(ValueError):
            inspect(self.logs["head"], "display")
        renamed = self.logs["head"].replace(b"window_mode=timestamps", b"window_mode=display")
        with self.assertRaisesRegex(ValueError, "显示"):
            inspect(renamed, "display")

    def test_continuous_requires_a_second_half_in_the_same_run(self):
        # 两个已验证的 30 帧进程不能靠改头尾、拼接冒充一次连续提交。
        with ZipFile(EVIDENCE / "modes.zip") as archive:
            a, b = (archive.read(f"immediate-{i}.log") for i in (1, 2))
        for raw in (a, a + b):
            renamed = raw.replace(b"window_mode=display", b"window_mode=continuous")
            with self.assertRaisesRegex(ValueError, "完整返回"):
                inspect(renamed, "continuous")
            forged = renamed.replace(b"native_completed_frames=30", b"native_completed_frames=60")
            with self.assertRaises(ValueError):
                inspect(forged, "continuous")
        # 声明另一轮启动或提前结束，也不能与前后帧拼成一份记录。
        for marker in (a.splitlines()[0], b"s6 native_completed_frames=30"):
            mixed = a.replace(b"s6 native_frame=15 ", marker + b"\ns6 native_frame=15 ")
            with self.subTest(marker=marker), self.assertRaises(ValueError):
                inspect(mixed, "immediate")

    def test_continuous_timeline_spans_the_midpoint(self):
        with ZipFile(EVIDENCE / "continuity.zip") as archive:
            raw = archive.read("continuous-1.log")
        self.assertEqual(inspect(raw, "continuous")[2]["midpoint_gap"], 1_927_300)
        for pattern, replacement in (
            (rb"native_frame=30 ", b"native_frame=0 "),
            (rb"native_gpu_frame=30 ", b"native_gpu_frame=0 "),
            (rb"present_id=31 ", b"present_id=1 "),
            (rb"stage_sync=61 ", b"stage_sync=1 "),
            (rb"s6 stage_sync=122 .+\n", b""),
            (rb"s6 vk_present_mode=0 .+\n", b""),
        ):
            changed = re.sub(pattern, replacement, raw, count=1)
            self.assertNotEqual(raw, changed)
            with self.subTest(pattern=pattern), self.assertRaises(ValueError):
                inspect(changed, "continuous")
        # 整段平移 1 ms 后两段内部依旧自洽，但第二段与第一段不能共用同一时间原点。
        shifted = re.sub(rb"(native_frame=[345]\d returned_ns=)(\d+)",
                         lambda m: m[1] + str(int(m[2]) + 1_000_000).encode(), raw)
        with self.assertRaisesRegex(ValueError, "显示帧 30 与 CPU 返回时间不一致"):
            inspect(shifted, "continuous")

    def test_continuous_requires_two_observations_in_each_half(self):
        with ZipFile(EVIDENCE / "continuity.zip") as archive:
            raw = archive.read("continuous-1.log")
        # 第一段只留第 0 号回报或第二段只留第 59 号回报，整趟仍能算出输出间隔。
        for remove in (b"6|15|24", b"32|40|49|58"):
            pattern = rb"(s6 display_frame=(?:" + remove + rb") .+ first_pixel_out=)\d+"
            with self.subTest(remove=remove), self.assertRaisesRegex(ValueError, "每半段"):
                inspect(re.sub(pattern, rb"\g<1>0", raw), "continuous")

    def test_continuous_does_not_move_the_peak_to_the_last_available_frame(self):
        with ZipFile(EVIDENCE / "continuity.zip") as archive:
            raw = archive.read("continuous-1.log")
            other = archive.read("continuous-3.log")
        report = inspect(raw, "continuous")[2]
        self.assertEqual(report["first_half_unavailable"], 26)
        self.assertEqual(report["second_half_unavailable"], 25)
        self.assertEqual(report["first_half_output_upper"], 26_927_211)
        self.assertEqual(report["second_half_output_upper"], 33_452_811)
        self.assertEqual((report["midpoint_unavailable"], report["midpoint_peak"]), (1, 0))
        self.assertEqual((report["final_unavailable"], report["final_peak"]), (0, 1))
        missing = re.sub(rb"(s6 display_frame=59 .+ first_pixel_out=)\d+", rb"\g<1>0", raw)
        report = inspect(missing, "continuous")[2]
        self.assertEqual((report["final_unavailable"], report["final_peak"]), (1, 0))
        self.assertEqual(report["second_half_unavailable"], 26)
        # 第三轮的末帧有回报，但峰值在前半段。
        report = inspect(other, "continuous")[2]
        self.assertEqual((report["final_unavailable"], report["final_peak"]), (0, 0))
        self.assertGreater(report["first_half_output_upper"], report["second_half_output_upper"])

    def test_only_display_build_replaces_the_vulkan_backend(self):
        source = (Path(__file__).resolve().parents[1] / "Cargo.lock").read_text(encoding="utf-8")
        for display in (True, False):
            lock, checksums = isolate_lock(source, display)
            self.assertEqual(set(checksums), {"egui-wgpu", "wgpu-hal"} if display else {"egui-wgpu"})
            for package in tomllib.loads(lock)["package"]:
                if package["name"] in ("wgpu-hal", "egui-wgpu"):
                    self.assertEqual(package["name"] in checksums, "source" not in package)
        with self.assertRaisesRegex(ValueError, "ash"):
            isolate_lock(source.replace("0.38.0+1.3.281", "0.38.1"), True)

    def test_display_clock_and_present_identity(self):
        with ZipFile(EVIDENCE / "display.zip") as logs:
            raw = logs.read("display-1.log")
        proof = inspect(raw, "display")[2]
        self.assertEqual(proof["unavailable"], raw.count(b"first_pixel_out=0\n"))
        for pattern, replacement in (
            (rb"s6 display_frame=1 .+\n", b""),
            (rb"present_id=2 ", b"present_id=1 "),
            (rb"display_frame=1 hwnd=\w+", b"display_frame=1 hwnd=0x0"),
            (rb"complete=1 ", b"complete=0 "),
            (rb"domain=1000208000 ", b"domain=3 "),
            (rb"domain_id=\d+", b"domain_id=18446744073709551615"),
            (rb"queue_end=\d+", b"queue_end=0"),
            (rb"first_pixel_out=[1-9]\d*", b"first_pixel_out=1"),
            (rb"pixel_ns=\d+", b"pixel_ns=1"),
            (rb"display_sync=end .+\n", b""),
        ):
            changed = re.sub(pattern, replacement, raw, count=1)
            self.assertNotEqual(changed, raw)
            with self.subTest(pattern=pattern), self.assertRaises(ValueError):
                inspect(changed, "display")
        with self.assertRaises(ValueError):
            inspect(re.sub(rb"first_pixel_out=\d+", b"first_pixel_out=0", raw), "display")

    def test_display_reports_unavailable_and_long_frames_separately(self):
        archive = EVIDENCE / "display.zip"
        self.assertEqual(digest(archive), "508182945abb8fe7fc0a76574dcfa8078c5c776f94e360b6aa75a0436e9b155a")
        metrics = verify_window_batch(archive, "display")
        self.assertEqual(metrics["unavailable"], [25, 25, 25, 26, 25])
        self.assertEqual(metrics["long_outputs"], [0, 0, 0, 0, 5])
        self.assertEqual(median(metrics["output_interval"]), 16_699_800)
        self.assertEqual(metrics["present_to_output_lower"][-1], 48_411_297)
        self.assertEqual(metrics["present_to_output_upper"][-1], 48_412_903)
        self.assertEqual(metrics["nonfinal_output_upper"][-1], 36_246_603)

    def test_calibration_uses_the_measured_host_interval(self):
        # 首批第五轮，两次偏移点估计相差两格 QPC，保留两端实测的范围。
        raw = (EVIDENCE / "sync-offset.log").read_bytes()
        report = inspect(raw, "display")[2]
        self.assertEqual(report["unavailable"], 26)
        self.assertLess(report["present_to_output_lower"], 18_747_300)
        self.assertGreater(report["present_to_output_upper"], 18_747_300)
        # 把整次尾校时平移到起点区间以外，不能靠扩大公差通过。
        broken = raw.replace(b"pixel_ns=23052461392600", b"pixel_ns=23052461397600")
        with self.assertRaisesRegex(ValueError, "偏移"):
            inspect(broken, "display")

    def test_display_cannot_reuse_another_cpu_timeline(self):
        with ZipFile(EVIDENCE / "display.zip") as logs:
            raw = logs.read("display-1.log")
        # 末帧仍晚于上一帧，单独检查 CPU 记录会通过。驱动回报与该帧却相差一秒。
        changed = re.sub(rb"(native_frame=29 returned_ns=)(\d+)",
                         lambda m: m[1] + str(int(m[2]) + 1_000_000_000).encode(), raw)
        with self.assertRaisesRegex(ValueError, "CPU 返回时间"):
            inspect(changed, "display")

    def test_stage_clocks_are_bound_to_the_same_submit(self):
        # 仅起止两次全域校时的试跑中，GPU 和队列时钟均存在可测漂移。
        drift = (EVIDENCE / "stage-drift.log").read_bytes()
        with self.assertRaisesRegex(ValueError, "阶段校时"):
            inspect(drift, "stages")
        with ZipFile(EVIDENCE / "stages.zip") as archive:
            raw = archive.read("stages-1.log")
        inspect(raw, "stages")
        for pattern, change in (
            (rb"stage_sync=62 before_qpc=\d+ qpc=\d+", b"stage_sync=62 before_qpc=2 qpc=1"),
            (rb"queue_ns=\d+", b"queue_ns=1"),
            (rb"gpu_tick=\d+", b"gpu_tick=1"),
            (rb"generation=\d+", b"generation=18446744073709551615"),
            (rb"images=\d+", b"images=0"),
            (rb"refresh_ns=\d+", b"refresh_ns=0"),
            (rb"interval_ns=\d+", b"interval_ns=0"),
            (rb"s6 stage_sync=12 .+\n", b""),
            (rb"stage_sync=11 ", b"stage_sync=10 "),
            (rb"stage_sync=7 ([^\n]+) queue_ns=\d+", rb"stage_sync=7 \1 queue_ns=1"),
            (rb"stage_sync=4 ([^\n]+) gpu_tick=\d+", rb"stage_sync=4 \1 gpu_tick=1"),
        ):
            changed = re.sub(pattern, change, raw, count=1)
            self.assertNotEqual(raw, changed)
            with self.subTest(pattern=pattern), self.assertRaises(ValueError):
                inspect(changed, "stages")
        # 两次校时一起改，偏移仍自洽，但队列完成不再落在提交和输出之间。
        changed = re.sub(rb"queue_ns=(\d+)",
                         lambda m: f"queue_ns={int(m[1]) + 1_000_000_000}".encode(), raw)
        with self.assertRaisesRegex(ValueError, "队列完成"):
            inspect(changed, "stages")
        # 交换链时钟和所有回报仍完整，跨批次拼接的 GPU 时钟必须被拒绝。
        changed = re.sub(rb"gpu_tick=(\d+)",
                         lambda m: f"gpu_tick={int(m[1]) + 1_000_000_000}".encode(), raw)
        with self.assertRaisesRegex(ValueError, "合成完成"):
            inspect(changed, "stages")

    def test_stage_batch_keeps_every_run_and_driver_period(self):
        archive = EVIDENCE / "stages.zip"
        self.assertEqual(digest(archive), "5dd609d5f5420af5418e5f67ee5ca7a6f87ab3a5a7d69a7833488d49952a4958")
        data = verify_window_batch(archive, "stages")
        self.assertEqual(data["unavailable"], [25, 25, 25, 25, 26])
        self.assertEqual(data["refresh"], [16_666_666] * 5)
        self.assertEqual(data["images"], [2] * 5)
        self.assertEqual(max(data["present_to_queue_upper"]), 5_393_061)
        self.assertEqual(max(data["queue_to_output_lower"]), 27_264_855)
        self.assertEqual(data["long_after_queue"], [0] * 5)

    def test_prior_peak_separates_queue_and_output_intervals(self):
        with ZipFile(EVIDENCE / "display.zip") as archive:
            old = inspect(archive.read("display-5.log"), "display")[2]
        self.assertEqual(old["tail_submit_gap"], 3_666_700)
        self.assertEqual(old["tail_queue_gap"], 4_970_976)
        self.assertEqual(old["tail_output_gap"], 16_666_600)
        self.assertNotIn("queue_to_output_lower", old)

    def test_stage_repetition_is_independent_and_keeps_bounds(self):
        first = EVIDENCE / "stages.zip"
        second = EVIDENCE / "repeat.zip"
        self.assertEqual(digest(second), "8477d0ac7b057c024d917250ccc44d4da05d3e8f138c6e4fb44cd3d89f4de767")
        with self.assertRaisesRegex(ValueError, "进程重复"):
            verify_stage_pair(first, first)
        a, b = verify_stage_pair(first, second)
        self.assertEqual(sum(a["unavailable"]) + sum(b["unavailable"]), 255)
        self.assertEqual(min(a["min_after_queue"] + b["min_after_queue"]), 15_238_640)
        self.assertEqual(max(a["present_to_output_upper"] + b["present_to_output_upper"]), 30_399_960)
        self.assertEqual(sum(a["longer_after_queue"] + b["longer_after_queue"]), 45)

    def test_independent_stage_archives_do_not_need_an_existing_baseline(self):
        command = [sys.executable, "-B", "-X", "utf8", str(Path(__file__).with_name("window.py")),
                   "--stage-pair", str(EVIDENCE / "stages.zip"), str(EVIDENCE / "repeat.zip")]
        run = subprocess.run(command, capture_output=True, encoding="utf8")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("stages longer_after_queue=24/24", run.stdout)
        self.assertIn("repeat longer_after_queue=21/21", run.stdout)
        self.assertNotIn("display unavailable=", run.stdout)

    def reject_display_capture(self, group, reason):
        with ZipFile(EVIDENCE / f"{group}.zip") as logs:
            raw = logs.read(f"{group}-5.log")
        pid = inspect(raw, group)[0]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            exe = root / "sample.exe"
            exe.write_bytes(b"probe")
            with patch.object(capture, "verify_city"), patch.object(subprocess, "Popen") as start:
                child = start.return_value.__enter__.return_value
                child.pid = int(pid)

                def write_log(**_):
                    start.call_args.kwargs["stdout"].write(raw)
                    return 0

                child.wait.side_effect = write_log
                with self.assertRaisesRegex(ValueError, reason):
                    capture.capture(exe, root, "display", root / "old.log", digest(exe))

    def test_capture_requires_calibrated_queue_and_device(self):
        # 旧样本有队列结束时刻，但只有首像素做过校时，不能分解两者之间的延迟。
        self.reject_display_capture("display", "阶段校时")

    def test_mode_comparison_requires_actual_vulkan_mode(self):
        # 即使 wgpu 的首选模式和帧时间都齐全，仍需验证实际创建的交换链。
        self.reject_display_capture("stages", "Vulkan 呈现模式")
        with ZipFile(EVIDENCE / "display.zip") as logs:
            history = logs.read("display-1.log")
        forged = history.replace(b"s6 display_clock=", b"s6 vk_present_mode=0 min_images=2 images=2\ns6 display_clock=")
        with self.assertRaisesRegex(ValueError, "Vulkan 呈现模式"):
            inspect(forged, "display")

    def test_mode_replay_checks_pairs_and_separates_last_frame(self):
        first, repeat = EVIDENCE / "modes.zip", EVIDENCE / "modes-repeat.zip"
        self.assertEqual(digest(first), "fb5efe2988b9078996f9be98c5cd5df41a1ce4217007208722c76daa27af6364")
        self.assertEqual(digest(repeat), "c8d7be6311b85a41f052cc8fa212689ae375de61014b764ad431dc7f31f5e13a")
        with self.assertRaisesRegex(ValueError, "进程重复"):
            verify_pairs(first, first, alternative="mailbox")
        with self.assertRaisesRegex(ValueError, "交错"):
            verify_pairs(repeat, first, alternative="mailbox")
        groups = verify_pairs(first, repeat, alternative="mailbox")
        self.assertEqual([sum(d["unavailable"]) for d in groups.values()], [127, 130, 128, 127])
        for group in groups.values():
            self.assertEqual(group["final_peak"], [1] * 5)
            self.assertEqual(group["long_outputs"], [0] * 5)
            self.assertEqual(group["images"], [2] * 5)
        self.assertEqual(median(groups["immediate"]["present_to_output_upper"]), 24_871_866)
        self.assertEqual(median(groups["repeat_mailbox"]["present_to_output_upper"]), 28_448_160)
        self.assertLess(max(groups["repeat_mailbox"]["nonfinal_output_upper"]), 21_000_000)
        command = [sys.executable, "-B", "-X", "utf8", str(Path(__file__).with_name("window.py")),
                   "--modes", str(first), str(repeat)]
        run = subprocess.run(command, capture_output=True, encoding="utf8")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("immediate unavailable=127/150", run.stdout)
        self.assertIn("repeat_mailbox final_peak=5/5", run.stdout)
        self.assertNotIn("stages unavailable=", run.stdout)

    def test_modes_cannot_be_inferred_from_header_or_file_order(self):
        with ZipFile(EVIDENCE / "modes.zip") as archive:
            logs = {n: archive.read(n) for n in archive.namelist()}
        raw = logs["mailbox-1.log"]
        for token, value in [(b"vk_present_mode=1", b"vk_present_mode=0"),
                             (b"min_images=2", b"min_images=3"), (b"min_images=2 images=2", b"min_images=2 images=3")]:
            with self.assertRaisesRegex(ValueError, "Vulkan 呈现模式"):
                inspect(raw.replace(token, value), "mailbox")
        # 即使日志和对应摘要一起调换，按主机时钟也能发现实际执行顺序错误。
        record = json.loads(logs.pop("receipt.json"))
        a, b = "mailbox-1.log", "mailbox-2.log"
        for entries in (logs, record["runs"]):
            entries[a], entries[b] = entries[b], entries[a]
        with tempfile.TemporaryDirectory() as tmp:
            changed = Path(tmp) / "changed.zip"
            with ZipFile(changed, "x") as archive:
                for name, data in logs.items():
                    archive.writestr(name, data)
                archive.writestr("receipt.json", json.dumps(record))
            with self.assertRaisesRegex(ValueError, "交错"):
                verify_pairs(changed, alternative="mailbox")

    def test_unavailable_final_frame_does_not_promote_an_earlier_output(self):
        with ZipFile(EVIDENCE / "modes.zip") as archive:
            raw = archive.read("mailbox-1.log")
        missing = re.sub(rb"(s6 display_frame=29 .+? first_pixel_out=)\d+", rb"\g<1>0", raw)
        report = inspect(missing, "mailbox")[2]
        self.assertEqual(report["unavailable"], 27)
        self.assertEqual(report["final_unavailable"], 1)
        self.assertEqual(report["final_peak"], 0)
        self.assertEqual(report["nonfinal_output_upper"], report["present_to_output_upper"])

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
        results = verify_window_batch(archive, "act")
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
                    capture.batch(None, None, root, "unused", "actions")
                with self.assertRaises(FileExistsError):
                    capture.batch(None, None, root, "unused", "actions")
                self.assertEqual(launch.call_count, 2)
                self.assertEqual((root / "act-1.log").read_bytes(), raw)
                self.assertEqual((root / "act-2.log").read_bytes(), b"incomplete")
                self.assertFalse((root / "paint.zip").exists())


class ContinuityTests(unittest.TestCase):
    def test_continuous_pair_keeps_every_overrun_and_counts_only_valid_pixels(self):
        archive = EVIDENCE / "continuity.zip"
        self.assertEqual(digest(archive), "19c1fd9fe8cb616a53264b9c11183281aac528f5b215b2897746f357961bee8f")
        groups = verify_pairs(archive, alternative="continuous")
        short, long = groups["control_30"], groups["continuous"]
        self.assertEqual(short["long_outputs"], [3, 0, 5, 0, 0])
        self.assertEqual(long["long_outputs"], [1, 0, 0, 0, 0])
        self.assertEqual(short["long_nonfinal"], [2, 0, 5, 0, 0])
        self.assertEqual(short["long_after_queue"], [1, 0, 2, 0, 0])
        self.assertEqual(short["long_after_uncertain"], [2, 0, 1, 0, 0])
        self.assertEqual(long["long_after_within"], [1, 0, 0, 0, 0])
        for group in (short, long):
            self.assertEqual(group["long_after_dominates"], group["long_outputs"])
            for i, count in enumerate(group["long_outputs"]):
                self.assertEqual(count, sum(group[k][i] for k in
                                 ("long_after_queue", "long_after_within", "long_after_uncertain")))
        self.assertEqual(max(short["present_to_output_upper"]), 55_978_149)
        self.assertEqual(long["midpoint_unavailable"], [1] * 5)
        self.assertEqual(max(long["midpoint_gap"]), 2_857_100)
        self.assertEqual(sum(long["first_half_unavailable"]), 128)
        self.assertEqual(sum(long["second_half_unavailable"]), 129)
        command = [sys.executable, "-B", "-X", "utf8", str(Path(__file__).with_name("window.py")),
                   "--continuity", str(archive)]
        run = subprocess.run(command, capture_output=True, encoding="utf8")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("control_30 long_outputs=8/29", run.stdout)
        self.assertIn("control_30 long_after_uncertain=3/8", run.stdout)
        self.assertIn("continuous long_outputs=1/43", run.stdout)
        self.assertIn("continuous unavailable=257/300", run.stdout)
        self.assertNotIn("mailbox unavailable=", run.stdout)

    def test_generated_app_sets_one_readback_boundary(self):
        # 托管机无需已有 Vulkan 设备或驱动缓存，也应当能验证生成的应用入口。
        app = patch_display_app((HERE / "native_s6.rs").read_text(encoding="utf8"))
        self.assertIn('Some("continuous") => 60,', app)
        self.assertIn('Some("display" | "mailbox") => 30,', app)
        self.assertEqual(app.count("wgpu::hal::vulkan::xgc_display::set_samples(samples);"), 1)
        self.assertIn("if self.frames.len() == self.samples {", app)
        self.assertIn("count: (self.samples * 2) as u32", app)
        self.assertIn("self.samples * VIEWPORT_PASSES.len()", app)
        hal = (HERE / "display.rs").read_text(encoding="utf8")
        self.assertIn("resize(raw, swapchain, samples as u32)", hal)
        self.assertIn("Vec::with_capacity(2 * samples + 3)", hal)
        self.assertIn("assert_eq!(self.frames.len(), self.samples);", hal)

    def test_collection_alternates_duration_and_never_reuses_a_directory(self):
        with tempfile.TemporaryDirectory() as temp:
            out = Path(temp) / "pairs"
            with patch.object(capture, "archive") as archive, patch.object(capture, "capture") as start:
                capture.batch(None, None, out, "unused", "continuity")
                self.assertEqual([call.args[2] for call in start.call_args_list],
                                 ["display", "continuous", "continuous", "display"] * 2 + ["display", "continuous"])
                self.assertEqual(len(archive.call_args.args[2]), 10)
                with self.assertRaises(FileExistsError):
                    capture.batch(None, None, out, "unused", "continuity")


if __name__ == "__main__":
    unittest.main()
