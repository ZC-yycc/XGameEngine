"""采样器不能因一个进程退出而丢掉另一档的记录，也不能跳过坏样本放行。"""

import hashlib
import json
import statistics
import zipfile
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


class PackageDigest(unittest.TestCase):
    """测量旧包与新包时，不能拿后一次正常启动替换首轮超限样本。"""

    evidence = cold.HERE / "s5/cooked-digest"

    def test_same_inputs_and_first_frame_outliers(self):
        with zipfile.ZipFile(self.evidence / "frames.zip") as archive:
            root = zipfile.Path(archive)
            pairs = root / "paired"
            payload = json.loads((pairs / "inputs.json").read_bytes())["payload_files"]
            for scene, counts in (("s1", [50000, 200000]), ("s3", [500])):
                before = json.loads((pairs / scene / "base/inputs.json").read_bytes())
                after = json.loads((pairs / scene / "head/inputs.json").read_bytes())
                frozen = cold.HERE / scene / "evidence/shared-load-20261226/inputs.json"
                self.assertEqual(before, json.loads(frozen.read_bytes()))
                self.assertEqual(set(before), set(after))
                changed = {key for key in before if before[key] != after[key]}
                self.assertEqual(changed, {"50000/cook.json", "200000/cook.json"}
                                 if scene == "s1" else {"pack/500/cook.json"})
                for count in counts:
                    key = f"{count}/cook.json" if scene == "s1" else "pack/500/cook.json"
                    for side, version, files in (("base", 3, before), ("head", 4, after)):
                        raw = (root / "manifests" / side / f"{count}.json").read_bytes()
                        self.assertEqual(hashlib.sha256(raw).hexdigest(), files[key]["sha256"])
                        manifest = json.loads(raw)
                        self.assertEqual(manifest["version"], version)
                        self.assertCountEqual((entry["path"] for entry in manifest["files"]),
                                              payload[str(count)])
            for side in ("base", "head"):
                out = pairs / "s1" / side
                # 5 万原生第一轮是两侧各自唯一的负样本。原验收器仍须判整组失败。
                first = cold.record(out / "native-50000-1.log", "S1_COLD ")
                self.assertGreater(first["ms"]["to_first_frame"], cold.BUDGET)
                with self.assertRaisesRegex(SystemExit, "超过 .* 的记录有 1 份"):
                    cold.verify(out, 5)
                cold.verify(pairs / "s3" / side, 5, cold.CROWD_ORDER)
            self.assertEqual((root / "s1-confirm/inputs.json").read_bytes(),
                             (pairs / "s1/head/inputs.json").read_bytes())
            cold.verify(root / "s1-confirm", 5)

    def test_five_paired_reload_samples(self):
        data = json.loads((self.evidence / "reload.json").read_bytes())
        reference = json.loads((self.evidence.parent / "cooked-read.json").read_bytes())
        self.assertEqual(data["exe_sha256"]["base"], reference["exe_sha256"]["head"])
        self.assertNotEqual(data["exe_sha256"]["base"], data["exe_sha256"]["head"])
        self.assertEqual(len(data["pairs_ns"]), 5)
        for i, pair in enumerate(data["pairs_ns"]):
            self.assertEqual(list(pair), ["head", "base"] if i % 2 else ["base", "head"])
            for times in pair.values():
                self.assertEqual(len(times), 11)
                self.assertTrue(all(type(t) is int and t > 0 for t in times))
            self.assertLess(statistics.median(pair["head"]), statistics.median(pair["base"]))


if __name__ == "__main__":
    unittest.main()
