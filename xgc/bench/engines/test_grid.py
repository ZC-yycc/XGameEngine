import json
import sys
import tempfile
import unittest
from pathlib import Path
from statistics import median
from unittest.mock import patch

import run
from analyze import summarize
from parallel import check_workers, paired_delta

EVIDENCE = Path(__file__).resolve().parents[1] / "evidence"


class GridTests(unittest.TestCase):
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
