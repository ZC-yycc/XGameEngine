"""采样器不能因一个进程退出而丢掉另一档的记录，也不能跳过坏样本放行。"""

import hashlib
import json
import statistics
import shutil
import zipfile
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import cold
import paired_images
import program_image
from s1 import window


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
    def test_repeated_round_cannot_replace_an_independent_load(self):
        with tempfile.TemporaryDirectory() as root:
            out = Path(root) / "batch"
            shutil.copytree(cold.HERE / "s3/evidence/shared-load-20261226", out)
            shutil.copyfile(out / "native-500-1.log", out / "native-500-5.log")
            with self.assertRaisesRegex(ValueError, "重复"):
                cold.verify(out, 5, cold.CROWD_ORDER)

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
                    cold.verify(out, 5, reference=window.VISIBILITY)
                cold.verify(pairs / "s3" / side, 5, cold.CROWD_ORDER)
            self.assertEqual((root / "s1-confirm/inputs.json").read_bytes(),
                             (pairs / "s1/head/inputs.json").read_bytes())
            cold.verify(root / "s1-confirm", 5, reference=window.VISIBILITY)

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


class ProgramImageTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.image = Path(tmp.name) / "probe.bin"
        self.issue = Path(tmp.name) / "image-check.json"

    def test_partial_and_aligned_reads_hold_file_until_exit(self):
        for length in (1, 512, 4096, 1048576, 1048579):
            with self.subTest(length=length):
                raw = b"a" * (length - 1) + b"b"
                self.image.write_bytes(raw)
                with program_image.checked_image(self.image, hashlib.sha256(raw).hexdigest(), self.issue):
                    with self.assertRaises(PermissionError):
                        self.image.write_bytes(b"changed")
                self.assertEqual(self.image.read_bytes(), raw)
        self.assertFalse(self.issue.exists())

    def test_locked_program_can_start(self):
        exe = Path(sys.executable)
        with program_image.checked_image(exe, program_image.digest(exe), self.issue):
            subprocess.run([exe, "-I", "-S", "-B", "-c", "pass"], check=True, timeout=15)
        self.assertFalse(self.issue.exists())

    def test_direct_read_failure_preserves_first_observation_and_stops(self):
        self.image.write_bytes(b"cached")
        expected = program_image.digest(self.image)
        error = OSError("无法无缓冲读取")
        with patch.object(program_image, "_locked_digest", side_effect=error), \
                self.assertRaises(OSError) as failed:
            with program_image.checked_image(self.image, expected, self.issue):
                self.fail("无缓冲读取失败后仍然启动")
        self.assertIs(failed.exception, error)
        row = json.loads(self.issue.read_bytes())
        self.assertEqual(row["before"], expected)
        self.assertNotIn("unbuffered", row)
        self.assertEqual(row["stage"], "launch")

    def test_transient_difference_cannot_be_cleared_by_rereading(self):
        self.image.write_bytes(b"correct")
        expected = program_image.digest(self.image)
        for stage in ("before", "after", "exit"):
            issue = self.issue.with_name(stage + ".json")
            values = ["0" * 64 if name == stage else expected for name in ("before", "after", "exit")]
            with self.subTest(stage=stage), patch.object(program_image, "digest", side_effect=values), \
                    self.assertRaisesRegex(ValueError, "程序"):
                with program_image.checked_image(self.image, expected, issue):
                    self.assertEqual(stage, "exit")
            row = json.loads(issue.read_bytes())
            self.assertEqual(row[stage], "0" * 64)
            self.assertEqual(row["unbuffered"], expected)
            self.assertEqual(row["stage"], "exit" if stage == "exit" else "launch")

    def test_original_process_failure_survives_a_second_error(self):
        self.image.write_bytes(b"correct")
        expected = program_image.digest(self.image)
        failure = subprocess.CalledProcessError(101, "test")
        with patch.object(program_image, "digest", side_effect=[expected, expected, "0" * 64]), \
                self.assertRaises(subprocess.CalledProcessError) as error:
            with program_image.checked_image(self.image, expected, self.issue):
                raise failure
        self.assertIs(error.exception, failure)
        self.assertIn("程序", failure.__notes__[0])
        self.assertEqual(json.loads(self.issue.read_bytes())["stage"], "exit")


