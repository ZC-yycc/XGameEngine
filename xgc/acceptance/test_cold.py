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


class CrowdCapture(unittest.TestCase):
    def test_zero_tests_is_never_a_receipt(self):
        with tempfile.TemporaryDirectory() as root:
            log = Path(root) / "empty.log"
            log.write_text("S3_COLD {}\\ntest result: ok. 0 passed; 0 failed", encoding="utf8")
            with self.assertRaisesRegex(ValueError, "唯一成功记录"):
                cold.record(log, "S3_COLD ")

    def test_source_scale_and_packaged_assets_must_match(self):
        source = {"instances": 500, "joints": 200, "animations": 2000, "asset_bytes": 271428}
        files = {}
        for kind, scene, manifest in (("native", "Scenes/crowd.json", "project.xgc"),
                                      ("pack", "Worlds/Scenes/crowd.xgcb", "cook.json")):
            for name, size in ((scene, 2), (manifest, 4), ("Models/crowd.gltf", 71428),
                               ("Models/crowd.bin", 200000)):
                files[f"{kind}/500/{name}"] = {"bytes": size, "sha256": "a" * 64}
        with tempfile.TemporaryDirectory() as root:
            out = Path(root)
            path = out / "inputs.json"
            path.write_text(json.dumps(files), encoding="utf8")
            cold.verify_crowd_inputs(out, source)
            with self.assertRaisesRegex(ValueError, "骨骼或动画规模"):
                cold.verify_crowd_inputs(out, dict(source, joints=199))
            files["pack/500/Models/crowd.bin"]["sha256"] = "b" * 64
            path.write_text(json.dumps(files), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "打包改变"):
                cold.verify_crowd_inputs(out, source)


if __name__ == "__main__":
    unittest.main()
