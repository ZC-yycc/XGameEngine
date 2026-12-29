"""交接时须在启动前拒绝内容有差异的副本，失败时不产生可交付目录。"""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import zipfile

import route


class Handoff(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        # TEMP 可能是 8.3 短路径。故障注入按路径匹配，必须与 route.main 的规范路径一致。
        self.root = Path(tmp.name).resolve() / "含空格 [交接]"
        self.root.mkdir()
        self.out = self.root / "验收"
        self.calls = []

    def run_route(self, change=None, during_replay=None):
        source = self.root / "工程"
        source.mkdir()
        (source / "project.xgc").write_bytes(b"project")
        rename = Path.rename

        def move(path, target):
            dest = rename(path, target)
            if target == self.out / "搬迁 客户端" and change:
                change(dest)
            return dest

        def execute(home, log, *cmd):
            if cmd[1] == "export-game":
                game = cmd[3]
                (game / "package").mkdir(parents=True)
                content = {"Dawnline.exe": b"first", "LICENSES.txt": b"notice", "package/a": b"scene"}
                for name, data in content.items():
                    (game / name).write_bytes(data)
                header = dict(package="a" * 64, game_id="1" * 32, entry=route.RIDGE, version="0.0.1",
                              files={name: {"size": len(data)} for name, data in content.items()})
                (game / "game.json").write_text(json.dumps(header), encoding="ascii")
            if cmd[1] == "--verify":
                self.calls.append(cmd[0].read_bytes())
                return "verified " + "a" * 64

        def replay(player, package, work, *args):
            if work == self.out / "package" and during_replay:
                during_replay()
            (work / "full").mkdir(parents=True)
            (work / "full/trace.txt").write_bytes(b"trace")
            return {"full": {"end": "ok"}}

        argv = ["route", str(self.root / "bin"), str(self.out)]
        with patch.object(route, "PROJECT", source), patch.object(route, "execute", execute), \
                patch.object(route, "replay", replay), patch.object(route, "verify_font"), \
                patch.object(Path, "rename", move), patch.object(sys, "argv", argv), \
                patch.object(route, "print", create=True):
            route.main()

    def test_same_size_damage_must_stop_before_launch(self):
        with self.assertRaises(RuntimeError):
            self.run_route(lambda game: (game / "Dawnline.exe").write_bytes(b"First"))
        self.assertEqual(self.calls, [], "同长度的损坏副本已被交给启动程序")
        self.assertFalse((self.out / "交接").exists())
        self.assertFalse((self.out / "results.json").exists())

    def test_lock_in_game_is_an_extra_file(self):
        with self.assertRaises(RuntimeError):
            self.run_route(lambda game: (game / "package/.xgc-project.lock").touch())
        self.assertEqual(self.calls, [])
        self.assertFalse((self.out / "交接").exists())

    def test_changed_zip_during_replay_is_not_delivered(self):
        packet = self.out / "待验/Dawnline-Windows.zip"
        with self.assertRaisesRegex(RuntimeError, "压缩包变化"):
            self.run_route(during_replay=lambda: packet.write_bytes(b"broken"))
        self.assertEqual(self.calls, [b"first"])
        self.assertFalse((self.out / "交接").exists())
        self.assertFalse((self.out / "results.json").exists())

    def test_archive_is_the_tested_game(self):
        self.run_route()
        self.assertEqual(self.calls, [b"first"])
        game = self.out / "搬迁 客户端"
        packet = self.out / "交接/Dawnline-Windows.zip"
        summary = json.loads((self.out / "results.json").read_bytes())
        self.assertTrue(packet.is_file())
        self.assertEqual(summary["zip_path"], packet.relative_to(self.out).as_posix())
        self.assertEqual(summary["zip_sha256"], hashlib.sha256(packet.read_bytes()).hexdigest())
        self.assertEqual(packet.with_suffix(".zip.sha256").read_text(encoding="ascii").split(),
                         [summary["zip_sha256"], packet.name])
        with zipfile.ZipFile(packet) as archive:
            expected = {"Dawnline-Windows/" + name.as_posix(): value for name, value in route.files(game).items()}
            self.assertCountEqual(archive.namelist(), expected.keys())
            for name in expected:
                self.assertEqual(hashlib.sha256(archive.read(name)).hexdigest(), expected[name])


@unittest.skipUnless(sys.platform == "win32", "目标机使用 Windows PowerShell 5.1")
class TargetCheck(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve() / "复验 [A] 人员"
        self.root.mkdir()
        self.zip = self.root / "游戏.zip"
        self.game = self.root / "Dawnline-Windows"
        with zipfile.ZipFile(self.zip, "x") as packet:
            packet.writestr("Dawnline-Windows/Dawnline.exe", b"not executable")
            packet.writestr("Dawnline-Windows/game.json", b"{}")
            packet.writestr("Dawnline-Windows/LICENSES.txt", b"notice")
            packet.writestr("Dawnline-Windows/package/cook.json", b"{}")
            packet.writestr("Dawnline-Windows/package/分区 1/a", b"track")
            packet.extractall(self.root)
        self.digest = hashlib.sha256(self.zip.read_bytes()).hexdigest()

    def check(self, success, expected, digest=None):
        script = Path(__file__).with_name("verify-install.ps1").resolve()
        shell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
        result = subprocess.run(
            [shell, "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", script,
             "-Archive", self.zip, "-Sha256", digest or self.digest, "-Install", self.game],
            cwd=self.root, capture_output=True, timeout=30)
        log = result.stdout + result.stderr
        self.assertEqual(result.returncode == 0, success, log)
        self.assertIn(expected, log)

    def test_exact_install_and_independent_digest(self):
        before = route.files(self.root)
        self.check(True, b"OK")
        self.check(False, b"SHA-256", "0" * 64)
        self.assertEqual(route.files(self.root), before)

    def test_reject_changed_missing_and_extra(self):
        exe = self.game / "Dawnline.exe"
        exe.write_bytes(b"Not executable")
        self.check(False, b"Dawnline.exe")
        exe.unlink()
        self.check(False, b"Dawnline.exe")
        exe.write_bytes(b"not executable")
        (self.game / "package/extra").touch()
        self.check(False, b"extra")


if __name__ == "__main__":
    unittest.main()
