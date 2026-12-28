"""模拟冻结的旧编辑器，验证回滚报告和实际游戏终态。"""

from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from frozen_player import replay


FIXTURES = Path(__file__).resolve().parents[1] / "real-project"


def completed_scene():
    # 从真实灯塔场景生成完成态，避免模拟的缩写格式掩盖 RON 字段层级错误。
    raw = (FIXTURES / "LanternHarbor/Scenes/lighthouse.ron").read_text(encoding="utf-8")
    scene = re.sub(
        r'^        \(\n            id: \(\d+\),\n            name: "(?:Lantern\.[AB]|LampShade)",'
        r'.*?^        \),\n', "", raw, flags=re.M | re.S,
    )
    return scene.replace("Lanterns 0/2  Beacon dark", "Lanterns 2/2  Beacon lit").replace(
        "WASD to sail. Gather 2 lanterns, then return to the pier and press E.",
        "Voyage complete. The harbor is safe tonight.",
    ).encode()


class FrozenPlayer(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.package = self.root / "Lantern Harbor"
        self.package.mkdir()
        self.editor = self.root / "editor.exe"
        self.editor.touch()
        self.voyage = FIXTURES / "inputs/voyage-895.input"
        self.scene = completed_scene()
        self.report = {
            "ok": True, "project": "LanternHarbor", "root": str(self.package),
            "scene": "Scenes/harbor.ron", "scene_name": "Lantern Harbor",
            "scene_current": "Scenes/lighthouse.ron", "scene_loads": 1, "entities": 19,
            "frames": 895, "fixed_steps": 895, "input_events": 26,
            "non_finite_transforms": 0, "error_samples": [],
            "logs": {"info": 9, "warn": 0, "error": 0},
            "audio": {"failed_clips": 0}, "run_ms": 25.0,
        }
        self.exit_code = 0
        mock = patch("subprocess.run", side_effect=self.process)
        self.run_mock = mock.start()
        self.addCleanup(mock.stop)

    def process(self, command, *, cwd, stdout, stderr, **kwargs):
        args = list(map(str, command))
        self.assertEqual(Path(cwd), self.output)
        self.assertEqual(args[:4], [str(self.editor), "--headless", "--frames", "895"])
        self.assertEqual(args[4:-1:2], ["--input-script", "--report", "--dump-scene"])
        self.assertEqual(args[-1], str(self.package))
        script, report, dump = map(Path, args[5:-1:2])
        for path in (script, report, dump):
            self.assertEqual(path.parent, self.output)
        events = json.loads(script.read_bytes())
        self.assertEqual(len(events), 26)
        self.assertEqual(events[:3], [
            {"frame": 1, "key": "KeyD", "pressed": True},
            {"frame": 121, "key": "KeyD", "pressed": False},
            {"frame": 121, "key": "KeyW", "pressed": True},
        ])
        self.assertEqual(events[-1], {"frame": 876, "key": "KeyE", "pressed": False})
        data = json.dumps({"scene_dump": str(dump), **self.report}).encode() + b"\n"
        report.write_bytes(data)
        dump.write_bytes(self.scene)
        stdout.write(data)
        stderr.write(b"diagnostic\n")
        return subprocess.CompletedProcess(command, self.exit_code)

    def exercise(self, name):
        self.output = self.root / name
        return replay(self.editor, self.package, self.voyage, self.output)

    def test_stable_receipt_and_raw_evidence(self):
        before = self.exercise("before")
        self.report.update(run_ms=92.5, setup_ms=10, frame_us={"p99": 999})
        self.assertEqual(before, self.exercise("after"))
        self.assertNotIn(str(self.root), str(before))
        for field in ("frames", "input_events", "fixed_steps", "scene_current"):
            self.assertEqual(before[field], self.report[field])
        self.assertEqual(before["dump_sha256"], sha256(self.scene).hexdigest())
        self.assertEqual((self.output / "scene.ron").read_bytes(), self.scene)
        self.assertEqual((self.output / "stdout.txt").read_bytes(),
                         (self.output / "report.json").read_bytes())
        self.assertEqual((self.output / "stderr.txt").read_bytes(), b"diagnostic\n")

    def test_incomplete_empty_or_failed_replay(self):
        cases = [
            {"frames": 894}, {"fixed_steps": 894}, {"input_events": 0},
            {"scene_current": "Scenes/harbor.ron"}, {"scene_loads": 0}, {"scene_loads": True},
            {"project": "Another"}, {"root": str(self.root)}, {"entities": 0}, {"entities": 20},
            {"ok": False}, {"non_finite_transforms": 1}, {"error_samples": ["Lua"]},
            {"logs": {"info": 9, "warn": 0, "error": 1}}, {"audio": {"failed_clips": 1}},
        ]
        for n, changes in enumerate(cases):
            with self.subTest(changes=changes), patch.dict(self.report, changes):
                with self.assertRaises(RuntimeError):
                    self.exercise(f"invalid-{n}")
        self.exit_code = 2
        with self.assertRaises(RuntimeError):
            self.exercise("failure")
        self.assertTrue((self.output / "stderr.txt").is_file())

    def test_lighthouse_must_be_lit(self):
        for n, scene in enumerate([
            b"", b"Lanterns 2/2  Beacon lit\nVoyage complete. The harbor is safe tonight.",
            self.scene.replace(b"Beacon lit", b"Beacon dark"),
            self.scene.replace(b"Voyage complete.", b"Press E."),
            self.scene.replace(b'"Roof"', b'"LampShade"'),
            self.scene.replace(b'"Buoy"', b'"Lantern.A"'),
        ]):
            self.scene = scene
            with self.subTest(n=n), self.assertRaises(RuntimeError):
                self.exercise(f"dark-{n}")

    def test_invalid_input_or_reused_output_never_launches(self):
        with self.assertRaises(FileExistsError):
            self.exercise("Lantern Harbor")
        with self.assertRaises(ValueError):
            replay(self.editor, self.package, self.voyage, Path("relative"))
        valid = self.voyage.read_text(encoding="utf-8")
        self.voyage = self.root / "voyage.input"
        for n, data in enumerate(["frames 895\n", valid.replace("1 D down", "0 D down"),
                                  valid.replace("875 E down", "875 A down")]):
            self.voyage.write_text(data, encoding="utf-8")
            with self.assertRaises(ValueError):
                self.exercise(f"bad-input-{n}")
        self.run_mock.assert_not_called()


if __name__ == "__main__":
    unittest.main()
