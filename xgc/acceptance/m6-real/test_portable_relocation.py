"""搬迁回执必须覆盖两次启动，不能只证明源包能通过验签。"""

import contextlib
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import portable_relocation as relocation


class SignedRelocation(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        package = root / "package"
        package.mkdir()
        (package / "asset").write_bytes(b"asset")
        self.sig = root / "source.sig"
        self.sig.write_bytes(bytes(range(64)))
        self.dest = root / "out"
        self.receipt = self.dest / "portable-relocation.json"
        self.public = "12" * 32
        self.args = [
            "portable_relocation.py", "--player", __file__, "--input", __file__,
            "--package", str(package), "--out", str(self.dest),
            "--publisher", self.public, str(self.sig),
        ]

    def exercise(self, summary="hash=abc", trace=b"frame\n"):
        commands = []

        def replay(command, **kwargs):
            output = Path(command[5])
            output.mkdir()
            first = not commands
            commands.append(command)
            (output / "trace.txt").write_bytes(b"frame\n" if first else trace)
            return subprocess.CompletedProcess(command, 0, "hash=abc" if first else summary, "")

        with (
            patch("sys.argv", self.args),
            patch.object(relocation.subprocess, "run", side_effect=replay),
            patch.object(relocation, "environment_summary", return_value={}),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            relocation.main()
        return commands

    def test_same_external_pin_and_separate_signatures(self):
        first, second = self.exercise()
        copy = self.dest / "relocated.sig"
        self.assertEqual(first[-3:], ["--publisher", self.public, str(self.sig.resolve())])
        self.assertEqual(second[-3:], ["--publisher", self.public, str(copy.resolve())])
        self.assertEqual(copy.read_bytes(), self.sig.read_bytes())
        receipt = json.loads(self.receipt.read_text(encoding="utf-8"))
        self.assertEqual(receipt["publisher_public_key"], self.public)
        self.assertEqual(receipt["signature_sha256"], relocation.sha256_file(self.sig))
        self.assertFalse(receipt["cross_machine_gate_closed"])
        self.assertTrue(receipt["second_machine_required"])

    def test_different_summary_blocks_receipt(self):
        with self.assertRaisesRegex(SystemExit, "摘要"):
            self.exercise(summary="hash=other")
        self.assertFalse(self.receipt.exists())

    def test_different_line_endings_block_receipt(self):
        with self.assertRaisesRegex(SystemExit, "trace"):
            self.exercise(trace=b"frame\r\n")
        self.assertFalse(self.receipt.exists())


if __name__ == "__main__":
    unittest.main()
