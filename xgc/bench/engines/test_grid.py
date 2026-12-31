import json
import sys
import tempfile
import unittest
from pathlib import Path
from statistics import median
from unittest.mock import patch

import run
import stability
from analyze import summarize
from parallel import check_workers, paired_delta

EVIDENCE = Path(__file__).resolve().parents[1] / "evidence"


class GridTests(unittest.TestCase):
    def test_default_threads_do_not_inherit_a_parent_override(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(run.os.environ, XGC_THREADS="4"):
            for n, expected in [(None, None), (1, "1"), (8, "8")]:
                with patch.object(run.subprocess, "Popen", side_effect=InterruptedError) as spawn:
                    with self.assertRaises(InterruptedError):
                        run.run(Path(tmp) / str(n), "xgc", run.plan(["100000d"], 24, 100), 60, n)
                    self.assertEqual(spawn.call_args.kwargs["env"].get("XGC_THREADS"), expected)
            self.assertEqual(run.os.environ["XGC_THREADS"], "4")

    def test_stability_requires_both_frame_budget_and_throughput(self):
        self.assertTrue(stability.frame_stats([16666] * 100)["passed"])
        self.assertFalse(stability.frame_stats([16667] * 100)["passed"])
        rare = stability.frame_stats([11000] * 95 + [20000] * 5)
        self.assertTrue(rare["passed"])
        self.assertEqual((rare["late"], rare["p99_us"]), (5, 20000))
        self.assertFalse(stability.frame_stats([11000] * 94 + [20000] * 6)["passed"])
        self.assertFalse(stability.frame_stats([11000] * 99 + [600000])["passed"])

    def test_window_evidence_matches_the_program_and_budget(self):
        lines = (EVIDENCE / "roots-window.jsonl").read_text().splitlines()
        rows = iter(map(json.loads, lines))
        images, binaries = {}, {}
        for name, counts, threads in [
            ("paired", ["100000s", "50000d", "100000b"], 1),
            ("limit", ["100000s", "50000d", "300000s", "500000s", "800000s"], 8),
            ("limit-max", ["1000000s", "1200000s", "1398101s"], 8),
            ("control", ["100000b"], 1),
            ("limit-repeat", ["1000000s", "1200000s", "1398101s"], 8),
        ]:
            header = next(rows)
            self.assertEqual((header["batch"], header["threads"]), (name, threads))
            warm, frames = (100, 1000) if name == "control" else (24, 100)
            self.assertEqual(header["plan"], run.plan(counts, warm, frames))
            sides = ["before", "after"] if threads == 1 else ["after"]
            for side in sides:
                digest = header["binaries"][side]
                self.assertEqual(digest, binaries.setdefault(side, digest))
            for r in range(1, 6):
                for side in (sides if r % 2 else reversed(sides)):
                    process = next(rows)
                    self.assertEqual((process["round"], process["side"]), (r, side))
                    self.assertIn(f"threads={threads}", process["device"].split())
                    for line in header["plan"].splitlines():
                        key = "-".join(line.split()[:2])
                        sample = next(rows)
                        self.assertEqual((sample["round"], sample["side"], sample["case"]),
                                         (r, side, key))
                        self.assertEqual(sample["draws"], 1)
                        self.assertEqual(sample["png_sha256"], images.setdefault(key, sample["png_sha256"]))
                        check_workers(key, sample["workers"], threads, frames)
                        dt = sample["frame_us"]
                        self.assertEqual(len(dt), frames)
                        self.assertTrue(all(0 <= u <= t and t > 0
                                            for u, t in zip(sample["update_us"], dt, strict=True)))
                        # 受争用的首次百万档仅保留原始数据，整组重测单独判定。
                        if side == "after" and key.endswith("-0") and name != "limit-max":
                            self.assertLessEqual(sorted(dt)[94] * 60, 1_000_000)
        self.assertNotEqual(binaries["before"], binaries["after"])
        self.assertIsNone(next(rows, None))

    def test_dynamic_window_evidence(self):
        self.check_dynamic("dynamic-window", ["base", "rigid", "fused", "head"], 8, 100000, {})

    def test_motion_default_and_parallel(self):
        names = ["base", "stream", "head"]
        images = {}
        a = self.check_dynamic("motion-single", names, 1, 100000, images)
        b = self.check_dynamic("motion-parallel", names, 8, 175000, images)
        self.assertEqual(a["binaries"], b["binaries"])
        self.assertIs(a["default_threads"], True)
        self.assertIs(b["default_threads"], False)
        final = ["base", "packed"]
        c = self.check_dynamic("motion-single-packed", final, 1, 100000, images)
        d = self.check_dynamic("motion-parallel-packed", final, 8, 175000, images, long_pass=False)
        self.assertEqual(c["binaries"], d["binaries"])
        self.assertEqual(c["binaries"]["base"], a["binaries"]["base"])
        self.assertIs(c["default_threads"], True)
        self.assertIs(d["default_threads"], False)
        stages = ["base", "packed", "group"]
        e = self.check_dynamic("motion-single-group", stages, 1, 100000, images)
        f = self.check_dynamic("motion-parallel-group", stages, 8, 175000, images)
        self.assertEqual(e["binaries"], f["binaries"])
        self.assertIs(e["default_threads"], True)
        self.assertIs(f["default_threads"], False)
        for name in final:
            self.assertEqual(c["binaries"][name], e["binaries"][name])
        trace = json.loads((EVIDENCE / "motion-trace.json").read_text())
        for name, count in [("single", 100000), ("parallel", 175000)]:
            self.assertEqual(trace[name]["png_sha256"], images[f"{count}-1"])
            for times in trace[name]["us"].values():
                self.assertEqual(len(times), 100)
        self.assertEqual(len(trace["mip_upload"]), 10)
        for label in ("static", "transition", "aligned-check"):
            path = EVIDENCE / f"motion-{label}.jsonl"
            rows = iter(map(json.loads, path.read_text().splitlines()))
            header = next(rows)
            self.assertTrue(header["default_threads"])
            self.assertEqual(header["binaries"]["base"], a["binaries"]["base"])
            self.assertEqual(header["binaries"]["head"], a["binaries"]["head"])
            sides = list(header["binaries"])
            for r in range(1, 6):
                for side in (sides if r % 2 else reversed(sides)):
                    process = next(rows)
                    self.assertEqual((process["round"], process["side"]), (r, side))
                    if label != "static":
                        self.assertTrue(process["clocks"])
                    for line in header["plan"].splitlines():
                        key = "-".join(line.split()[:2])
                        sample = next(rows)
                        self.assertEqual((sample["round"], sample["side"], sample["case"]),
                                         (r, side, key))
                        self.assertEqual(sample["png_sha256"], images[key])
                        self.assertEqual(len(sample["frame_us"]), 1000 if key == "100000-0" else 100)
                        self.assertEqual(sample["draws"], 1)
            self.assertIsNone(next(rows, None))

    def check_dynamic(self, file, names, threads, count, images, long_pass=True):
        rows = iter(map(json.loads, (EVIDENCE / f"{file}.jsonl").read_text().splitlines()))
        header = next(rows)
        self.assertEqual(list(header["binaries"]), names)
        self.assertEqual(len(set(header["binaries"].values())), len(names))
        self.assertEqual(header["threads"], threads)
        target = f"{count}d"
        counts = list(dict.fromkeys([target, *stability.CASES]))
        self.assertEqual(header["plan"], run.plan(counts, 24, 100))
        self.assertEqual(header["long_plan"], run.plan([target], 24, 6000))
        devices = set()
        for r in range(1, 7):
            order = names if r % 2 else names[::-1]
            inputs = header["long_plan" if r == 6 else "plan"]
            for side in ([names[-1]] if r == 6 else order):
                process = next(rows)
                self.assertEqual((process["round"], process["side"]), (r, side))
                devices.add(process["device"])
                self.assertIn(f"threads={threads}", process["device"].split())
                for line in inputs.splitlines():
                    n, mode, _, _, _, frames = map(int, line.split())
                    key = f"{n}-{mode}"
                    sample = next(rows)
                    self.assertEqual((sample["round"], sample["side"], sample["case"]),
                                     (r, side, key))
                    self.assertEqual(sample["draws"], 1)
                    self.assertEqual(sample["png_sha256"], images.setdefault(key, sample["png_sha256"]))
                    check_workers(key, sample["workers"], threads, frames)
                    dt, update = sample["frame_us"], sample["update_us"]
                    self.assertEqual(len(dt), frames)
                    self.assertTrue(all(0 <= u <= t for t, u in zip(dt, update, strict=True)))
                    for field, value in stability.frame_stats(dt).items():
                        self.assertEqual(sample[field], value)
                    if side == names[-1] and key == f"{count}-1":
                        self.assertEqual(sample["passed"], r != 6 or long_pass)
        self.assertEqual(len(devices), 1)
        self.assertIsNone(next(rows, None))
        return header

    def test_mixed_motion_evidence(self):
        reference = self.check_mixed("motion-mixed", "mixhead")
        self.assertEqual(reference, self.check_mixed("motion-mixed-repeat", "mixhead"))
        self.assertEqual(reference, self.check_mixed("motion-mixed-packed", "mixpacked"))
        self.assertEqual(reference, self.check_mixed("motion-mixed-group", "mixgroup", False))
        self.assertEqual(reference, self.check_mixed("motion-mixed-prime", "mixgroup", False))

    def check_mixed(self, file, candidate, intermediates=True):
        path = EVIDENCE / f"{file}.jsonl"
        header, *rows = map(json.loads, path.read_text().splitlines())
        names = ["mixBase", "mixstream", "mixbatch", candidate] if intermediates else ["mixBase", candidate]
        if file == "motion-mixed-prime":
            other = EVIDENCE / "motion-mixed-group.jsonl"
            self.assertEqual(header["binaries"], json.loads(other.read_text().splitlines()[0])["binaries"])
            self.assertEqual((header["prime"], header["clock_interval_ms"]), ("mixBase", 10))
        self.assertEqual(list(header["binaries"]), names)
        self.assertEqual(len(set(header["binaries"].values())), len(names))
        scores = {r["side"]: r for r in rows if "rgb_errors" in r}
        ref = scores[names[0]]
        for name in names[1:-1]:
            self.assertEqual(scores[name]["rgba_sha256"], ref["rgba_sha256"])
            self.assertEqual(scores[name]["rgb_errors"], ref["rgb_errors"])
        final = scores[names[-1]]
        self.assertEqual(len(set(final["rgba_sha256"].values())), 12)
        for phase in (0, 17, 53):
            key = f"0-{phase}"
            self.assertEqual(final["rgba_sha256"][key], ref["rgba_sha256"][key])
            for size in (512, 1024):
                key = f"{size}-{phase}"
                for i in (0, 1):
                    self.assertLess(final["rgb_errors"][key][i], ref["rgb_errors"][key][i])
        samples = iter(r for r in rows if "round" in r)
        devices = set()
        for r in range(1, 6):
            for name in (names if r % 2 else reversed(names)):
                row = next(samples)
                devices.add(row["device"])
                self.assertEqual((row["round"], row["side"]), (r, name))
                self.assertEqual(row["shadow_draws"], [3520 if name in ("mixBase", "mixstream") else 12] * 100)
                if file == "motion-mixed-prime":
                    active = [core for t, core, _ in row["clocks"] if -sum(row["wall_us"]) <= t * 1000 <= 0]
                    self.assertGreater(min(active), 0)
                for field, n in (("wall_us", 100), ("main_ns", 100), ("shadow_ns", 400)):
                    self.assertEqual(len(row[field]), n)
                    self.assertGreater(min(row[field]), 0)
        self.assertIsNone(next(samples, None))
        self.assertEqual(len(devices), 1)
        return ref["rgba_sha256"], final["rgba_sha256"], final["rgb_errors"]

    def test_dynamic_controls_use_the_same_programs(self):
        main = (EVIDENCE / "dynamic-window.jsonl").read_text().splitlines()
        programs = json.loads(main[0])["binaries"]
        images = {s["case"]: s["png_sha256"] for s in map(json.loads, main[1:]) if "case" in s}
        for name, threads, counts, sides in [
            ("single", 1, stability.CASES, ["before", "after"]),
            ("ceiling", 8, ["125000d", "150000d", "175000d", "200000d"], ["after"]),
        ]:
            rows = iter(map(json.loads, (EVIDENCE / f"dynamic-{name}.jsonl").read_text().splitlines()))
            header = next(rows)
            self.assertEqual(header["plan"], run.plan(counts, 24, 100))
            self.assertEqual(header["threads"], threads)
            for side in sides:
                self.assertEqual(header["binaries"][side], programs["head" if side == "after" else "base"])
            for r in range(1, 6):
                for side in (sides if r % 2 else reversed(sides)):
                    process = next(rows)
                    self.assertEqual((process["round"], process["side"]), (r, side))
                    for line in header["plan"].splitlines():
                        key = "-".join(line.split()[:2])
                        sample = next(rows)
                        self.assertEqual((sample["round"], sample["side"], sample["case"]),
                                         (r, side, key))
                        self.assertEqual(sample["draws"], 1)
                        self.assertEqual(sample["png_sha256"], images.setdefault(key, sample["png_sha256"]))
                        check_workers(key, sample["workers"], threads, 100)
                        self.assertEqual(len(sample["frame_us"]), 100)
                        stability.frame_stats(sample["frame_us"])
            self.assertIsNone(next(rows, None))

    def test_dynamic_probes(self):
        data = json.loads((EVIDENCE / "dynamic-probes.json").read_text())
        for times in data["trace"]["us"].values():
            self.assertEqual(len(times), 100)
        propagation = data["propagation"]
        self.assertFalse(propagation["tree"]["failed"])
        for pair in propagation["flat"]:
            for n in ["50000", "100000"]:
                self.assertEqual(pair["before"][n]["hash"], pair["head"][n]["hash"])
        self.assertEqual(len(data["pixels"]["pairs"]), 5)
        for pair in data["pixels"]["pairs"]:
            old, new = pair["levelzero"], pair["qhead"]
            self.assertEqual(old[:2], new[:2])
            self.assertTrue(all(a > b for a, b in zip(old[2:], new[2:], strict=True)))
        for key in ("upload", "repeat"):
            samples = data[key]
            self.assertEqual(len(samples), 10)
            for i, row in enumerate(samples):
                self.assertEqual(row["round"], i // 2)
                self.assertEqual(row["generate"], (i // 2 + i) % 2 == 1)
                self.assertEqual(len(row["us"]), 100)
                self.assertGreater(min(row["us"]), 0)

    def test_root_propagation_samples(self):
        record = json.loads((EVIDENCE / "roots-cpu.json").read_text())
        self.assertEqual(len(set(record["sha256"].values())), 4)
        self.assertEqual(len(record["flat"]), 5)
        hashes = {}
        for index, pair in enumerate(record["flat"]):
            order = ["columns", "before"] if index % 2 else ["before", "columns"]
            self.assertEqual(list(pair), order)
            for side, cases in pair.items():
                self.assertEqual(set(cases), {"100000", "50000"})
                for count, sample in cases.items():
                    self.assertEqual(len(sample["ns"]), 100)
                    self.assertGreater(min(sample["ns"]), 0)
                    self.assertEqual(median(sample["ns"]), sample["median_ns"])
                    self.assertEqual(sample["hash"], hashes.setdefault(count, sample["hash"]))
                    self.assertEqual(sample["moving"], "true" if count == "50000" else "false")
                    self.assertEqual(sample["versions"],
                                     0 if side == "columns" and count == "100000" else 100)
        tree = record["tree"]
        ratios = []
        for pair in tree["pairs"]:
            for side in ("head", "base"):
                self.assertEqual(len(pair[side]["samples_ns"]), 9)
            ratios.append(median(pair["head"]["samples_ns"]) / median(pair["base"]["samples_ns"]))
        self.assertIn(len(ratios), (5, 10))
        self.assertEqual(median(ratios[-5:]), tree["block_ratios"][-1])
        self.assertLessEqual(median(ratios[-5:]), 1.05)

    def test_parallel_frames_must_use_the_requested_path(self):
        check_workers("50000-1", [3, 4], 4, 2)
        check_workers("50000-0", [0, 0], 4, 2)
        check_workers("1000000-2", [0, 0], 4, 2)
        for key, counts, threads in [("50000-0", [3, 4], 4), ("50000-1", [2, 2], 1),
                                     ("1000-1", [0, 1], 4), ("1000000-2", [4, 4], 4),
                                     ("50000-1", [3], 4), ("50000-0", [4, 5], 4)]:
            with self.assertRaises(ValueError):
                check_workers(key, counts, threads, 2)

    def test_pair_rounds_before_taking_median(self):
        base = [dict(fps=x) for x in (10, 20, 30)]
        parallel = [dict(fps=x) for x in (20, 10, 33)]
        self.assertEqual(paired_delta(base, parallel), 10)

    def test_keep_both_players_with_identical_filenames(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            players = {"unity": root / "unity/Grid.exe", "godot": root / "Grid.exe"}
            for path in [*players.values(), root / "Grid.pck", root / "unity/UnityPlayer.dll",
                         root / "unity/Grid_Data/Managed/Assembly-CSharp.dll"]:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(path.as_posix().encode())
            with (patch.object(run, "OUT", root), patch.object(run, "PROGRAMS", players),
                  patch.object(run, "run"), patch.object(sys, "argv", ["run.py", "sample", "1000"])):
                run.main()
            hashes = json.loads((root / "sample/run.json").read_text())["binaries"]
            self.assertEqual(len(hashes), 5)
            self.assertEqual(len(set(hashes.values())), 5)

    def test_plan(self):
        self.assertEqual(run.plan(["10000", "10000b"], 24, 100),
                         "".join(f"10000 {mode} 134 75 24 100\n" for mode in range(3)))
        with self.assertRaises(ValueError):
            run.plan(["1000", "1000s"], 24, 100)
        self.assertTrue(run.plan(["1398101s"], 24, 100).startswith("1398101 0 "))
        for invalid in ("1398102s", "800001d", "800001"):
            with self.assertRaises(ValueError):
                run.plan([invalid], 24, 100)

    def test_use_elapsed_time_and_nearest_rank(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "test.csv"
            path.write_text("400,1\n" + "10000,1\n" * 95 + "30000,2\n" * 5)
            result = run.metrics(path)
            self.assertAlmostEqual(result["fps"], 100 / 1.1)
            self.assertEqual((result["p95"], result["p99"]), (10, 30))

    def test_budget_is_per_round_and_before_rounding(self):
        samples = [dict(fps=80, p50=12, p95=p, p99=40, worst=50, updates=1, setup=10)
                   for p in (16, 16.666, 16.667, 33.333, 33.334)]
        result = summarize(samples)
        self.assertEqual((result["pass_60"], result["pass_30"]), (2, 4))
        self.assertEqual(result["p95"], 16.667)


if __name__ == "__main__":
    unittest.main()