class InstancedPipelines(unittest.TestCase):
    def test_matching_cached_digest_cannot_authorize_a_damaged_image(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "player"
            source.write_bytes(b"player")
            expected = paired_images.digest(source)

            def damaged_copy(_, image):
                image.write_bytes(b"Player")

            with patch.object(shutil, "copyfile", damaged_copy), \
                    patch.object(paired_images, "digest", return_value=expected), \
                    patch.object(program_image, "digest", return_value=expected), \
                    patch.object(cold, "sample", side_effect=AssertionError("执行了错误副本")) as sample, \
                    self.assertRaisesRegex(ValueError, "程序"):
                paired_images.capture(root / "out", root, None, source)
            sample.assert_not_called()
            row = json.loads((root / "out/head/first/image-check.json").read_bytes())
            self.assertEqual(row["before"], expected)
            self.assertEqual(row["unbuffered"], hashlib.sha256(b"Player").hexdigest())
            self.assertFalse((root / "out/pairs.json").exists())

    def test_wrong_world_digest_invalidates_even_twenty_fast_frames(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "load"
            shutil.copytree(cold.HERE / "s1/evidence/shared-load-20261226", out)
            path = out / "inputs.json"
            files = json.loads(path.read_bytes())
            files["200000/Scenes/city.json"]["sha256"] = "0" * 64
            path.write_text(json.dumps(files), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "静态城输入"):
                cold.verify(out, 5, reference=window.VISIBILITY)

    def test_paired_capture_finishes_after_failure_and_rejects_an_adapter_change(self):
        seen = []

        def sample(log, image, *_):
            seen.append(image.name)
            if len(seen) == 1:
                raise subprocess.CalledProcessError(101, [image])
            return {"adapter": "other" if len(seen) == 3 else "gpu", "ms": {"to_first_frame": 1}}

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            out = root / "out"
            base, head = root / "base", root / "head"
            base.write_bytes(b"base")
            head.write_bytes(b"head")
            with patch.object(cold, "sample", sample), patch.object(cold, "inputs", return_value={}), \
                    patch("builtins.print"):
                with self.assertRaisesRegex(ValueError, "采集失败"):
                    paired_images.capture(out, root, base, head)
            self.assertEqual(len(seen), 80)
            self.assertEqual(seen[::2], seen[1::2])
            self.assertEqual(len(set(seen)), 40)
            failed = json.loads((out / "failures.json").read_bytes())
            self.assertEqual(set(failed), {"base/first/native-50000-1.log", "head/first/native-50000-1.log"})

    def check_paired_images(self, archive, missed_counts):
        root = zipfile.Path(archive)
        pairs = root / "pairs"
        self.assertFalse((pairs / "failures.json").exists())
        metadata = json.loads((pairs / "pairs.json").read_bytes())
        self.assertNotEqual(metadata["sha256"]["base"], metadata["sha256"]["head"])
        with zipfile.ZipFile(PackageDigest.evidence / "frames.zip") as previous:
            self.assertEqual(metadata["inputs"], json.loads(previous.read("s1-confirm/inputs.json")))
        self.assertEqual(metadata["inputs"], json.loads((root / "s1/inputs.json").read_bytes()))
        expected = []
        for i in range(5):
            step = -1 if i % 2 else 1
            for count, cooked in cold.ORDER[::step]:
                for side in ("base", "head")[::step]:
                    expected.append((cold.filename(i, count, cooked), side))
        runs = metadata["runs"]
        self.assertEqual([(run["log"], run["side"]) for run in runs], expected)
        self.assertEqual(len({run["image"].lower() for run in runs}), len(expected))
        adapters = set()
        for name, side in expected:
            for phase in ("first", "repeat"):
                row = cold.record(pairs / side / phase / name, "S1_COLD ")
                adapters.add(row["adapter"])
                passed = row["ms"]["to_first_frame"] <= cold.BUDGET
                # 旧收据保留每一份负样本，不允许用同名第二次进程覆盖首次超限。
                self.assertEqual(passed, phase == "repeat" or row["instances"] not in missed_counts[side])
        self.assertEqual(len(adapters), 1)
        for side, counts in missed_counts.items():
            if counts:
                with self.assertRaisesRegex(SystemExit, f"超过 .* 的记录有 {10 * len(counts)} 份"):
                    cold.verify(pairs / side / "first", 5, city_inputs=metadata["inputs"], reference=window.VISIBILITY)
            else:
                cold.verify(pairs / side / "first", 5, city_inputs=metadata["inputs"], reference=window.VISIBILITY)
            cold.verify(pairs / side / "repeat", 5, city_inputs=metadata["inputs"], reference=window.VISIBILITY)
        cold.verify(root / "s1", 5, reference=window.VISIBILITY)
        cold.verify(root / "s3", 5, cold.CROWD_ORDER)
        return metadata

    def test_new_image_and_same_image_are_separate_batches(self):
        with zipfile.ZipFile(cold.HERE / "s1/evidence/variants-20261227.zip") as archive:
            self.check_paired_images(archive, {"base": {50000, 200000}, "head": {200000}})

    def test_first_view_reuses_previous_binary_and_all_inputs(self):
        with zipfile.ZipFile(cold.HERE / "s1/evidence/first-view-20261227.zip") as archive:
            metadata = self.check_paired_images(archive, {"base": {200000}, "head": set()})
            with zipfile.ZipFile(cold.HERE / "s1/evidence/variants-20261227.zip") as previous:
                baseline = json.loads(previous.read("pairs/pairs.json"))
            self.assertEqual(metadata["sha256"]["base"], baseline["sha256"]["head"])
            self.assertEqual(metadata["inputs"], baseline["inputs"])
            self.assertTrue({item["image"] for item in metadata["runs"]}.isdisjoint(
                item["image"] for item in baseline["runs"]))
            # 首次创建的成本必须真实下降。仅比较总时间会混入磁盘与建世界的波动。
            for count, cooked in cold.ORDER:
                for i in range(5):
                    name = cold.filename(i, count, cooked)
                    records = [cold.record(zipfile.Path(archive) / "pairs" / side / "first" / name,
                                           "S1_COLD ") for side in ("base", "head")]
                    self.assertLess(records[1]["ms"]["render"], records[0]["ms"]["render"])


if __name__ == "__main__":
    unittest.main()
