"""回归门禁必须拒绝漏测、缩小规模和可重复的退化。"""
import json
import re
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path


class Workflow(unittest.TestCase):
    def test_push_and_pr_use_release_comparison(self):
        path = Path(__file__).resolve().parents[2] / ".github/workflows/xgc.yml"
        workflow = path.read_text(encoding="utf8")
        self.assertIn("bench/gate.py", workflow)
        self.assertIn("github.event.pull_request.base.sha", workflow)
        self.assertIn("github.event.before", workflow)
        import gate
        self.assertIn("bench/gate.py --list-probes", workflow)
        for name in ("hash_100k", "command_10k"):
            self.assertIn(Path(f"crates/xgc-world/tests/{name}.rs"), gate.probes(gate.WORKLOADS))
        self.assertIn(Path("crates/xgc-store/tests/snapshot_10k.rs"), gate.probes(gate.WORKLOADS))
        self.assertIn(Path("crates/xgc-script/tests/script_dispatch_10k.rs"), gate.probes(gate.WORKLOADS))
        self.assertIn(Path("crates/xgc-sim/tests/physics_5k.rs"), gate.probes(gate.WORKLOADS))

    def test_sparse_baseline_includes_files_referenced_by_each_probe(self):
        import gate
        # 基线只检出 crates 和 vendor。即使本机工作树里碰巧有同名文件，
        # 每个探针也要把 #[path] 引用的测试代码列入同源校验和复制清单。
        for name, workload in (gate.WORKLOADS | gate.GPU_WORKLOADS).items():
            files = set(gate.probes({name: workload}))
            for probe in files:
                source = (gate.HERE / probe).read_text(encoding="utf8")
                for relative in re.findall(r'(?m)^\s*#\[path\s*=\s*"([^"]+)"\]', source):
                    dependency = (gate.HERE / probe.parent / relative).resolve()
                    with self.subTest(workload=name, dependency=relative):
                        self.assertIn(dependency.relative_to(gate.HERE), files)


