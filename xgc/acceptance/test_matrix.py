"""六场景的编排与反例。S2/S4 用真实原表，其他场景的进程和预算由各自测试覆盖。"""

from contextlib import redirect_stdout
import io
import itertools
import json
from pathlib import Path
import stat
import subprocess
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zipfile

import matrix
import series
from matrix import city, crowd, editor, streaming, systems
from program_image import digest


class EditorGateTests(unittest.TestCase):
    def test_missing_editor_stops_before_preparation(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(matrix, "build") as build:
            root = Path(temp) / "batch"
            with self.assertRaisesRegex(ValueError, "S6 编辑器采集"):
                matrix.capture(root)
            build.assert_not_called()
            self.assertFalse(root.exists())


class MatrixTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "batch"
        self.enterContext(redirect_stdout(io.StringIO()))
        self.enterContext(patch.object(time, "time_ns", side_effect=itertools.count(100)))
        self.enterContext(patch.object(series, "executable", self.executable))
        self.events = []
        self.players = []
        self.results = {}
        self.commands = iter(systems.schedule())
        self.adapter = systems.verify()["adapter"]
        self.run = self.enterContext(patch.object(subprocess, "run", side_effect=self.system_process))
        self.enterContext(patch.dict(matrix.COLLECTORS, {"s6": SimpleNamespace(capture=self.collect)}))
        for module in (city, crowd):
            self.enterContext(patch.object(module, "capture", self.collect))
        for module in (city, crowd, editor):
            self.enterContext(patch.object(module, "verify", self.result))
        self.enterContext(patch.object(streaming, "capture", self.streaming))
        self.enterContext(patch.object(streaming, "report", self.result))

    def executable(self, args, target):
        self.assertTrue("--release" in args and "--no-run" in args or target == "xgc")
        self.events.append(target)
        path = self.root.parent / (target + ".bin")
        with path.open("xb") as output:
            output.write(target.encode())
        return path

    def system_process(self, cmd, **kwargs):
        # 不启动程序。按实际进程次序把对应的原始记录交给采集器。
        target, case, name, polled = next(self.commands)
        self.assertEqual(Path(cmd[5] if polled else cmd[0]).stem, target)
        self.assertEqual(cmd[-1] if polled else cmd[1], case)
        self.assertTrue(kwargs["check"])
        scene = "s2" if case.startswith("physics") else "s4"
        path = systems.HERE / scene / "evidence/geometry-20261226" / name
        kwargs["stdout"].write(path.read_bytes())

    def collect(self, folder, programs):
        folder.mkdir()
        self.events.append(folder.name)
        if "player" in programs:
            self.players.append(programs["player"])
        (folder / "fixture").write_bytes(b"only a test")
        binaries = {k: digest(p) for k, p in programs.items() if k != "cli"}
        self.results[folder.name] = dict(adapter=self.adapter, observed_ns=[time.time_ns()], binaries=binaries)

    def streaming(self, exe, folder, *, batch):
        self.collect(folder, {"streaming": exe})
        self.results["s5"].update(batch=batch, failures=[])

    def result(self, folder):
        return self.results[folder.name]

    def manifest(self):
        return json.loads((self.root / "matrix.json").read_bytes())

    def save(self, data):
        (self.root / "matrix.json").write_text(json.dumps(data), encoding="utf8")

    def capture(self):
        with patch.object(matrix.capture_first, "check_fixture_size"):
            matrix.capture(self.root)

    def test_one_build_and_every_scene_rechecked(self):
        self.capture()
        self.assertEqual(self.events[:10], ["xgc_player", "static_city", "static_city_window", "xgc",
                                           "system_gpu", "script_city", "physics_yard", "crowd",
                                           "xgc_editor", "streaming"])
        self.assertEqual(len(self.players), 2)
        self.assertEqual(self.players[0], self.players[1])
        self.assertEqual(self.run.call_count, 35)
        self.assertEqual(matrix.verify(self.root)["scenes"], 6)
        with self.assertRaises(FileExistsError):
            self.capture()
        self.assertEqual(self.run.call_count, 35)
        for scene, key, value, message in (
                ("s1", "observed_ns", [1], "时刻"),
                ("s3", "binaries", self.results["s3"]["binaries"] | {"player": "0" * 64}, "程序"),
                ("s6", "adapter", self.adapter + "changed", "显卡"),
                ("s5", "batch", "invalid", "批号"),
                ("s5", "failures", ["headless"], "超预算")):
            with self.subTest(scene=scene, key=key), patch.dict(self.results[scene], {key: value}), \
                    self.assertRaisesRegex(ValueError, message):
                matrix.verify(self.root)

    def test_prebuilt_capture_never_builds_or_accepts_a_replaced_program(self):
        paths = series.build(matrix.PROGRAMS)
        pins = {key: digest(path) for key, path in paths.items()}
        with patch.object(matrix.capture_first, "check_fixture_size"), \
                patch.object(matrix, "build", side_effect=AssertionError("离线验收不能构建")):
            matrix.capture(self.root, supplied=(paths, pins))
            self.assertEqual(self.run.call_count, 35)
            self.assertEqual(matrix.verify(self.root, expected=pins)["scenes"], 6)
            with self.assertRaisesRegex(ValueError, "程序"):
                matrix.verify(self.root, expected=pins | {"cli": "a" * 64})
            paths["editor"].write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "程序"):
                matrix.capture(self.root.parent / "bad", supplied=(paths, pins))
            self.assertEqual(self.run.call_count, 35)

    def test_interrupted_batch_preserves_evidence_and_never_retries(self):
        error = subprocess.CalledProcessError(101, "streaming")
        with patch.object(streaming, "capture", side_effect=error) as start, \
                self.assertRaises(subprocess.CalledProcessError) as failed:
            self.capture()
        self.assertIs(failed.exception, error)
        start.assert_called_once()
        self.assertTrue((self.root / "s6/fixture").is_file())
        self.assertFalse((self.root / "matrix.json").exists())
        with self.assertRaises(FileNotFoundError):
            matrix.verify(self.root)

    def test_incomplete_streaming_source_stops_before_any_build(self):
        source = self.root.parent / "assets-2gib"
        source.mkdir()
        (source / "fixture-ready").touch()
        with patch.object(streaming.capture_first, "ROOT", self.root.parent), \
                self.assertRaisesRegex(ValueError, "夹具不完整"):
            matrix.capture(self.root)
        self.assertFalse(self.events)
        self.run.assert_not_called()

    def test_missing_repeated_and_overlapping_groups_or_processes(self):
        self.capture()
        for change in ("drop", "repeat", "overlap", "missing", "process", "binary"):
            data = self.manifest()
            groups = data["groups"]
            runs = groups[1]["processes"]
            if change == "drop":
                groups.pop()
            elif change == "repeat":
                groups[3] = groups[2]
            elif change == "overlap":
                groups[2]["start_ns"] = groups[1]["start_ns"]
            elif change == "missing":
                runs.pop()
            elif change == "process":
                runs[2]["start_ns"] = runs[1]["start_ns"]
            else:
                runs[3]["exe_sha256"] = runs[0]["exe_sha256"]
            self.save(data)
            with self.subTest(change=change), self.assertRaises(ValueError):
                matrix.verify(self.root)

    def test_even_rehashed_files_must_pass_the_original_budget(self):
        self.capture()
        data = self.manifest()
        group = data["groups"][1]
        row = group["processes"][-1]
        path = self.root / "s2-s4" / row["log"]
        memory = json.loads(path.read_bytes())
        memory["peak_working_set_bytes"] = systems.BUDGET["peak_bytes"]
        path.write_text(json.dumps(memory), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "文件清单") as failure:
            matrix.verify(self.root)
        for detail in (row["log"], row["log_sha256"], digest(path)):
            self.assertIn(detail, str(failure.exception))
        group["files"][row["log"]] = row["log_sha256"] = digest(path)
        self.save(data)
        with self.assertRaisesRegex(ValueError, "peak_bytes"):
            matrix.verify(self.root)

    def test_later_read_cannot_hide_a_sealed_over_budget_run(self):
        self.capture()
        data = self.manifest()
        group = data["groups"][1]
        row = group["processes"][-1]
        path = self.root / "s2-s4" / row["log"]
        original = path.read_bytes()
        failed = json.loads(original)
        failed["peak_working_set_bytes"] = systems.BUDGET["peak_bytes"]
        path.write_bytes(json.dumps(failed).encode())
        group["files"][row["log"]] = row["log_sha256"] = digest(path)
        self.save(data)

        # 复算开始前换回未超限的原件。只有封存的超限样本能代表本轮。
        review = systems.verify

        def replace_then_review(folder):
            path.write_bytes(original)
            return review(folder)

        with patch.object(systems, "verify", side_effect=replace_then_review), \
                self.assertRaisesRegex(ValueError, "peak_bytes"):
            matrix.verify(self.root)
        self.assertEqual(path.read_bytes(), original)
        with self.assertRaisesRegex(ValueError, "文件清单"):
            matrix.verify(self.root)

    def test_empty_extra_round_must_not_disappear_from_snapshot(self):
        self.capture()
        (self.root / "s5" / "extra-round").mkdir()
        with self.assertRaisesRegex(ValueError, "extra-round"):
            matrix.verify(self.root)

    def test_manifest_and_groups_reject_windows_reparse_points(self):
        self.capture()
        original = Path.lstat

        def reparse(path):
            info = original(path)
            if path == replaced:
                return SimpleNamespace(st_mode=info.st_mode, st_file_attributes=stat.FILE_ATTRIBUTE_REPARSE_POINT)
            return info

        for name in ("matrix.json", "s5", "s6/fixture"):
            replaced = self.root / name
            with self.subTest(name=name), patch.object(Path, "lstat", reparse), \
                    self.assertRaisesRegex(ValueError, "链接"):
                matrix.verify(self.root)

    def test_each_group_reads_the_bytes_matching_its_inventory_only_once(self):
        self.capture()
        opened = {}
        original = Path.open

        def observe(path, *args, **kwargs):
            if path.is_relative_to(self.root):
                key = path.relative_to(self.root).as_posix()
                opened[key] = opened.get(key, 0) + 1
            return original(path, *args, **kwargs)

        expected = {"matrix.json": 1}
        for group in self.manifest()["groups"]:
            expected.update({f"{group['name']}/{name}": 1 for name in group["files"]})
        with patch.object(Path, "open", observe):
            self.assertEqual(matrix.verify(self.root)["scenes"], 6)
        self.assertEqual(opened, expected)


