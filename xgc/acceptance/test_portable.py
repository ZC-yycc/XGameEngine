"""搬迁的是同一套验收程序。探测成功、夹具生成成功均不能当作采集成功。"""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import matrix
import portable


class PortableTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="M5 offline ")
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        self.kit = self.root / "kit"
        paths = {}
        for role in matrix.PROGRAMS:
            paths[role] = self.root / f"{role}.exe"
            paths[role].write_bytes(role.encode())
        self.archive = self.root / "kit.zip"
        self.sha = portable.write_kit(self.archive, paths, "a" * 40, "rustc 1.95.0")
        with zipfile.ZipFile(self.archive) as z:
            z.extractall(self.kit)
        self.work = self.root / "测量 1"

    def test_extracted_scripts_have_all_imports_and_references(self):
        self.assertEqual(hashlib.sha256(self.archive.read_bytes()).hexdigest(), self.sha)
        manual = (self.kit / "README.md").read_text(encoding="utf8")
        for flag in ("--prepare", "--capture", "--verify"):
            self.assertIn("acceptance/portable.py " + flag, manual)
        # 新解释器没有仓库路径。只检验包内依赖和参考，绝不执行这些占位程序。
        probe = r"""
import sys
from pathlib import Path
sys.path.insert(0, str(Path('acceptance').resolve()))
import portable, matrix, json
from first import HERE, verify
for mode in ('window', 'headless'):
    verify(HERE / 'rounds-release' / f'new-{mode}-r1.summary.json', None)
for path in ('s1/evidence/s1-visibility-20261226.json','s1/evidence/shared-load-20261226/inputs.json',
             's3/evidence/shared-load-20261226/inputs.json'):
    assert json.loads((HERE.parent / path).read_bytes())
assert (HERE.parent / 'measure-memory.ps1').stat().st_size
paths, pins, meta = portable.inventory(Path.cwd())
assert set(paths) == set(matrix.PROGRAMS) == set(pins)
assert len(paths) == 10 and meta['commit'] == 'a' * 40
"""
        subprocess.run([sys.executable, "-I", "-B", "-X", "utf8", "-c", probe],
                       cwd=self.kit, check=True, stdout=subprocess.PIPE)

    def test_rejects_changed_binary_script_reference_or_unlisted_entry(self):
        for name in ("bin/streaming.exe", "acceptance/city.py", "acceptance/s5/verify-gpu.py",
                     "acceptance/s1/evidence/shared-load-20261226/inputs.json", "unknown"):
            with self.subTest(name=name):
                path = self.kit / name
                original = path.read_bytes() if path.exists() else None
                path.write_bytes(b"changed")
                with self.assertRaises(ValueError):
                    portable.inventory(self.kit)
                if original is None:
                    path.unlink()
                else:
                    path.write_bytes(original)

    def test_empty_test_listing_cannot_pass_a_probe(self):
        with patch.object(subprocess, "check_output", return_value="0 tests, 0 benchmarks\n"), \
                self.assertRaisesRegex(ValueError, "streaming"):
            portable.probe(self.kit / "bin/streaming.exe", ["streaming"])

    def test_cpu_probes_confirm_the_real_workload_without_gpu_or_timing_receipts(self):
        paths, _, _ = portable.inventory(self.kit)
        fixture = Path(__file__).resolve().parent
        cases = []

        def run(cmd, **kwargs):
            exe, case = cmd[:2]
            self.assertEqual(kwargs["env"]["XGC_S2_SAMPLES"], "24")
            self.assertIn(case, matrix.systems.CASES[exe.stem])
            self.assertIn("--ignored", cmd)
            cases.append(case)
            folder = "s2" if case.startswith("physics") else "s4"
            raw = (fixture / folder / "evidence/geometry-20261226" / f"{case}-1.log").read_bytes()
            if len(cases) > 3:
                raw = raw.replace(b"entities=10000", b"entities=0")
            kwargs["stdout"].write(raw)

        with patch.object(subprocess, "run", side_effect=run):
            portable.check_cpu(self.root, paths)
            self.assertEqual(sorted(cases), ["physics_yard_mid", "physics_yard_mid_systems", "script_city_batch_10k"])
            self.work.mkdir()
            with self.assertRaises(ValueError):
                portable.check_cpu(self.work, paths)
        self.assertFalse((self.root / "matrix.json").exists())

    def test_incomplete_or_foreign_preparation_never_starts_a_batch(self):
        paths, pins, meta = portable.inventory(self.kit)
        self.work.mkdir()
        with patch.object(matrix, "capture") as collect:
            with self.assertRaises(FileNotFoundError):
                portable.capture(self.work, paths, pins, meta)
            (self.work / "ready.json").write_text(json.dumps({"kit": "b" * 64}), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "准备"):
                portable.capture(self.work, paths, pins, meta)
            collect.assert_not_called()

    def test_preparation_does_not_mark_a_batch_passed(self):
        paths, pins, meta = portable.inventory(self.kit)
        with patch.object(portable, "prepare_inputs", return_value="bad"), \
                self.assertRaisesRegex(ValueError, "夹具"):
            portable.prepare(self.work, paths, pins, meta)
        self.assertFalse((self.work / "ready.json").exists())
        self.assertFalse((self.work / "evidence/matrix.json").exists())
        with self.assertRaises(FileExistsError):
            portable.prepare(self.work, paths, pins, meta)

    def test_programs_come_from_the_kit_and_existing_budgets_apply(self):
        paths, pins, meta = portable.inventory(self.kit)
        with patch.object(portable, "prepare_inputs", return_value=matrix.streaming.memory.FIXTURE):
            portable.prepare(self.work, paths, pins, meta)
        self.assertFalse((self.work / "evidence").exists())
        with patch.object(matrix, "capture") as collect, \
                patch.object(matrix, "verify", side_effect=ValueError("S5 超预算")) as verify, \
                self.assertRaisesRegex(ValueError, "S5 超预算"):
            portable.capture(self.work, paths, pins, meta)
        collect.assert_called_once_with(self.work / "evidence", supplied=(paths, pins))
        verify.assert_called_once_with(self.work / "evidence", expected=pins)

    def test_work_cannot_target_the_kit_or_the_compiler_directory(self):
        with self.assertRaisesRegex(ValueError, "重叠"):
            portable.configure(self.kit, self.kit / "scratch")
        with patch.dict(os.environ, {"XGC_S5_ROOT": "other", "XGC_S5_SESSION": "old"}):
            portable.configure(self.kit, self.work)
            self.assertEqual(Path(os.environ["XGC_S5_ROOT"]), self.work / "tmp/xgc-s5")
            self.assertNotIn("XGC_S5_SESSION", os.environ)


if __name__ == "__main__":
    unittest.main()
