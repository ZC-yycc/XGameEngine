"""只修改现有回执里的单项，防止不完整或错配的对照被当成通过。"""

import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from lod import RECEIPT, capture, verify


class LodEvidence(unittest.TestCase):
    def setUp(self):
        self.runs = json.loads(RECEIPT.read_text(encoding="utf8"))

    def test_missing_pair(self):
        self.assertRaises(AssertionError, verify, self.runs[:-2])

    def test_executable_is_pinned_before_first_asset_copy(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            programs = {name: root / name for name in ("base", "head")}
            for name, exe in programs.items():
                exe.write_bytes(name.encode())

            def run(cmd, **_):
                if cmd[0] != "robocopy.exe":
                    self.fail("启动了与本批基线不符的程序")
                programs["base"].write_bytes(b"Base")
                return subprocess.CompletedProcess(cmd, 1, b"")

            with patch.object(subprocess, "run", run), self.assertRaisesRegex(ValueError, "程序"):
                capture(root / "out", programs)

    def test_same_inputs(self):
        self.runs[1]["files"] = self.runs[0]["files"]
        self.assertRaises(AssertionError, verify, self.runs)

    def test_wrong_fixture(self):
        self.runs[2]["files"][0][2] = "1" * 64
        self.assertRaises(AssertionError, verify, self.runs)

    def test_replayed_measurement(self):
        self.runs[2]["log"] = self.runs[1]["log"]
        self.assertRaises(AssertionError, verify, self.runs)

    def test_missing_level(self):
        log = self.runs[1]["log"]
        i = next(n for n, row in enumerate(log) if row.startswith("LOD zone=0 "))
        log[i] = log[i].replace("far_ready=true", "far_ready=false")
        self.assertRaises(AssertionError, verify, self.runs)

    def test_swapped_colors(self):
        log = self.runs[0]["log"]
        i = next(n for n, row in enumerate(log) if row.startswith("LOD zone=1 "))
        a, b = log[i].split()[-2:]
        log[i] = log[i].replace(a + " " + b, f"far_rgba={b[-8:]} near_rgba={a[-8:]}")
        self.assertRaises(AssertionError, verify, self.runs)

    def test_hidden_wait(self):
        log = self.runs[0]["log"]
        i = next(n for n, row in enumerate(log) if row.startswith("LOD meshes="))
        log[i] = "LOD meshes=24 colors=24 wall_ns=1000"
        self.assertRaises(AssertionError, verify, self.runs)


if __name__ == "__main__":
    unittest.main()