class Gate(unittest.TestCase):
    def test_parse_durations_and_require_real_work(self):
        import gate
        line = ("test query_1m_reads ... M0 query_1m_reads reads=1000000 sum=499999500000 "
                "median=1ms min=800µs max=2ms "
                "samples=[800µs, 900µs, 950µs, 990µs, 1ms, 1.2ms, 1.3ms, 1.4ms, 2ms]")
        result = line + "\ntest result: ok. 1 passed; 0 failed; 0 ignored;"
        self.assertEqual(gate.parse("query_1m_reads", result)["median_ns"], 1000000)
        for broken in [result.replace("1000000", "1000"), result.replace("1 passed", "0 passed"),
                       result.replace("1ms min", "3ms min"), result + line,
                       result.replace("800µs, ", ""), result.replace("2ms]", "0ns]")]:
            with self.assertRaises(ValueError):
                gate.parse("query_1m_reads", broken)

    def test_hash_batch_keeps_real_count_and_dirty_cost_separate(self):
        import gate
        result = ("M5 hash_100k entities=100000 original=e1a6b7aab1ec4865 modified=fd36b7aab1ec4865 "
                  "reads=524288 samples_ns=[1500000, 1500001, 1500002, 1500003, 1500004, "
                  "1500005, 1500006, 1500007, 1500008] dirty_ns=[6000000, 6000010, 6000020, "
                  "6000030, 6000040, 6000050, 6000060, 6000070, 6000080]\n"
                  "test result: ok. 1 passed; 0 failed; 0 ignored;")
        measurement = gate.parse("hash_100k", result)
        self.assertEqual(measurement["median_ns"], 1500004 / 524288)
        self.assertEqual(measurement["dirty_ns"][4], 6000040)
        for broken in [result.replace("100000 ", "1000 "), result.replace("fd36", "e1a6"),
                       result.replace("524288", "524287"), result.replace("524288", "0"),
                       result.replace("1500001, ", ""), result.replace("6000040", "0")]:
            with self.assertRaises(ValueError):
                gate.parse("hash_100k", broken)

    def test_command_requires_full_transaction_and_five_ms(self):
        import gate
        result = ("M5 command_10k entities=10000 commands=10000 inverses=10000 "
                  "median=4ms min=1ms max=7ms samples=[1ms, 2ms, 3ms, 4ms, 4ms, 5ms, 6ms, 6ms, 7ms]\n"
                  "test result: ok. 1 passed; 0 failed; 0 ignored;")
        self.assertEqual(gate.parse("command_10k", result)["median_ns"], 4_000_000)
        for field in ("entities", "commands", "inverses"):
            with self.assertRaises(ValueError):
                gate.parse("command_10k", result.replace(field + "=10000", field + "=9999"))
        for elapsed, failed in [(5_000_000, False), (5_000_001, True)]:
            row = gate.compare("command_10k", lambda *_: {"median_ns": elapsed})
            self.assertEqual(row["failed"], failed)

    def test_binary_snapshot_requires_all_entities_and_twenty_ms(self):
        import gate
        result = ("M5 snapshot_10k entities=10000 components=30000 bytes=902113 "
                  "median=16ms min=12ms max=20ms samples=[12ms, 13ms, 14ms, 15ms, 16ms, 17ms, 18ms, 19ms, 20ms]\n"
                  "test result: ok. 1 passed; 0 failed; 0 ignored;")
        self.assertEqual(gate.parse("snapshot_10k", result)["median_ns"], 16_000_000)
        for value in ("10000", "30000", "902113"):
            with self.assertRaises(ValueError):
                gate.parse("snapshot_10k", result.replace(value, str(int(value) - 1)))
        for elapsed, failed in [(20_000_000, False), (20_000_001, True)]:
            row = gate.compare("snapshot_10k", lambda *_: {"median_ns": elapsed})
            self.assertEqual(row["failed"], failed)

    def test_lua_dispatch_requires_a_full_batch_each_frame(self):
        import gate
        result = ("M5 script_dispatch_10k entities=10000 mounts=10000 frames=16 writes=160000 "
                  "median=100µs min=80µs max=120µs samples=[80µs, 85µs, 90µs, 95µs, 100µs, "
                  "105µs, 110µs, 115µs, 120µs]\ntest result: ok. 1 passed; 0 failed; 0 ignored;")
        self.assertEqual(gate.parse("script_dispatch_10k", result)["median_ns"], 100_000)
        for field in ("entities=10000", "mounts=10000", "frames=16", "writes=160000"):
            with self.assertRaises(ValueError):
                gate.parse("script_dispatch_10k", result.replace(field, field[:-1]))
        for elapsed, failed in [(500_000, False), (500_001, True)]:
            row = gate.compare("script_dispatch_10k", lambda *_: {"median_ns": elapsed})
            self.assertEqual(row["failed"], failed)

    def test_physics_requires_five_thousand_awake_boxes_and_four_ms(self):
        import gate
        result = ("M5 physics_5k dynamic=5000 awake=5000 steps=25 skips=0 "
                  "median=3ms min=1ms max=5ms samples=[1ms, 2ms, 2ms, 3ms, 3ms, 3ms, 4ms, 4ms, 5ms]\n"
                  "test result: ok. 1 passed; 0 failed; 0 ignored;")
        self.assertEqual(gate.parse("physics_5k", result)["median_ns"], 3_000_000)
        for field in ("dynamic=5000", "awake=5000", "steps=25", "skips=0"):
            with self.assertRaises(ValueError):
                gate.parse("physics_5k", result.replace(field, field[:-1] + "1"))
        for elapsed, failed in [(4_000_000, False), (4_000_001, True)]:
            row = gate.compare("physics_5k", lambda *_: {"median_ns": elapsed})
            self.assertEqual(row["failed"], failed)

    def test_import_requires_full_input_and_four_candidate_decoders(self):
        import gate
        name = "import_1gb"
        text = ("M5 import_1gb models=64 source=1074020864 rgba=1073741824 workers=4 "
                "median=1s min=800ms max=2s "
                "samples=[800ms, 900ms, 950ms, 990ms, 1s, 1.2s, 1.3s, 1.4s, 2s]\n"
                "test result: ok. 1 passed; 0 failed; 0 ignored;")
        new = gate.parse(name, text)
        old = gate.parse(name, text.replace("workers=4", "workers=1"))
        for field in ("models=64", "source=1074020864", "rgba=1073741824", "workers=4"):
            with self.assertRaises(ValueError):
                gate.parse(name, text.replace(field, field[:-1] + "3"))
        self.assertTrue(gate.compare(name, lambda *_: old)["failed"])
        for ns, failed in [(60_000_000_000, False), (60_000_000_001, True)]:
            row = gate.compare(name, lambda side, _: dict(new if side == "head" else old, median_ns=ns))
            self.assertEqual(row["failed"], failed)
        probes = gate.probes(gate.WORKLOADS)
        self.assertIn(Path("crates/xgc-render/tests/import_1gb.rs"), probes)
        self.assertIn(Path("crates/xgc-render/tests/support/textured_glb.rs"), probes)

    def test_render_submit_requires_all_instances_matching_images_and_device(self):
        import gate
        name = "render_submit_100k"
        result = ("M5 render_submit_100k submitted=100000 culled=0 draws=2 "
                  "pixels=57299397d45141f0,350c110916b1ee3a gpu=Vulkan/DiscreteGpu/Example GPU "
                  "median=1ms min=800us max=2ms "
                  "samples=[800us, 900us, 950us, 990us, 1ms, 1.2ms, 1.3ms, 1.4ms, 2ms]\n"
                  "test result: ok. 1 passed; 0 failed; 0 ignored;")
        row = gate.parse(name, result)
        self.assertEqual(row["median_ns"], 1_000_000)
        for old, new in [("100000 ", "99999 "), ("culled=0", "culled=1"), ("draws=2", "draws=501"),
                         ("DiscreteGpu", "Cpu"), ("57299397d45141f0", "350c110916b1ee3a")]:
            with self.assertRaises(ValueError):
                gate.parse(name, result.replace(old, new))
        for old, new in [("5729", "4729"), ("Example", "Other")]:
            changed = gate.parse(name, result.replace(old, new))
            with self.assertRaises(ValueError):
                gate.compare(name, lambda side, _: row if side == "base" else changed)
        for elapsed, failed in [(1_500_000, False), (1_500_001, True)]:
            self.assertEqual(gate.compare(name, lambda *_: dict(row, median_ns=elapsed))["failed"], failed)

    def test_recorded_render_submit_pairs(self):
        # 托管机只复核采集结果。按实际进程顺序重放判定，防止报告摘要与原始帧脱节。
        import gate
        name = "render_submit_100k"
        head = "f46dfbcd48a6d850be7a21f42739d0f03d401e17"
        base = "732974f95f51cd611a964b70e2554a4a5a871b5f"
        reference = None
        for suffix in ("", "-repeat"):
            path = gate.HERE / "bench" / "evidence" / f"{head[:7]}{suffix}.json"
            report = json.loads(path.read_text(encoding="utf8"))
            self.assertEqual(report["commits"], {"base": base, "head": head})
            result = report["results"][name]
            samples = []
            for index, pair in enumerate(result["pairs"]):
                sides = ["head", "base"] if index % 2 else ["base", "head"]
                self.assertEqual(list(pair), sides + ["ratio"])
                for side in sides:
                    row = pair[side]
                    reference = reference or row["workload"]
                    self.assertEqual(row["workload"], reference)
                    values = [f"{ns}ns" for ns in row["samples_ns"]]
                    line = (f"M5 {name} {reference} median={row['median_ns']}ns "
                            f"min={values[0]} max={values[-1]} samples=[{', '.join(values)}]\n"
                            "test result: ok. 1 passed; 0 failed; 0 ignored;")
                    samples.append(gate.parse(name, line))
            sequence = iter(samples)
            self.assertEqual(gate.compare(name, lambda *_: next(sequence)), result)
            self.assertFalse(result["failed"])

    def test_different_probes_cannot_be_compared(self):
        import gate
        with tempfile.TemporaryDirectory() as directory, patch.object(gate.subprocess, "run") as build:
            root = Path(directory)
            for probe in gate.probes(gate.WORKLOADS | gate.GPU_WORKLOADS):
                (root / probe).parent.mkdir(parents=True, exist_ok=True)
                (root / probe).write_bytes((gate.HERE / probe).read_bytes())
            for probe in gate.probes(gate.WORKLOADS | gate.GPU_WORKLOADS):
                with self.subTest(probe=probe):
                    (root / probe).write_text("fn different() {}", encoding="utf8")
                    with self.assertRaises(ValueError):
                        gate.build(root, gate.WORKLOADS | gate.GPU_WORKLOADS)
                    (root / probe).write_bytes((gate.HERE / probe).read_bytes())
            build.assert_not_called()

    def test_cached_readout_never_rounds_to_a_free_operation(self):
        import gate
        self.assertEqual(gate.change_text(1.01), "+1.00%")
        self.assertEqual(gate.change_text(0.00000042), "×4.2e-07")

    def test_hash_still_requires_one_ms_when_both_sides_are_slow(self):
        import gate
        for elapsed, failed in [(1_000_000, False), (1_000_001, True)]:
            result = gate.compare("hash_100k", lambda *_: {"median_ns": elapsed})
            self.assertEqual(result["failed"], failed)

    def test_alternation_and_repeated_slowdown(self):
        import gate
        calls = []

        def sample(side, name):
            calls.append(side)
            return {"median_ns": 106 if side == "head" else 100}

        result = gate.compare("transform_100k", sample)
        self.assertEqual(calls[:4], ["base", "head", "head", "base"])
        self.assertEqual(len(calls), 20)
        self.assertTrue(result["failed"])

    def test_regression_preserves_evidence_before_nonzero_exit(self):
        import gate
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for side in ("base", "head"):
                (root / side).touch()

            def binaries(workspace, workloads):
                side = "head" if workspace == gate.HERE else "base"
                return {workload[:2]: root / side for workload in gate.WORKLOADS.values()}

            def sample(exe, name, env):
                if name == "import_1gb":
                    self.assertIn("XGC_IMPORT_FIXTURE", env)
                return {"median_ns": 120 if exe.name == "head" else 100, "workload": "test workers=4"}

            with patch.object(gate, "run_probe", return_value="test result: ok. 1 passed; 0 failed; 0 ignored;"), \
                    patch.object(gate, "build", binaries), patch.object(gate, "measure", sample), \
                    patch.object(gate.subprocess, "check_output", return_value="test"), \
                    patch.dict(gate.os.environ, {"GITHUB_ACTIONS": ""}), patch("builtins.print"):
                with self.assertRaises(SystemExit):
                    gate.run(root, root, gate.WORKLOADS)
            rows = json.loads((root / "test.json").read_text(encoding="utf8"))["results"]
            self.assertEqual(set(rows), set(gate.WORKLOADS))
            self.assertTrue(all(row["failed"] and len(row["pairs"]) == 10 for row in rows.values()))

    def test_one_outlier_and_five_percent_boundary_are_not_regressions(self):
        import gate
        for head in [[105] * 5, [99, 100, 500, 99, 101], [109] * 5 + [100] * 5]:
            values = iter(head)
            def sample(side, name):
                return {"median_ns": next(values) if side == "head" else 100}
            result = gate.compare("transform_100k", sample)
            self.assertFalse(result["failed"])
            self.assertEqual(len(result["pairs"]), len(head))


if __name__ == "__main__":
    unittest.main()
