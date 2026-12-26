"""采样器不能因一个进程退出而丢掉另一档的记录，也不能跳过坏样本放行。"""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import cold


class ColdCapture(unittest.TestCase):
    def test_failed_process_and_mismatch_still_fail_the_complete_batch(self):
        success = "\ntest result: ok. 1 passed; 0 failed\n"
        seen = []

        def sample(log, command, **env):
            seen.append(log.name)
            if len(seen) == 1:
                log.write_text("测试进程提前退出", encoding="utf8")
                raise subprocess.CalledProcessError(101, command)
            row = {"world": "changed" if len(seen) == 2 else "same", "rgba8": "image", "ms": {}}
            log.write_text("S1_COLD " + json.dumps(row) + success, encoding="utf8")

        with tempfile.TemporaryDirectory() as root:
            fixtures = Path(root)
            out = fixtures / "capture"
            for count in (50000, 200000):
                project = {"root": root, "world": "same", "rgba8": "image"}
                (fixtures / f"prepare-{count}.log").write_text(
                    "S1_PROJECT " + json.dumps(project) + success, encoding="utf8")
            with patch.object(cold, "run", sample), patch.object(cold, "inputs", return_value={}):
                with self.assertRaisesRegex(ValueError, "native-50000-1.log.*pack-50000-1.log"):
                    cold.capture(out, Path("test"), fixtures, 1)
            self.assertEqual(seen, ["native-50000-1.log", "pack-50000-1.log",
                                    "native-200000-1.log", "pack-200000-1.log"])
            self.assertTrue((out / "inputs.json").exists())
            with self.assertRaisesRegex(ValueError, "failures.json"):
                cold.verify(out, 1)


if __name__ == "__main__":
    unittest.main()