class RecordedSnapshots(unittest.TestCase):
    def test_scene_evidence_still_uses_different_players_after_full_review(self):
        # 三组原件分别跑完画面、进程和预算复核，再证明它们不能合成同一批。
        with tempfile.TemporaryDirectory() as tmp, redirect_stdout(io.StringIO()):
            root = Path(tmp) / "s1"
            with zipfile.ZipFile(city.EVIDENCE) as archive:
                archive.extractall(root)
            static = matrix.review_snapshot(root, matrix.inventory(root), city.verify)
            people = matrix.review_snapshot(crowd.EVIDENCE, matrix.inventory(crowd.EVIDENCE), crowd.verify)
            ui = matrix.review_snapshot(editor.EVIDENCE, matrix.inventory(editor.EVIDENCE), editor.verify)
        self.assertEqual(static["adapter"], people["adapter"])
        self.assertEqual(people["adapter"], ui["adapter"])
        self.assertEqual(ui["covered_pixels"], 52493)
        player = static["binaries"]["player"]
        self.assertNotEqual(player, people["binaries"]["player"])
        with self.assertRaisesRegex(ValueError, "程序"):
            matrix.check_group({"name": "s3"}, people, {"binaries": people["binaries"] | {"player": player}})


if __name__ == "__main__":
    unittest.main()
