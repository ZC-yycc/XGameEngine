import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import run
from analyze import summarize
from parallel import check_workers, paired_delta


class GridTests(unittest.TestCase):
    def test_parallel_frames_must_use_the_requested_path(self):
        check_workers("50000-1", [3, 4], 4, 2)
        check_workers("1000000-2", [0, 0], 4, 2)
        for key, counts, threads in [("50000-0", [0, 1], 4), ("50000-1", [2, 2], 1),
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
