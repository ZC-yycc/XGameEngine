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
from matrix import capture_first
from program_image import digest


class StartupTests(unittest.TestCase):
    def test_isolated_control_has_the_streaming_test_dependencies(self):
        # Cargo 元数据不检查 #[path]。隔离工作区需要临时目录和工作集模块，
        # 迁移测试所用的还原脚本不能成为首区对照构建的前置条件。
        def inspect(args, target):
            self.assertEqual(target, "streaming")
            root = args[args.index("--manifest-path") + 1].parent
            for name in ("scratch.rs", "working_set.rs", "process_memory.rs"):
                path = Path("tests/support") / name
                self.assertEqual((root / path).read_bytes(), (portable.HERE.parent / path).read_bytes())
            self.assertFalse((root / "tests/support/migration.rs").exists())

        # 用与本次编译相关的已跟踪文件模拟 git ls-files，测试本身无需干净的 Git 工作树。
        def tracked(cmd, cwd):
            inputs = cmd[cmd.index("--") + 1:]
            files = [Path("crates/xgc-render/src/renderer/residency.rs")]
            files.extend(p.relative_to(cwd) for p in (cwd / "tests/support").glob("*.rs"))
            return b"".join(p.as_posix().encode() + b"\0" for p in files if any(p.is_relative_to(d) for d in inputs))

        with patch.object(subprocess, "run"), patch.object(subprocess, "check_output", tracked), \
                patch("series.executable", side_effect=inspect) as build:
            portable.build_control("HEAD")
            build.assert_called_once()

    def test_baseline_defers_only_the_early_compile_in_an_isolated_source(self):
        path = Path(__file__).resolve().parents[1] / "crates/xgc-render/src/renderer/residency.rs"
        source = path.read_bytes()
        early = b"self.accept_prefetch(outcome, Some(context));"
        self.assertEqual(source.count(early), 1)
        self.assertEqual(portable.control_source(source), source.replace(
            early, b"self.accept_prefetch(outcome, false.then_some(context));"))
        for invalid in (b"", source + source):
            with self.assertRaises(ValueError):
                portable.control_source(invalid)

    def test_each_startup_uses_a_new_executable_in_real_order(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            programs = {key: root / f"{key}.exe" for key in ("base", "head")}
            for key, path in programs.items():
                path.write_bytes(key.encode())
            pins = {key: digest(path) for key, path in programs.items()}
            seen = []

            def prepare(window, session):
                self.assertTrue(window)
                work = root / session
                work.mkdir()
                return work, {}

            def run(cmd, **kwargs):
                self.assertEqual(cmd[1:4], ["streaming", "--exact", "--ignored"])
                exe = cmd[0]
                self.assertEqual(exe.stem, exe.parent.name)
                self.assertEqual(exe.read_text(), exe.stem.split("-")[-1])
                seen.append(exe)
                kwargs["stdout"].write(b"test only")

            with patch.object(capture_first, "prepare", prepare), patch.object(subprocess, "run", run), \
                    patch.object(capture_first, "archive") as archive:
                capture_first.capture_series(programs, pins, root / "pairs", "window", fresh=True)
                self.assertEqual(len(archive.call_args.args[0]), 10)
            self.assertEqual(len({p.stat().st_ino for p in seen}), 10)
            self.assertEqual([p.read_text() for p in seen], ["base", "head", "head", "base"] * 2 + ["base", "head"])
            self.assertEqual(len({p.stem.rsplit("-", 2)[0] for p in seen}), 1)
            for n, exe in enumerate(seen):
                self.assertEqual(int(exe.stem.split("-")[-2]), n // 2 + 1)

    def test_bad_copy_is_retained_and_stops_before_running_or_archiving(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            images = {key: root / f"{key}.exe" for key in ("base", "head")}
            for key, path in images.items():
                path.write_bytes(key.encode())
            pins = {key: digest(path) for key, path in images.items()}
            work = root / "first"
            work.mkdir()
            with patch.object(capture_first, "prepare", return_value=(work, {})), \
                    patch.object(subprocess, "run") as launch, patch.object(capture_first, "archive") as archive, \
                    patch("shutil.copyfileobj", side_effect=lambda src, dst: dst.write(b"bad")), \
                    self.assertRaisesRegex(ValueError, "程序"):
                capture_first.capture_series(images, pins, root / "pairs", "window", fresh=True)
            launch.assert_not_called()
            archive.assert_not_called()
            self.assertTrue((work / "image-check.json").is_file())
            self.assertEqual(next(work.glob("*.exe")).read_bytes(), b"bad")


class PortableTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="M5 offline ")
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        self.kit = self.root / "kit"
        paths = {}
        for role in (*matrix.PROGRAMS, "streaming_base"):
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
        for flag in ("--prepare", "--capture", "--verify", "--startup", "--verify-startup"):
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
assert set(paths) == set(pins) == {*matrix.PROGRAMS, "streaming_base"}
assert len(paths) == 11 and meta['commit'] == 'a' * 40
"""
        subprocess.run([sys.executable, "-I", "-B", "-X", "utf8", "-c", probe],
                       cwd=self.kit, check=True, stdout=subprocess.PIPE)

    def test_rejects_changed_binary_script_reference_or_unlisted_entry(self):
        for name in ("bin/streaming.exe", "bin/streaming_base.exe", "acceptance/city.py", "acceptance/s5/verify-gpu.py",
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
        programs, hashes = ({k: group[k] for k in matrix.PROGRAMS} for group in (paths, pins))
        collect.assert_called_once_with(self.work / "evidence", supplied=(programs, hashes))
        verify.assert_called_once_with(self.work / "evidence", expected=hashes)

    def test_work_cannot_target_the_kit_or_the_compiler_directory(self):
        with self.assertRaisesRegex(ValueError, "重叠"):
            portable.configure(self.kit, self.kit / "scratch")
        with patch.dict(os.environ, {"XGC_S5_ROOT": "other", "XGC_S5_SESSION": "old"}):
            portable.configure(self.kit, self.work)
            self.assertEqual(Path(os.environ["XGC_S5_ROOT"]), self.work / "tmp/xgc-s5")
            self.assertNotIn("XGC_S5_SESSION", os.environ)

    def test_startup_is_separate_and_rechecks_the_two_kit_binaries_and_original_logs(self):
        import first

        paths, pins, meta = portable.inventory(self.kit)
        with patch.object(portable, "prepare_inputs", return_value=first.FIXTURE):
            portable.prepare(self.work, paths, pins, meta)
        pair = dict(base=paths["streaming_base"], head=paths["streaming"])
        expected = {side: digest(exe) for side, exe in pair.items()}
        output = self.work / "startup"

        def collect(images, hashes, runs, mode, *, fresh):
            self.assertTrue(fresh)
            self.assertEqual((images, hashes, mode), (pair, expected, "window"))
            runs.mkdir()
            (runs / "raw").write_bytes(b"fixture")

        with patch.object(capture_first, "check_fixture_size"), \
                patch.object(capture_first, "capture_series", side_effect=collect) as start, \
                patch.object(first, "verify_series", return_value=True) as verify:
            self.assertEqual(portable.startup(self.work, paths, pins, meta)["pairs"], 5)
            self.assertFalse((self.work / "evidence").exists())
            self.assertEqual(verify.call_args.kwargs, dict(paired=True, startup=True, expected=expected))
            with self.assertRaises(FileExistsError):
                portable.startup(self.work, paths, pins, meta)
            start.assert_called_once()
            with self.assertRaisesRegex(ValueError, "准备"):
                portable.startup(self.work, paths, pins | {"streaming": "0" * 64}, meta)
            verify.return_value = False
            with self.assertRaisesRegex(ValueError, "预算"):
                portable.verify_startup(output, pins, meta)
            (output / "runs/raw").write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "摘要"):
                portable.verify_startup(output, pins, meta)
            self.assertEqual(verify.call_count, 2)

    def test_preparation_really_runs_both_startup_program_copies(self):
        paths, pins, _ = portable.inventory(self.kit)
        self.work.mkdir()
        launched = []

        def launch(cmd, **kwargs):
            image, case = cmd[:2]
            self.assertTrue(image.is_relative_to(self.work))
            launched.append(image.read_text())
            self.assertIn("--exact", cmd)
            kwargs["stdout"].write(
                f"test {case} ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored;\n".encode())

        with patch.object(subprocess, "run", launch):
            portable.check_startup_images(self.work, paths, pins)
        self.assertEqual(launched, ["streaming_base", "streaming"])
        self.assertFalse((self.work / "startup").exists())


if __name__ == "__main__":
    unittest.main()
