import hashlib
import json
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from statistics import median
from unittest.mock import patch

import cell_commit
import cell_history
import cell_return
import cell_journey
import cell_motion
import cell_packages
import cell_route
import cell_town
import frame_phases
import root_slots
import instance_replay
import receiver
import depth_images
import origin_route
import run
import save_phases
import save_window
import dynamic_pairs
import transform_queue
import taa_mixed
import taa_edges
import taa_exposure
import tile_order
import sky_motion
import shadow_filter
import shadow_motion
import shadow_sweep
import shadow_regions
import stability
import surface_report
import town_window
import town_cadence
import town_batches
import town_maps
import town_sky
import town_shadow
import coast_trace
import coast_power
import coast_sizes
import coast_cycle
import receiver_motion
import coast_turn
import wall_scan
import wall_filter
import rigid_packing
import rigid_extents
import rigid_motion
import morph_motion
import actor_motion
import lift_shadow
import patrol_window
import motion_silhouette
import moving_panels
import coast_probe
import coast_fragments
import coast_dot
import cascade_views
import cascade_spans
import caster_counts
import town_reuse
import surface_updates
import surface_variants
import window_shadows
from analyze import summarize
from parallel import check_workers, paired_delta

EVIDENCE = Path(__file__).resolve().parents[1] / "evidence"
CELL_SHADERS = json.loads((EVIDENCE / "cell-surface-inputs.json").read_text(encoding="utf8"))
LOCAL = CELL_SHADERS["a5d4d8a5456e4ad92af137f88e3e819f6e4db5a3"]
ANCHORED = CELL_SHADERS["bb3d14593b288feb04e1617c6214f5747442afd7"]


class GridTests(unittest.TestCase):
    def test_cell_activation_trials(self):
        folder = EVIDENCE / "cell-activation"
        trials = []
        motion = []
        groups, pairs = cell_return.verify(folder, activation=True, trials=trials, motion=motion)
        self.assertEqual(len(motion), 8)
        for spatial, temporal, _ in motion:
            self.assertLess(max(spatial, temporal), 0.05)
        self.assertEqual(len(trials), 5)
        for trial in trials:
            self.assertEqual(len(trial["trips"]), 3)
            self.assertTrue(all(v >= 0 for v in trial["over_ns"].values()))
            self.assertGreaterEqual(trial["over_ns"].total(), trial["over"] * 1_000_000)
            self.assertLessEqual(trial["over_ns"].total(), round(trial["commit99"] * 1000) * trial["over"])
            self.assertEqual(sum(t["over"] for t in trial["trips"]), trial["over"])
            self.assertEqual(max(t["maximum"] for t in trial["trips"]), trial["commit99"])
        self.assertEqual(list(map(len, pairs)), [10, 10])
        for count in (*cell_history.COUNTS, *cell_history.RETEST):
            for runs in groups[count]:
                self.assertEqual(len(runs), 20 if count in cell_history.RETEST else 10)
                for sample in runs:
                    self.assertTrue(0 < sample["activate50"] <= sample["activate99"] <= sample["commit99"])
                    self.assertTrue(0 < sample["unload50"] <= sample["unload99"] <= sample["commit99"])
        visual = (folder / "root-checks.txt").read_text(encoding="utf8")
        self.assertIn("mirrored_root_has_the_authored_pose_before_the_first_tick ... FAILED", visual)
        self.assertIn("mirrored_root_has_the_authored_pose_before_the_first_tick ... ok", visual)
        self.assertIn("cell_root_globals_are_derived_after_overlay_and_rebase ... FAILED", visual)
        self.assertIn("cell_root_globals_are_derived_after_overlay_and_rebase ... ok", visual)
        self.assertRegex(visual, r"stale=[1-9][0-9]{2,} first=0 rgba=[0-9a-f]{64}")

    def test_cell_activation_rejects_reused_drive_and_changed_image(self):
        folder = EVIDENCE / "cell-activation"
        with (folder / "drive.jsonl").open(encoding="utf8") as raw:
            header = json.loads(next(raw))
            header.pop("mode")
            sample = json.loads(next(raw))
        identities = {10000: cell_history.identity(sample)}
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            # 五份自洽但重复的逐步记录不能算五次独立测量。
            data = (folder / "drive.jsonl").read_bytes()
            for suffix in ("", "-2", "-3", "-4", "-5"):
                (root / f"drive{suffix}.jsonl").write_bytes(data)
            with self.assertRaises(AssertionError):
                cell_return.paced_series(root, header, identities, sample["source"])
            # 同时改变流送与常驻两张图，在组内依然相等，跨版本须能拦下。
            (root / "motion-before.json").write_bytes((folder / "motion-before.json").read_bytes())
            changed = json.loads((folder / "motion-after.json").read_text(encoding="utf8"))
            changed["runs"][0]["frames"][0]["hashes"] = ["0" * 64] * 2
            (root / "motion-after.json").write_text(json.dumps(changed), encoding="utf8")
            with self.assertRaises(AssertionError):
                cell_return.verify_motion(root, header, sample["source"])

    def test_cell_return_trials(self):
        folder = EVIDENCE / "cell-return"
        groups, pairs = cell_return.verify(folder)
        self.assertEqual(list(map(len, pairs)), [10, 10])
        for key in cell_history.RETEST:
            self.assertEqual(list(map(len, groups[key])), [20, 20])
        for n in cell_history.COUNTS:
            self.assertEqual(list(map(len, groups[n])), [10, 10])
        with (folder / "return.jsonl").open(encoding="utf8") as raw:
            header = json.loads(next(raw))
            sample = json.loads(next(raw))
        sizes = {(x, z): n for x, z, n in header["cells"]}
        sample["events"][3][0] -= 1
        with self.assertRaises(AssertionError):
            cell_history.check_history(sample, sizes, 10000, returning=True)
        sample["events"][3][0] += 1
        sample["host"][3][1] = sample["events"][3][5]
        with self.assertRaises(AssertionError):
            cell_return.breakdown(sample)
        with (folder / "sweep.jsonl").open(encoding="utf8") as raw:
            next(raw)
            sample = json.loads(next(raw))
        anchor = sample["images"][0]
        sample["images"][-2][3] = "0" * 64
        with self.assertRaises(AssertionError):
            cell_return.check_images(sample, anchor)

    def test_cell_history_trials(self):
        folder = EVIDENCE / "cell-history"
        baseline = folder / "baseline.jsonl"
        headers = []
        for run in (folder, folder / "departures"):
            groups = cell_history.verify(run, baseline)
            if run != folder:
                for mode in ("reference", "drive"):
                    self.assertTrue((run / f"{mode}.jsonl").is_file())
                for mode in ("empty", "single"):
                    self.assertEqual(list(map(len, groups.pop(mode))), [20, 20])
            self.assertEqual(set(groups), set(cell_history.COUNTS))
            for before, after in groups.values():
                self.assertEqual((len(before), len(after)), (10, 10))
            with (run / "forward.jsonl").open(encoding="utf8") as raw:
                header = json.loads(next(raw))
                headers.append(header)
                row = next(r for r in map(json.loads, raw) if r["edits"] == 10000)
        self.assertEqual(headers[0], dict(header, binaries=headers[0]["binaries"]))
        self.assertEqual(headers[0]["binaries"][0], header["binaries"][0])
        self.assertNotEqual(headers[0]["binaries"][1], header["binaries"][1])
        with (EVIDENCE / "cells-borrow.jsonl").open(encoding="utf8") as raw:
            old = json.loads(next(raw))
            self.assertEqual(header["index_sha256"], old["index_sha256"])
            self.assertEqual(header["cells"], old["cells"])
            self.assertEqual(row["source"], json.loads(next(raw))["source"])
        with (folder / "departures" / "drive.jsonl").open(encoding="utf8") as raw:
            next(raw)
            drive = json.loads(next(raw))
            drive["starts"][1] = 0
            with self.assertRaises(AssertionError):
                cell_history.paced(drive)
        sizes = {(x, z): n for x, z, n in header["cells"]}
        for field in ("removed", "changed", "cells"):
            wrong = dict(row, history=dict(row["history"], **{field: row["history"][field] - 1}))
            with self.assertRaises(AssertionError):
                cell_history.check_history(wrong, sizes, 10000)
        row["events"][1][3] -= 1
        with self.assertRaises(AssertionError):
            cell_history.check_history(row, sizes, 10000)
        row["commits"][1]["append_ns"] = row["events"][1][5] + 1
        with self.assertRaises(AssertionError):
            cell_history.measure(row)

    def test_cell_progress_trials(self):
        path = EVIDENCE / "cells-batch.jsonl"
        meta, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
        for stamp in ["journal", "journal-fix", "borrow"]:
            path = EVIDENCE / f"cells-{stamp}.jsonl"
            groups, paced = cell_route.verify(path)
            self.assertEqual([len(g) for g in groups], [5, 5])
            self.assertEqual(len(paced), 10)
            head, *tests = map(json.loads, path.read_text(encoding="utf8").splitlines())
            self.assertEqual(head, dict(meta, binaries=head["binaries"]))
            self.assertEqual(meta["binaries"][1], head["binaries"][0])
            self.assertEqual(rows[10]["images"], tests[10]["images"])
            for r in tests:
                self.assertEqual(r["source"], rows[0]["source"])
                if not r["images"]:
                    cell_commit.stages(r)
                if r["hits"] == 9985:
                    self.assertEqual(r["world"], rows[0]["world"])
            meta = head
        drives = [EVIDENCE / f"cell-save-drive-{i}.json" for i in range(1, 6)]
        for sample in cell_commit.series(path, drives):
            self.assertEqual(sample["over_budget"], len(sample["over_steps"]))
            self.assertEqual(sample["deadline_misses"], len(sample["misses"]))
        motion = EVIDENCE / "cell-motion-save.json"
        cell_motion.verify(motion, EVIDENCE / "cell-motion-local.json")
        before = json.loads((EVIDENCE / "cell-motion-batch.json").read_text(encoding="utf8"))
        after = json.loads(motion.read_text(encoding="utf8"))
        self.assertEqual(before["rain"], after["rain"])
        for a, b in zip(before["runs"], after["runs"], strict=True):
            self.assertEqual(a["frames"], b["frames"])

    def test_cell_save_journeys(self):
        measured = json.loads((EVIDENCE / "cell-save-journey.json").read_text(encoding="utf8"))
        repeat = json.loads((EVIDENCE / "cell-save-repeat.json").read_text(encoding="utf8"))
        self.assertEqual(measured["binary"], repeat["binary"])
        self.assertEqual(len(list(cell_journey.samples(repeat))), 5)
        self.assertTrue({tuple(r[0] for r in trial) for trial in measured["runs"]}.isdisjoint(
            tuple(r[0] for r in trial) for trial in repeat["runs"]))
        results = list(cell_journey.samples(measured))
        self.assertEqual(len(results), 5)
        measured["runs"][0] = measured["runs"][1]
        with self.assertRaises(AssertionError):
            list(cell_journey.samples(measured))

    def test_streamed_project_trials(self):
        data = json.loads((EVIDENCE / "cell-packages.json").read_text(encoding="utf8"))
        grid = json.loads((EVIDENCE / "cell-packages-grid.json").read_text(encoding="utf8"))
        before = json.loads((EVIDENCE / "cell-packages.before.json").read_text(encoding="utf8"))
        cell_packages.verify(grid)
        self.assertEqual(grid["trials"][0]["stats"]["bytes_read"], 28_584_650)
        self.assertEqual(grid["sha256"][0], before["sha256"][0])
        self.assertEqual(len(cell_packages.paired(before, data)), 9)
        self.assertEqual(data["offset_metres"], 0.1)
        prior = json.loads((EVIDENCE / "cell-static.before.json").read_text(encoding="utf8"))
        final = json.loads((EVIDENCE / "cell-static.json").read_text(encoding="utf8"))
        self.assertEqual(data["sha256"][0], prior["sha256"][0])
        self.assertEqual(len(cell_packages.paired(prior, final)), 9)
        self.assertEqual(final["trials"][0]["stats"]["bytes_read"], 30_188_450)
        groups = cell_packages.verify(data)
        self.assertEqual(len(groups), 9)
        for (source, workers), trials in groups.items():
            self.assertEqual(len(trials), 5)
            for trial in trials:
                stats = trial["stats"]
                self.assertGreater(stats["bytes_read"], 28_584_650)
                self.assertEqual(stats["peak_slots"], 12)
                self.assertEqual(stats["peak_entities"], 1536)
                self.assertGreater(trial["peak_ws"], stats["peak_source_bytes"])
                self.assertEqual(stats["lock_wait_ns"] > 0, source == "archive")
                self.assertGreaterEqual(stats["commit_ns"], sum(r[2] for r in trial["events"]))
                self.assertGreaterEqual(stats["wait_ns"], sum(r[1] for r in trial["events"]))
        data["trials"][1]["stats"]["bytes_read"] += 1
        with self.assertRaises(ValueError):
            cell_packages.verify(data)

    def test_cell_package_frames(self):
        data = json.loads((EVIDENCE / "cell-frames.json").read_text(encoding="utf8"))
        trip, restart = data["travel"], data["reload"]
        self.assertEqual(trip["gpu"], restart["gpu"])
        self.assertEqual(trip["save"], restart["save"])
        self.assertEqual(len(trip["frames"]), 8)
        self.assertEqual(len(restart["frames"]), 2)
        self.assertEqual(trip["frames"][4], trip["frames"][6])
        self.assertEqual(trip["frames"][6:8], restart["frames"])
        self.assertEqual(trip["frames"][0], trip["frames"][7])
        stages = json.loads((EVIDENCE / "cell-restore.json").read_text(encoding="utf8"))
        self.assertEqual(len({row["source_sha256"] for row in stages}), 1)
        self.assertEqual(len({row["player_sha256"] for row in stages}), 3)
        self.assertEqual([row["pixels"] for row in stages], [[335629, 618776], [261, 261], [0, 0]])
        self.assertEqual(stages[-1]["player_sha256"], data["files"]["xgc-player.exe"])
        final = json.loads((EVIDENCE / "cell-static-frames.json").read_text(encoding="utf8"))
        for key in ("travel", "reload", "changed_pixels"):
            self.assertEqual(data[key], final[key])
        self.assertEqual(set(stages[-1]["frames"].values()), {trip["frames"][4]})
        changes = data["changed_pixels"]
        self.assertEqual(changes["identity"][:2], [0, 0])
        self.assertGreater(changes["identity"][2], 0)
        self.assertGreater(min(changes["unshadowed"]), 0)

    def test_town_programs(self):
        data = json.loads((EVIDENCE / "cell-town.json").read_text(encoding="utf8"))
        groups = cell_town.verify(data)
        self.assertEqual(len(groups), 4)
        self.assertTrue(all(len(rows) == 5 for rows in groups.values()))
        trial = groups["archive", "after"][0]
        for row, key, value in [(trial["surfaces"][1][2], "pipeline_us", 33),
                                (trial["surfaces"][0][2], "decoded_layers", 6),
                                (trial["travel"][2], 4, "0" * 64), (trial["travel"][3], 10, 0)]:
            previous, row[key] = row[key], value
            with self.assertRaises(ValueError):
                cell_town.verify(data)
            row[key] = previous
        screenshots = json.loads((EVIDENCE / "cell-town-frames.json").read_text(encoding="utf8"))
        self.assertEqual(screenshots["native"], screenshots["archive"])
        self.assertEqual(screenshots["files"]["Portico.xgpak"], data["sha256"]["archive"])
        short = json.loads((EVIDENCE / "cell-town-restore.json").read_text(encoding="utf8"))
        prior = json.loads((EVIDENCE / "cell-static-frames.json").read_text(encoding="utf8"))
        self.assertEqual(short["files"]["xgc-player.exe"], screenshots["files"]["xgc-player.exe"])
        for key in ("changed_pixels", "travel", "reload"):
            self.assertEqual(short[key], prior[key])
        self.assertEqual(screenshots["steps"], [1, *range(25, 42), 80, 209, 273, 481, 561, 769, 897, 1105, 1249])
        self.assertEqual(screenshots["native"]["gpu"], trial["adapter"][:1] + ["Vulkan", "NVIDIA", trial["adapter"][1]])
        trip = screenshots["native"]["png"]
        self.assertEqual(len(trip), len(screenshots["steps"]))
        self.assertEqual(trip[0], trip[-1])
        for mode in ("identity", "normal"):
            self.assertEqual(screenshots[mode][:2], [0, 0])
            self.assertGreater(min(screenshots[mode][2:]), 0)
        self.assertGreater(min(screenshots["shadow"]), 0)

    def test_presented_town(self):
        data = json.loads((EVIDENCE / "cell-town.json").read_text(encoding="utf8"))
        screen = json.loads((EVIDENCE / "cell-town-window.json").read_text(encoding="utf8"))
        self.assertEqual(screen["sha256"][1], data["sha256"]["archive"])
        self.assertEqual(len(town_window.verify(screen)), 5)
        for row in screen["runs"]:
            self.assertEqual(row["cells"]["bytes_read"], data["trials"][0]["cells"]["bytes_read"])
            self.assertEqual(row["state"], data["trials"][0]["travel"][-1][3])

    def test_town_render_phases(self):
        base, data = [json.loads((EVIDENCE / name).read_text(encoding="utf8"))
                      for name in ("cell-town-window.json", "cell-town-phases.json")]
        self.assertEqual(data["sha256"][1], base["sha256"][1])
        results = town_window.verify(data)
        for original, run, result in zip(base["runs"], data["runs"], results, strict=True):
            self.assertEqual(run["gpu"], original["gpu"])
            self.assertEqual(run["state"], original["state"])
            self.assertEqual(run["cells"]["bytes_read"], original["cells"]["bytes_read"])
            self.assertEqual(len(result["scene_p99_ms"]), 7)
            self.assertEqual(result["tail_count"], 13)
            at = next(i for i, row in enumerate(run["frames"]) if row[2] < 25 <= row[3])
            self.assertEqual(result["crossing_scene_ms"][0], round(run["scene_parts"][at][0]/1e6, 4))
            ends = [frame[1] for frame in run["frames"]]
            tail = sorted(range(1, len(ends)), key=lambda i: ends[i-1]-ends[i])[:13]
            self.assertEqual(result["tail_acquire_over_10ms"], sum(
                run["stages"][i][0] > 10_000_000 for i in tail))
            self.assertEqual(sum(result["tail_scene_ns"]), sum(run["stages"][i][2] for i in tail))
        data["runs"][0]["scene_parts"][1][0] += 1
        with self.assertRaisesRegex(ValueError, "七段"):
            town_window.verify(data)
        del data["runs"][0]["scene_parts"]
        with self.assertRaisesRegex(ValueError, "计时模式"):
            town_window.verify(data)

    def test_town_devices(self):
        first, data = [json.loads((EVIDENCE / name).read_text(encoding="utf8"))
                       for name in ("cell-town-window.json", "cell-town-device.json")]
        self.assertEqual(first["sha256"][1], data["sha256"][1])
        for reference, run, result in zip(first["runs"], data["runs"], town_window.verify(data), strict=True):
            self.assertEqual(reference["state"], run["state"])
            self.assertEqual(reference["gpu"], run["gpu"])
            self.assertEqual(reference["cells"]["bytes_read"], run["cells"]["bytes_read"])
            passes = run["devices"]["pass_ns"]
            self.assertGreater(len(passes)*8, 8192)
            self.assertEqual(len(passes), result["draws"])
            self.assertGreater(result["devices"]["cpu_ms"], 0)
            self.assertEqual(result["devices"]["over_budget"], sum(
                (max(t[1] for t in row) - min(t[0] for t in row))*60 > 10**9 for row in passes[1:]))
        first = data["runs"][0]["devices"]
        passes = first["pass_ns"]
        for index in (512, 1024):
            old, passes[index] = passes[index], passes[0]
            with self.assertRaisesRegex(ValueError, "设备帧顺序"):
                town_window.verify(data)
            passes[index] = old
        first["submit_ns"][4][0] = 10**10
        with self.assertRaisesRegex(ValueError, "提交时间"):
            town_window.verify(data)

    def test_town_reuse_with_same_surface_and_models(self):
        def read(name):
            return json.loads((EVIDENCE / f"cell-town{name}.json").read_text(encoding="utf8"))
        base, stages, real = read(""), read("-reuse"), read("-real")
        groups = town_reuse.verify(stages)
        for k in ("before", "after", "archive"):
            self.assertEqual(stages["sha256"][k], real["sha256"][k])
        for k in ("native", "archive"):
            self.assertEqual(stages["sha256"][k], base["sha256"][k])
        self.assertEqual(stages["trials"][0]["travel"], base["trials"][0]["travel"])
        state = base["trials"][0]["travel"][-1][3]
        nbytes = base["trials"][0]["cells"]["bytes_read"]
        gpu = real["trials"][0]["run"]["gpu"]
        self.assertEqual(real["trials"][0]["run"]["cells"]["bytes_read"], nbytes)
        self.assertEqual(stages["trials"][0]["cells"]["bytes_read"], nbytes)
        self.assertEqual(town_reuse.comparison([2, 10, 6], [1, 9, 9]), (-10., 2))
        suffixes = ("-device", "-models", "-columns", "-sky")
        for version, suffix in zip(town_reuse.VERSIONS, suffixes, strict=True):
            d = read(suffix)
            self.assertEqual(d["sha256"], [stages["sha256"][version], real["sha256"]["archive"]])
            results = town_window.verify(d)
            self.assertEqual(len(results), 5)
            for run, stats in zip(d["runs"], results, strict=True):
                self.assertIn("devices", stats)
                self.assertEqual(run["gpu"], gpu)
                self.assertEqual(run["state"], state)
                self.assertEqual(run["cells"]["bytes_read"], nbytes)
            for source in ("native", "archive"):
                self.assertEqual(len(groups[source, version]), 6)
        windows = town_reuse.verify_window(real)
        self.assertEqual(len(windows["after"]), 5)
        for trial in real["trials"]:
            row = windows[trial["version"]][trial["iteration"]]
            run = trial["run"]
            repeated = [i for i, f in enumerate(run["frames"]) if i > 1 and f[2] == f[3]]
            self.assertEqual(row["repeat_after_acquire_over_10ms"], sum(
                run["stages"][i-1][0] > 10_000_000 for i in repeated))
            self.assertLessEqual(row["repeat_after_acquire_over_10ms"], row["acquire_over_10ms"])
        self.assertEqual(real["trials"][0]["run"]["state"], state)
        stages["trials"][1]["surfaces"][1][2]["pipeline_us"] = 100
        with self.assertRaisesRegex(ValueError, "编译和上传"):
            town_reuse.verify(stages)
        real["trials"][1]["version"] = "before"
        with self.assertRaisesRegex(ValueError, "实窗顺序"):
            town_reuse.verify_window(real)

    def test_town_png_verification_rejects_other_package_and_modified_image(self):
        frames = json.loads((EVIDENCE / "cell-town-frames.json").read_text(encoding="utf8"))
        package = frames["files"]["Portico.xgpak"]
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            with self.assertRaisesRegex(ValueError, "独立包不符"):
                town_reuse.check_pictures(root, frames, "0"*64)
            first = root / "native-0-before"
            first.mkdir()
            (first / "1.png").write_bytes(b"broken")
            with self.assertRaisesRegex(ValueError, "画面变化"):
                town_reuse.check_pictures(root, frames, package)

    def test_town_slow_redraws_match_other_runs_at_the_same_step(self):
        def read(name):
            return json.loads((EVIDENCE / name).read_text(encoding="utf8"))["trials"]
        events = read("cell-packages.json")[0]["events"]
        self.assertEqual(sorted(town_cadence.route_crossings()), [x[0]+1 for x in events])
        trials = read("cell-town-cadence.json")
        stats = town_cadence.matched_tail(trials)
        self.assertEqual((stats["total"], stats["paired"], stats["missing"], stats["three"]),
                         (6242, 65, 0, 1))
        self.assertEqual((stats["crossing"], stats["following"], stats["unique"]), (27, 14, 62))
        self.assertEqual(stats["repeated"], [25, 729, 777])
        self.assertEqual(stats["slower"], [65, 43, 65, 65, 65, 59, 63, 13])
        self.assertEqual(stats["tail_ms"][4], 10.3134)
        self.assertEqual(stats["control_ms"][4], 2.2991)
        with self.assertRaisesRegex(ValueError, "五轮"):
            town_cadence.matched_tail(trials[:-4])

    def test_town_device_phases_at_matching_steps(self):
        def read(name):
            return json.loads((EVIDENCE / name).read_text(encoding="utf8"))
        data = read("cell-town-cadence.json")
        probe = read("cell-town-deadline.json")
        groups = town_cadence.device_groups(data, probe)
        all_rows = groups["全部"]
        self.assertEqual([row["paired"] for row in groups.values()], [65, 21, 23, 21])
        self.assertEqual((all_rows["missing"], all_rows["three"]), (0, 0))
        self.assertEqual(all_rows["对照"]["线程百万周期"], (35.2758, 8.0593, 65))
        self.assertEqual(all_rows["对照"]["设备跨度"], (2.8568, 2.3042, 54))
        self.assertEqual(groups["后一步"]["对照"]["上传"], (0.8764, 0.1615, 22))
        for row in town_window.verify(probe):
            self.assertEqual((row["repeat"], row["catchup"]), (0, 0))
        older = town_cadence.device_groups(data, read("cell-town-sky.json"))["全部"]
        self.assertEqual((older["paired"], older["missing"]), (52, 13))
        probe["sha256"][1] = "0"*64
        with self.assertRaisesRegex(ValueError, "同一个单文件包"):
            town_cadence.device_groups(data, probe)

    def test_town_batches_after_an_origin_change(self):
        def read(name):
            return json.loads((EVIDENCE / "cell-town-batches" / name).read_text(encoding="utf8"))
        data, trace, windows = (read(name) for name in ("offline.json", "trace.json", "window.json"))
        totals, groups, real = town_batches.verify(data, trace, windows)
        self.assertEqual(totals["before"], [157, 180864, 958, 958, 17362944, 11575296])
        self.assertEqual(totals["after"], [79, 91008, 482, 482, 8736768, 5824512])
        self.assertEqual(town_batches.entry_cost(groups["native", "after"])[:3], (7.41, 3.015, 1.295))
        self.assertEqual(town_batches.entry_cost(groups["archive", "after"])[:3], (6.8038, 2.854, 1.262))
        older = json.loads((EVIDENCE / "cell-town-reuse.json").read_text(encoding="utf8"))
        for source in ("native", "archive"):
            self.assertEqual(data["sha256"][source], older["sha256"][source])
            for version in ("before", "after"):
                self.assertEqual(len(groups[source, version]), 5)
                self.assertEqual(len(real[version]), 5)
        self.assertEqual(older["trials"][0]["travel"], data["trials"][0]["travel"])
        trace["after"][25][9] += 64
        with self.assertRaisesRegex(ValueError, "第 26 步提取"):
            town_batches.verify_trace(trace, data["sha256"])

    def test_town_predicted_maps_match_entry_and_window(self):
        folder = EVIDENCE / "cell-town-maps"
        data, windows = (json.loads((folder / name).read_text(encoding="utf8"))
                         for name in ("offline.json", "window.json"))
        earlier = json.loads((EVIDENCE / "cell-town-batches/offline.json").read_text(encoding="utf8"))
        groups, _ = town_maps.verify(data, windows)
        probe = json.loads((folder / "devices.json").read_text(encoding="utf8"))
        slow = town_maps.verify_devices(windows, probe)
        self.assertEqual([v["paired"] for v in slow.values()], [65, 29, 0, 36])
        self.assertEqual(slow["换区"]["对照"]["设备跨度"], (2.6726, 2.5881, 17))
        probe["sha256"][0] = windows["sha256"]["before"]
        with self.assertRaisesRegex(ValueError, "播放器"):
            town_maps.verify_devices(windows, probe)
        self.assertEqual(data["sha256"]["before"], earlier["sha256"]["after"])
        self.assertEqual(data["trials"][0]["travel"], earlier["trials"][0]["travel"])
        for source in ("native", "archive"):
            self.assertEqual(data["sha256"][source], earlier["sha256"][source])
            trials = groups[source, "after"]
            self.assertEqual(len(trials), 5)
            self.assertEqual([town_maps.hits(t["surfaces"][1][2]) for t in trials], [3]*5)
        self.assertEqual([town_maps.hits(t["run"]["last_material"]) for t in windows["trials"]
                          if t["version"] == "after"], [3]*5)
        last = next(t["run"]["last_material"] for t in windows["trials"] if t["version"] == "after")
        last["prefetched_source_bytes"] += 1
        with self.assertRaisesRegex(ValueError, "命中"):
            town_maps.verify(data, windows)

    def test_town_sky_pipeline_tracks_the_hdr_scene(self):
        root = EVIDENCE / "cell-town-sky-target"
        def read(name):
            return json.loads((root / (name + ".json")).read_text(encoding="utf8"))
        data, window = read("offline"), read("window")
        probes = {k: read(k) for k in ("before", "after")}
        groups, _, devices = town_sky.verify(data, window, probes)
        old = json.loads((EVIDENCE / "cell-town-maps/offline.json").read_text(encoding="utf8"))
        self.assertEqual(data["trials"][0]["travel"], old["trials"][0]["travel"])
        for source in ("native", "archive"):
            self.assertEqual(data["sha256"][source], old["sha256"][source])
            for version, expected in (("before", 2498), ("after", 1)):
                self.assertEqual([t["sky_builds"] for t in groups[source, version]], [expected]*5)
        for name, probe in probes.items():
            self.assertEqual(len(probe["runs"]), 5)
            self.assertEqual(devices[name]["全部"]["paired"], 65)
            self.assertEqual([r["last_material"]["prefetched_layers"] for r in probe["runs"]], [3]*5)
        self.assertEqual(devices["after"]["换区"]["paired"], 64)
        self.assertEqual(devices["after"]["换区"]["对照"]["阴影"], (3.1753, 0.6542, 57))
        self.assertEqual([r["run"]["last_material"]["prefetched_layers"] for r in window["trials"]], [3]*10)
        self.assertEqual([t["surfaces"][1][2]["prefetched_layers"] for t in groups["archive", "after"]],
                         [2, 3, 2, 3, 3])
        bad = probes["before"]["runs"][0]
        bad["devices"]["sky_builds"][1][1] = "Bgra8UnormSrgb"
        with self.assertRaisesRegex(ValueError, "顺序"):
            town_sky.events(bad, "before")
        bad = probes["after"]["runs"][0]
        bad["devices"]["batches"][1][0] += 1
        with self.assertRaisesRegex(ValueError, "重建"):
            town_sky.events(bad, "after")
        window["trials"][1]["run"]["sky_builds"] += 1
        with self.assertRaisesRegex(ValueError, "窗口天空"):
            town_sky.verify(data, window, probes)

    def test_town_shadow_rebuilds_keep_the_route_and_cover_submissions(self):
        root = EVIDENCE / "cell-town-rigid"

        def read(name):
            return json.loads((root / (name + ".json")).read_text(encoding="utf8"))

        data, window = read("offline"), read("window")
        probes = {k: read(k) for k in ("before", "after")}
        _, _, stats = town_shadow.verify(data, window, probes)
        old = json.loads((EVIDENCE / "cell-town-sky-target/offline.json").read_text(encoding="utf8"))
        self.assertEqual(data["trials"][0]["travel"], old["trials"][0]["travel"])
        for source in ("native", "archive"):
            self.assertEqual(data["sha256"][source], old["sha256"][source])
        for name, probe in probes.items():
            self.assertEqual(len(stats[name]["rebuilt"]), 5)
            for run in probe["runs"]:
                batches = run["devices"]["batches"]
                self.assertEqual(sum(b[3] for b in batches), 79*1152*64)
        self.assertEqual(stats["before"]["slow"]["paired"], 60)
        self.assertEqual(stats["after"]["slow"]["paired"], 46)
        bad = probes["before"]["runs"][0]
        d = bad["devices"]
        d["shadow_ns"][0][-1] = d["submit_ns"][0][0]-1
        with self.assertRaisesRegex(ValueError, "提交"):
            town_shadow.check_shadow(bad)
        bad = probes["after"]["runs"][0]
        bad["devices"]["shadow_ns"][0][1] = bad["scene_parts"][0][2]+1
        with self.assertRaisesRegex(ValueError, "外层"):
            town_shadow.check_shadow(bad)
        bad["devices"]["shadow_labels"].reverse()
        with self.assertRaisesRegex(ValueError, "顺序"):
            town_shadow.check_shadow(bad)

    def test_packed_town_preserves_route_and_shadow_work(self):
        old = EVIDENCE / "cell-town-rigid"
        root = EVIDENCE / "cell-town-packed"

        def read(path):
            return json.loads(path.read_text(encoding="utf8"))

        data, window = read(root / "offline.json"), read(root / "window.json")
        probes = dict(before=read(old / "before.json"), after=read(root / "after.json"))
        _, windows, stats = town_shadow.verify(data, window, probes)
        original = read(old / "offline.json")
        for key in ("native", "archive", "before"):
            self.assertEqual(data["sha256"][key], original["sha256"][key])
        self.assertNotEqual(data["sha256"]["after"], original["sha256"]["after"])
        self.assertEqual(data["trials"][0]["travel"], original["trials"][0]["travel"])
        for name, probe in probes.items():
            self.assertEqual(len(stats[name]["rebuilt"]), 5)
            self.assertEqual(len(windows[name]), 5)
            for run in probe["runs"]:
                batches = run["devices"]["batches"]
                self.assertEqual(sum(b[3] for b in batches), 79*1152*64)
        probes["before"]["sha256"][0] = data["sha256"]["after"]
        with self.assertRaisesRegex(ValueError, "播放器"):
            town_shadow.verify(data, window, probes)

    def test_town_fixed_step_deadlines_follow_acquisition(self):
        template = json.loads((EVIDENCE / "cell-town-real.json").read_text(encoding="utf8"))
        data = json.loads((EVIDENCE / "cell-town-cadence.json").read_text(encoding="utf8"))
        self.assertEqual(data["sha256"]["archive"], template["sha256"]["archive"])
        expected = template["trials"][0]["run"]
        first = data["trials"][0]["run"]
        for key in ("state", "gpu"):
            self.assertEqual(first[key], expected[key])
        self.assertEqual(first["cells"]["bytes_read"], expected["cells"]["bytes_read"])
        pilot = json.loads((EVIDENCE / "cell-town-clock.json").read_text(encoding="utf8"))
        self.assertEqual(pilot["sha256"], [data["sha256"][k] for k in ("before", "archive")])
        for delayed, run in zip((False, True), pilot["runs"], strict=True):
            stats = town_window.summary(run)
            timing = town_cadence.cadence(run, delayed, False)
            self.assertEqual(run["state"], expected["state"])
            self.assertEqual(stats["repeat"], timing["repeated"])
            self.assertGreater(timing["too_early"], 0)
            if delayed:
                self.assertGreater(stats["repeat"], 0)
        groups = town_cadence.verify(data)
        for mode in ("normal", "delay"):
            for version in ("before", "after"):
                samples = groups[mode][version]
                self.assertEqual(len(samples), 5)
                for result in samples:
                    t = result["timing"]
                    self.assertEqual(bool(t["delay_ms"]), mode == "delay")
                    self.assertGreater(t["wakes"], 0)
                    if version == "after":
                        self.assertEqual((t["too_early"], t["offset_ms"][-1]), (0, 0))
                    else:
                        self.assertGreater(t["offset_ms"][-1], 0)
        with self.assertRaisesRegex(ValueError, "定时提前"):
            town_cadence.cadence(first, False, True)
        candidate = data["trials"][1]["run"]
        candidate["cadence"]["rows"][5][4] -= 1
        with self.assertRaisesRegex(ValueError, "定时提前"):
            town_cadence.cadence(candidate, False, True)
        first["cadence"]["rows"][5][3] += 1
        with self.assertRaisesRegex(ValueError, "剩余时间"):
            town_cadence.cadence(first, False, False)
        with self.assertRaisesRegex(ValueError, "压力档"):
            town_cadence.cadence(first, True, False)

    def test_save_worker_trials(self):
        base, paired = [json.loads((EVIDENCE / name).read_text(encoding="utf8"))
                        for name in ("save-split.json", "save-worker.json")]
        self.assertEqual(base["binaries"], paired["binaries"][:1])
        self.assertEqual(len(paired["binaries"]), 2)
        self.assertEqual(base["trials"][0]["slots"], paired["trials"][0]["slots"])
        for data in (base, paired):
            groups = save_phases.verify(data)
            for mode in save_phases.MODES:
                self.assertEqual(len(groups[mode][0]), 5)
                for stats, _, _ in groups[mode][0]:
                    self.assertEqual(stats["queue"], [0., 0., 0.])
                    self.assertGreater(stats["sync"][0], 0)
        for group in groups.values():
            for stats, _, _ in group[1]:
                self.assertGreater(stats["queue"][0], 0)
                self.assertLess(stats["frame"][0], stats["ready"][0])
        final = json.loads((EVIDENCE / "save-final.json").read_text(encoding="utf8"))
        self.assertEqual(len(final["binaries"]), 2)
        self.assertEqual(base["binaries"], final["binaries"][:1])
        self.assertNotEqual(paired["binaries"][1], final["binaries"][1])
        self.assertEqual(base["trials"][0]["slots"], final["trials"][0]["slots"])
        for group in save_phases.verify(final).values():
            for stats, _, _ in group[1]:
                self.assertGreater(stats["queue"][0], 0)
                self.assertLess(stats["frame"][0], stats["ready"][0])
        trial = paired["trials"][1]
        trial["slots"][0] = "0" * 64
        with self.assertRaises(AssertionError):
            save_phases.verify(paired)
        trial["stages"][0][2]["write"]["sync_ns"] = 10**11
        with self.assertRaises(AssertionError):
            save_phases.trial_stats(trial)

    def test_save_player_window(self):
        disks = [json.loads((EVIDENCE / f"save-play-{drive}.json").read_text(encoding="utf8"))
                 for drive in ("hdd", "ssd")]
        self.assertEqual(disks[0]["binaries"], disks[1]["binaries"])
        pilot = json.loads((EVIDENCE / "save-pilot.json").read_text(encoding="utf8"))
        self.assertEqual(pilot["binary"], disks[0]["binaries"][0])
        for raw, measured in zip(pilot["runs"], (disks[0], disks[0], disks[1], disks[1]), strict=True):
            self.assertEqual(raw["volume"], measured["runs"][0]["volume"])
            matches = [r for r in measured["runs"] if r["interval"] == raw["interval"]]
            self.assertEqual(raw["digest"], matches[0]["digest"])
            self.assertEqual(save_window.metrics(raw)["overlap"], 0)
        self.assertEqual([r["interval"] for r in pilot["runs"]], [30, 3, 30, 3])
        self.assertNotEqual(disks[0]["runs"][0]["volume"], disks[1]["runs"][0]["volume"])
        for data in disks:
            groups = save_window.verify(data)
            for row in data["runs"]:
                step, length, times = save_window.movement_tail(row)
                self.assertGreater(step, 60)
                self.assertAlmostEqual(length, sum(times.values()))
                self.assertEqual(length, save_window.metrics(row)["movement_p99"])
            for variants in groups.values():
                self.assertEqual(list(map(len, variants)), [5, 5])
                self.assertFalse(any(row["overlap"] for row in variants[0]))
        self.assertEqual([r["digest"] for r in disks[0]["runs"]],
                         [r["digest"] for r in disks[1]["runs"]])
        runs = disks[0]["runs"]
        candidate = [r for r in runs if r["program"] == 1 and r["interval"] == 3]
        self.assertTrue(any(save_window.metrics(r)["overlap"] for r in candidate))
        for key in ("writes", "stages"):
            entry = runs[0][key].pop()
            with self.assertRaises((AssertionError, ValueError)):
                save_window.verify(disks[0])
            runs[0][key].append(entry)
        runs[0]["frames"][0][4] = True
        with self.assertRaises(AssertionError):
            save_window.verify(disks[0])

    def test_save_player_package(self):
        before, after = [json.loads((EVIDENCE / f"{name}-dawnline.json").read_text(encoding="utf8"))
                         for name in ("cell-save", "save-worker")]
        self.assertTrue(after["gpu"])
        self.assertEqual(len(after["artifacts_sha256"]), 20)
        names = list(after["artifacts_sha256"])
        self.assertEqual(sum(k.endswith(".png") for k in names), 4)
        self.assertEqual(sum(k.endswith(".hud.txt") for k in names), 4)
        self.assertEqual(sum(k.endswith("/trace.txt") for k in names), 12)
        self.assertEqual(sum(bool(r["save_sha256"]) for r in after["runs"].values()), 11)
        for key in ("package", "runs", "artifacts_sha256"):
            self.assertEqual(before[key], after[key])

    def test_save_window_exit(self):
        data = json.loads((EVIDENCE / "save-exit.json").read_text(encoding="utf8"))
        self.assertEqual(set(data["files"]), {"Dawnline.exe", "Dawnline.xgpak"})
        self.assertTrue(all(len(bytes.fromhex(d)) == 32 for d in data["files"].values()))
        self.assertEqual(data["runs"], {language: [1, 2, 2, 3, 0]
                                        for language in ("zh-CN", "zh-TW", "en", "ja", "ko", "ru")})

    def test_cell_save_game_package(self):
        a, b = [json.loads((EVIDENCE / f"{name}-dawnline.json").read_text(encoding="utf8"))
                for name in ("cells", "cell-save")]
        self.assertTrue(b["gpu"])
        self.assertEqual(a["package"], b["package"])
        self.assertEqual(len(b["artifacts_sha256"]), 20)
        self.assertEqual(a["artifacts_sha256"], b["artifacts_sha256"])
        self.assertEqual(set(a["runs"]), set(b["runs"]))
        self.assertEqual(len(b["runs"]), 12)
        self.assertEqual(sum(r["steps"] for r in b["runs"].values()), 2392)
        for name, trial in b["runs"].items():
            prior = a["runs"][name]
            self.assertEqual(prior, dict(trial, save_sha256=prior["save_sha256"]))
            if name == "walk":
                self.assertIsNone(trial["save_sha256"])
            else:
                self.assertEqual(len(bytes.fromhex(trial["save_sha256"])), 32)
                self.assertNotEqual(prior["save_sha256"], trial["save_sha256"])

    def test_cell_commit_series(self):
        base = EVIDENCE / "cells-columns.jsonl"
        before = EVIDENCE / "cell-profile-drive.json"
        pre = cell_route.verify_drive(before, base)
        raw = json.loads(before.read_text(encoding="utf8"))
        steps, worst, events = cell_commit.stages(raw)
        self.assertEqual(pre["commit_us"], steps["commit_ns"])
        self.assertIn(7233, events)
        self.assertEqual(events[worst]["commit_ns"], max(e["commit_ns"] for e in events.values()))
        raw["commits"][1]["append_ns"] = raw["events"][1][5] + 1
        with self.assertRaises(AssertionError):
            cell_commit.stages(raw)

        paired = EVIDENCE / "cells-batch.jsonl"
        meta, *rows = map(json.loads, paired.read_text(encoding="utf8").splitlines())
        control, *reference = map(json.loads, base.read_text(encoding="utf8").splitlines())
        self.assertEqual(meta["cells"], control["cells"])
        self.assertEqual(meta["index_sha256"], control["index_sha256"])
        for r in rows:
            self.assertEqual(r["source"], reference[0]["source"])
            if not r["images"]:
                cell_commit.stages(r)
        self.assertEqual(rows[10]["images"], reference[10]["images"])
        self.assertEqual(len(rows), 22)
        blocks = [EVIDENCE / f"cell-confirm-{i}.jsonl" for i in range(1, 5)]
        values = cell_commit.confirmation(paired, blocks)
        self.assertEqual(len(values["commit"]), 20)
        self.assertTrue(all(len(v) == 20 and min(min(pair) for pair in v) > 0 for v in values.values()))
        with self.assertRaises(AssertionError):
            cell_commit.confirmation(paired, blocks[:2] * 2)

        paths = [EVIDENCE / f"cell-batch-drive-{i}.json" for i in range(1, 6)]
        for trial in cell_commit.series(paired, paths):
            self.assertEqual(trial["over_budget"], len(trial["over_steps"]))
            self.assertEqual(trial["commit_us"][1], trial["stages_ns"]["commit_ns"] / 1000)
        with self.assertRaises(AssertionError):
            cell_commit.series(paired, [paths[0]] * 5)

    def test_cell_hierarchy_repeats(self):
        raw = (EVIDENCE / "cell-hierarchy-repeat.txt").read_text(encoding="utf8").splitlines()
        self.assertEqual(len(raw), 31)
        self.assertTrue(raw[0].startswith("sha256=") and len(bytes.fromhex(raw[0][7:])) == 32)
        control = (EVIDENCE / "cell-batch-regression.txt").read_text(encoding="utf8").splitlines()
        signatures = [line.split(" ns=")[0] for line in control if line.startswith("grid count=")]
        self.assertEqual(len(signatures), 2)
        times = [[], []]
        for i in range(10):
            self.assertEqual(raw[1 + i * 3], f"trial={i + 1}")
            for mode, signature in enumerate(signatures):
                row, data = raw[2 + i * 3 + mode].split(" ns=")
                self.assertEqual(row, signature)
                samples = sorted(json.loads(data))
                self.assertEqual(len(samples), 100)
                self.assertGreater(samples[0], 0)
                times[mode].append(samples[98])
        self.assertEqual(list(map(median, times)), [163700, 356800])

    def test_cell_motion(self):
        examples = EVIDENCE.parents[1] / "crates" / "xgc-render" / "examples"
        for name, expected in ANCHORED.items():
            text = (examples / name).read_text(encoding="utf8")
            self.assertEqual(expected, [hashlib.sha256(text.replace("\n", eol).encode()).hexdigest()
                                        for eol in ("\n", "\r\n")])
            self.assertTrue(set(expected).isdisjoint(LOCAL[name]))
        path = EVIDENCE / "cell-motion-world.json"
        cell_motion.verify(path, EVIDENCE / "cell-motion-local.json")
        control = json.loads(path.read_text(encoding="utf8"))
        batch = EVIDENCE / "cell-motion-batch.json"
        cell_motion.verify(batch, EVIDENCE / "cell-motion-local.json")
        candidate = json.loads(batch.read_text(encoding="utf8"))
        self.assertEqual(control["rain"], candidate["rain"])
        for a, b in zip(control["runs"], candidate["runs"], strict=True):
            self.assertEqual(a["frames"], b["frames"])
        run = control["runs"][1]
        run["frames"][16]["origin"]["x"] -= 1
        with self.assertRaises(AssertionError):
            cell_motion.sequence(run, (782, -781), 0, True)

    def test_paced_full_cell_route(self):
        path = EVIDENCE / "cells-drive.json"
        summary = cell_route.verify_drive(path, EVIDENCE / "cells-columns.jsonl")
        self.assertGreaterEqual(summary["last_start_ms"], 166399.999)
        self.assertGreater(summary["commit_us"][0], 0)

    def test_existing_game_after_cell_exchange(self):
        before, after = [json.loads((EVIDENCE / f"{name}-dawnline.json").read_text(encoding="utf8"))
                         for name in ("origin", "cells")]
        self.assertTrue(after["gpu"])
        self.assertEqual(len(after["runs"]), 12)
        self.assertEqual(sum(v["steps"] for v in after["runs"].values()), 2392)
        self.assertEqual(len(after["artifacts_sha256"]), 20)
        for key in ("package", "runs", "artifacts_sha256"):
            self.assertEqual(after[key], before[key])

    def test_cell_route_across_builds(self):
        hashes = {}
        reference = None
        for case, names in [("first", ("direct", "prefetch")), ("reuse", ("prefetch", "reuse")),
                            ("direct", ("direct", "reuse")), ("packed", ("reuse", "packed")),
                            ("columns", ("direct", "packed"))]:
            path = EVIDENCE / f"cells-{case}.jsonl"
            groups, paced = cell_route.verify(path)
            self.assertEqual([len(g) for g in groups], [5, 5])
            self.assertEqual(len(paced), {"reuse": 5, "packed": 10}.get(case, 0))
            header, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
            for name, digest in zip(names, header["binaries"], strict=True):
                self.assertEqual(hashes.setdefault(name, digest), digest)
            result = header["index_sha256"], header["cells"], rows[0]["source"], rows[0]["world"], rows[10]["images"]
            if reference is None:
                reference = result
            self.assertEqual(reference, result)
            for row in rows[:10]:
                self.assertEqual("stream" in row, names[row["variant"]] != "direct")
        self.assertEqual(len(set(hashes.values())), 4)

    def test_cell_route_rejects_stale_or_over_budget_results(self):
        path = EVIDENCE / "cells-first.jsonl"
        header, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
        sizes = {(x, z): size for x, z, size in header["cells"]}
        for key in ["peak_slots", "peak_source_bytes", "stale", "bytes_read", "activated"]:
            row = rows[1]
            broken = dict(row, stream={**row["stream"], key: row["stream"][key] + 1})
            with self.assertRaises(AssertionError):
                cell_route.check_route(broken, sizes, 9985)

    def test_origin_route_keeps_the_same_controls(self):
        hashes = {}
        for file, names in [
            ("route", ["absolute", "relative"]),
            ("shifted", ["relative", "shifted"]),
            ("tracked", ["shifted", "tracked"]),
            ("verified", ["tracked", "verified"]),
        ]:
            path = EVIDENCE / f"origin-{file}.jsonl"
            series = origin_route.verify(path)
            self.assertEqual(list(series), names)
            with path.open(encoding="utf8") as stream:
                binaries = json.loads(next(stream))["binaries"]
            for name, digest in binaries.items():
                self.assertRegex(digest, r"^[0-9a-f]{64}$")
                self.assertEqual(hashes.setdefault(name, digest), digest)
        self.assertEqual(len(set(hashes.values())), 5)

    def test_origin_motion_keeps_both_temporal_histories(self):
        path = EVIDENCE / "origin-motion.jsonl"
        rows = [json.loads(line) for line in path.read_text(encoding="utf8").splitlines()]
        groups = {}
        channels = 256 * 144 * 3
        for row in rows:
            home = row["home"]
            key = (row["stage"], home["x"], home["z"])
            self.assertNotIn(key, groups)
            groups[key] = row
            frames = row["frames"]
            self.assertEqual([f["frame"] for f in frames], list(range(32)))
            self.assertGreater(len({f["hashes"][0] for f in frames}), 24)
            last = 0
            for frame in frames:
                a, b = frame["hashes"]
                for digest in (a, b):
                    self.assertRegex(digest, r"^[0-9a-f]{64}$")
                total, motion, peak = frame["total"], frame["motion"], frame["peak"]
                self.assertEqual(a == b, total == 0)
                self.assertTrue(0 <= peak <= 255 and peak <= total <= channels * peak)
                self.assertTrue(abs(total - last) <= motion <= total + last)
                last = total
            for field, raw in [("spatial", "total"), ("motion", "motion")]:
                self.assertAlmostEqual(row[field], max(f[raw] for f in frames) / channels)
        self.assertEqual(len({(r["adapter"], r["backend"]) for r in rows}), 1)
        self.assertGreater(groups["before", 0, 0]["motion"], 0.05)
        self.assertGreater(groups["aligned", 0, 0]["motion"], 0.05)
        self.assertGreater(groups["phase", 781, -782]["motion"], 0.05)
        for cell in [(0, 0), (781, -782)]:
            result = groups[("final", *cell)]
            self.assertLess(max(result["spatial"], result["motion"]), 0.05)
            self.assertLessEqual(max(f["peak"] for f in result["frames"]), 16)
            self.assertEqual(result["frames"], groups[("repeat", *cell)]["frames"])

    def check_dot_records(self, tag, n, exe):
        root = EVIDENCE / "view-dot"
        def rows(name):
            return list(map(json.loads, (root/f"{tag}{name}-{n}.jsonl").read_text().splitlines()))

        probe, records, metrics = rows("probe"), rows("dot"), rows("reference")
        self.assertEqual(len(probe), 2)
        self.assertEqual(len(metrics), len({s["hashes"][0] for r in records for s in r["states"]}))
        normal = {row["normal"]: row for row in metrics}
        transfers = iter(rows("transfers"))
        before = json.loads((EVIDENCE/f"caster-reuse/repeat-fragments-{n}.jsonl").read_text())
        views = {r["hashes"][0] for r in before["states"]}
        self.assertEqual(len(views), 1)
        names = {method+"-"+mode for method in ("xyz", "xzy", "yxz", "yzx", "zxy", "zyx")
                 for mode in ("rr", "rf", "fr", "ff")} | {"gpu"}
        for row in metrics:
            self.assertIn(row["view"], views)
            self.assertEqual(row["count"], 1280*720)
            self.assertEqual(set(row["measures"]), names)
            for exact, closest, max_error, rms in row["measures"].values():
                self.assertTrue(0 <= exact <= row["count"] and 0 <= closest <= row["count"])
                self.assertTrue(0 <= rms <= max_error < 2e-7)
        for i, (source, record) in enumerate(zip(probe, records, strict=True)):
            self.assertEqual(source["sha256"], exe)
            self.assertEqual((record["program"], record["plan"]), (exe, source["plan"]))
            self.assertLessEqual(set(coast_probe.checkpoint_changes(source)), {"hdr", "rgba"})
            points = source["checkpoints"]["samples"]
            self.assertEqual(len(points), (4, 102)[i])
            states = record["states"]
            self.assertEqual({k for t, k in record["series"]}, set(range(len(states))))
            pairs = {}
            for (t, index), point in zip(record["series"], points, strict=True):
                self.assertEqual(t, point["frame"])
                images = tuple(point["hashes"][key] for key in ("hdr", "rgba"))
                self.assertEqual(tuple(states[index]["hashes"][-2:]), images)
                pairs.setdefault(images, []).append(t)
            for pair, times in pairs.items():
                check = next(transfers)
                self.assertEqual((check["hdr"], check["rgba"]), pair)
                self.assertEqual(check["rebuilt"], pair[1])
                self.assertEqual(check["frames"], times)
                self.assertEqual(check["mismatches"], [0]*4)
            for state in states:
                self.assertEqual(len(state["hashes"]), 5)
                self.assertEqual(state["changes"], [0]*5)
                row = normal[state["hashes"][0]]
                self.assertEqual([(p["x"], p["y"]) for p in state["points"]], coast_fragments.WATCH[n])
                for point in state["points"]:
                    result = coast_dot.reference(point)
                    self.assertEqual(result, {key: point[key] for key in ("ideal", "matching")})
                    self.assertLessEqual(abs(coast_dot.value(point["dot"])-coast_dot.value(point["ideal"])), 2e-7)
                    self.assertTrue(all(k in point["matching"] for k, v in row["measures"].items()
                                        if k != "gpu" and v[0] == row["count"]))
                    self.assertEqual(point["view"], [coast_dot.bits(p) for p in self.eye_at(before, point)])
        self.assertIsNone(next(transfers, None))
        return metrics, records

    @staticmethod
    def eye_at(before, point):
        watch = next(p for p in before["states"][0]["watched"] if (p["x"], p["y"]) == (point["x"], point["y"]))
        return watch["view_x"], watch["view_y"], watch["view_z"]

    def test_same_fragment_normal_and_view_reference(self):
        root = EVIDENCE / "view-dot"
        for n in (32768, 24336):
            metrics, records = self.check_dot_records("", n, "7dca071c964c98de2ef8e0a06478ff93cec01809f78961d4f69169843d41466e")
            self.assertEqual(len(metrics), 1)
            baseline = metrics[0]
            self.assertEqual(baseline["measures"]["xyz-rr"], baseline["measures"]["gpu"])
            paired = list(map(json.loads, (root/f"paired-{n}.jsonl").read_text().splitlines()))
            before = json.loads((EVIDENCE/f"caster-reuse/repeat-fragments-{n}.jsonl").read_text())
            for row, state, path in zip(paired, before["states"], ["xyz-fr", "yxz-ff"][:len(paired)], strict=True):
                self.assertEqual((row["view"], row["lighting"]), tuple(state["hashes"][:2]))
                self.assertEqual(row["normal"], baseline["normal"])
                self.assertEqual(row["count"], baseline["count"])
                self.assertEqual(row["measures"][path], row["measures"]["gpu"])
                for k, values in baseline["measures"].items():
                    if k != "gpu":
                        self.assertEqual(row["measures"][k][1:], values[1:])
            delta = json.loads((root/f"probe-delta-{n}.jsonl").read_text())
            for record in records:
                for state in record["states"]:
                    self.assertEqual(state["hashes"][-1], before["states"][0]["hashes"][-1])
                    self.assertEqual(delta["hashes"], [before["states"][0]["hashes"][-2], state["hashes"][-2]])
            self.assertEqual(len(delta["pixels"]), {32768: 3, 24336: 6}[n])

    def test_lighting_pair_keeps_separate_strict_image_checks(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            a, b = root/"a", root/"b"
            a.write_bytes(b"before")
            b.write_bytes(b"after")
            order = []
            invalid = None

            def fake(folder, programs, count, identical, rounds, surface, *, extent):
                self.assertEqual(extent, expected_extent)
                name = programs[0].stem
                self.assertEqual((folder.name, count, identical, rounds), (name, 32768, True, 5))
                for i in range(1, 6):
                    order.append(name)
                    if name == "b" and i == 4 and invalid == "adapter":
                        yield i, name, "other", "maps"
                    else:
                        yield i, name, "device", "maps"
                if invalid == "image" and name == "b":
                    raise ValueError("末轮画面不符")

            with patch.dict(window_shadows.os.environ, XGC_GRID_LAYOUT="interleaved"), \
                    patch.object(window_shadows, "_trials", fake), \
                    patch.object(window_shadows, "surface_digest", return_value="maps"):
                expected_extent = window_shadows.DEFAULT_EXTENT
                window_shadows.paired_lighting(root/"good", a, b, 32768, root)
                self.assertEqual("".join(order), "abbaabbaab")
                with patch.dict(window_shadows.os.environ, XGC_GRID_LAYOUT="turn"):
                    order.clear()
                    expected_extent = "1920x1080"
                    window_shadows.paired_lighting(root/"turn", a, b, 32768, root, expected_extent)
                    self.assertEqual("".join(order), "abbaabbaab")
                expected_extent = window_shadows.DEFAULT_EXTENT
                for invalid, reason in (("adapter", "设备"), ("image", "画面")):
                    with self.assertRaisesRegex(ValueError, reason):
                        window_shadows.paired_lighting(root/invalid, a, b, 32768, root)

    def test_moving_blocks_thread_positions_and_window_controls(self):
        baseline = "19b0b69c282305fe8d2cfb0989c1a0355d84f83f4be44e79f5a5260a1deecb1f"
        for folder, name, sha in (
            ("moving-blocks", "grid-nt", "0f628fab61e7c8bbaf96fafa1a566ed1722a221ccbc363c5e6077d6fdfc45e5f"),
            ("batch-bounds", "grid-nu", "23bb06d3d17f01e60318ab803f7cecd1d158ec345dbc385b910beab40cef2864"),
            ("block-scratch", "grid-nv", "3e4c321f599dd0da85bd73a9ac2469203ef88d8e398eb3651722aee1a07465d3"),
            ("moving-schedule", "grid-nw", "f0ed534ac139c62caf06fe5b8f9795e5da41bd06515f4debf17ca0b64c10bd65"),
            ("moving-ranges", "grid-nx", "4a776acea49e73c0d95d215b664e4aa0758e295533c886c0f8b5a54f6b6b4274"),
            ("rigid-stream", "grid-ny", "40e366671f7db634effa109ad81acca558971462b62e27abba711db8b1375ae8"),
        ):
            with self.subTest(folder=folder):
                self.check_moving_controls(folder, {"grid-ns": baseline, name: sha})

    def check_moving_controls(self, folder, programs):
        previous = {"grid-nr": "a951c88942d8174f1045a64e746b940bef5f8e16bd5d1320da925a88688fd122"}
        images = {}
        for n, workers in ((100000, 1), (175000, 8), (200000, 8), (250000, 8)):
            both_orders = folder in ("moving-blocks", "rigid-stream", "cluster-union")
            if not both_orders and n not in (100000, 200000):
                continue
            measured = programs
            if folder == "cluster-union" and workers == 1:
                measured = {"grid-ns": "19b0b69c282305fe8d2cfb0989c1a0355d84f83f4be44e79f5a5260a1deecb1f"} | programs
                baseline = dict(list(measured.items())[:2])
                head = self.check_dynamic(f"{folder}/before-{n}", list(baseline), workers, n, images)
                self.assertEqual(head["binaries"], baseline)
                self.assertTrue(head["default_threads"])
            orders = [("control", list(measured))]
            if both_orders:
                orders.append(("reverse", list(reversed(measured))))
            for kind, order in orders:
                head = self.check_dynamic(f"{folder}/{kind}-{n}", order, workers, n, images)
                self.assertEqual(head["binaries"], measured)
                self.assertEqual(head["default_threads"], workers == 1)
            for r in map(json.loads, (EVIDENCE/f"turn-camera/control-{n}.jsonl").read_text().splitlines()):
                if "case" in r:
                    self.assertEqual(images[r["case"]], r["png_sha256"])
            if n not in (100000, 200000):
                continue
            profiles = programs | (previous if n == 200000 else {})
            if folder != "moving-blocks":
                profiles = {k: v for k, v in programs.items() if k != "grid-ns"}
            for name, sha in profiles.items():
                file = EVIDENCE/f"{folder}/phase-{n}-{name}.jsonl"
                h, s = map(json.loads, file.read_text().splitlines())
                self.assertEqual((h["binary"], h["plan"]), (sha, run.plan([f"{n}d"], 24, 6000)))
                self.assertEqual((h["moving"], h["common"]), (frame_phases.MOVING, frame_phases.COMMON))
                self.assertIn(f"threads={workers}", h["device"].split())
                self.assertEqual(s["png_sha256"], images[f"{n}-1"])
                self.assertEqual(s["upload_bytes"], [n*96]*2 + [n*16]*6022)
                self.assertEqual(len(frame_phases.present_intervals_ns(s, threads=workers)), 5999)
                self.assertEqual(len(s["thread"]), 6024*7)
                spans = list(frame_phases.thread_spans(s))
                self.assertEqual(len(spans), 6000)
                for i, elapsed, parts in spans:
                    self.assertEqual(elapsed, s["frame_us"][i])
                    self.assertEqual(sum(x[0] for x in parts), sum(s["phase_ns"][i+24]))
                    marks = s["thread"][7*(i+24):7*(i+25)]
                    for k in range(3):
                        self.assertEqual(sum(x[k+1] for x in parts), marks[-1][k]-marks[0][k])
                for wrong in (s["thread"][:-1], s["thread"][::-1]):
                    with self.assertRaises(ValueError):
                        list(frame_phases.thread_spans(dict(s, thread=wrong)))

    def test_moving_blocks_match_320_full_frames_with_history(self):
        binaries = {
            "moving-blocks": "8642b9f2c0577fb47ddde773e9cdfe5ea424491bf1c7ea7711cf53afeb0aa54b",
            "batch-bounds": "b54a8285dae64f393bcdd9ea4358939f0b07e8b6ae9f3279c69096f56828a961",
            "block-scratch": "aba1785bb4ddbed42072ea898c592166750964ec21bbfd8995ba33b89578e084",
            "moving-schedule": "2d9dd000b7c49e898a94e568f392f1807f2afc59e7234cf789ba10c95cf7a4a9",
            "moving-ranges": "aca40a5bc75ca7753a64ede21f43344edc0ea01c983c5b3ea4a9ee28d4bbc518",
            "rigid-stream": "0a017e69db2d9cf46cb67fbccdb777cca29dfb13132d793315eb69582b580710",
            "cluster-union": "fa5cb44a7b6035988a14322bc254c7b484550bd6d7d8cf213874b8c4e40bb4ae",
        }
        reference = None
        for folder, sha in binaries.items():
            with self.subTest(folder=folder):
                capture = json.loads((EVIDENCE/f"{folder}/motion.jsonl").read_text())
                self.assertEqual(capture["binary"], sha)
                self.check_moving_frames(capture)
                if reference is None:
                    reference = capture
                    continue
                self.assertEqual(reference["images"], capture["images"])
                # 实际工作线程数由调度器决定。除此以外，逐帧工作量也须相同。
                for prior, step in zip(reference["work"], capture["work"], strict=True):
                    self.assertEqual(prior[:13] + prior[14:], step[:13] + step[14:])

    def check_moving_frames(self, row):
        self.assertIn("Vulkan", row["device"])
        n = 8221
        self.assertEqual((row["instances"], row["size"]), (n, [192, 108]))
        self.assertEqual((len(row["images"]), len(row["work"])), (320, 320))
        self.assertEqual(len({x[0] for x in row["images"]}), 320)
        for i, ((full, serial, parallel), work) in enumerate(zip(row["images"], row["work"], strict=True)):
            self.assertEqual(len(bytes.fromhex(full)), 32)
            self.assertEqual((serial, parallel), (full, full))
            self.assertEqual(len(work), 19)
            self.assertEqual(work[:8], [i, 0, n*96, 0, 0, 0, 4, 0])
            self.assertEqual(work[8:13], work[14:19])
            self.assertEqual(work[8], n * (96 if i < 2 or i % 8 in (4, 5) else 16))
            self.assertTrue(0 < work[9] <= n and 0 < work[10] < n and 0 < work[11] < 4*n)
            self.assertEqual(work[12], 4)
            self.assertTrue(1 <= work[13] <= 8)
        self.assertGreater(max(step[13] for step in row["work"]), 1)
        # 转向和跨块重排确实改变了视野、组边界及投射量。
        for index in (9, 10, 11):
            self.assertGreater(len({step[index] for step in row["work"]}), 1)


    def test_moving_blocks_full_and_turning_windows(self):
        prior = {"grid-ns": "19b0b69c282305fe8d2cfb0989c1a0355d84f83f4be44e79f5a5260a1deecb1f"}
        current = {"grid-ny": "40e366671f7db634effa109ad81acca558971462b62e27abba711db8b1375ae8"}
        candidate = {"grid-nz": "589a4d7d9134f2fa78cbca3bd5e30183dd42896e4a4bb08ed39cbc8991a1001c"}
        self.check_coast_views("rigid-stream", prior | current)
        self.check_coast_views("cluster-union", current | candidate)
        self.check_moving_controls("cluster-union", current | candidate)

    def check_coast_views(self, folder, programs):
        root = EVIDENCE / folder
        for n in (24336, 32768):
            for layout, old in (("interleaved", "wide-long"), ("turn", "after")):
                _, image, passed = map(json.loads, (EVIDENCE/f"turn-camera/{old}-{n}.jsonl").read_text().splitlines())
                short = f"{layout}-{n}"
                long = f"{layout}-long-{n}"
                coast_trace.verify_replay(root/f"{short}.jsonl", root/f"{long}.jsonl")
                for tag, names, rounds, frames in ((short, list(programs), 5, 100), (long, list(programs)[-1:], 1, 6000)):
                    hashes = {k: programs[k] for k in names}
                    a, b, _ = self.check_shadow_windows(f"{folder}/{tag}", names, hashes, n,
                        rounds, "coast", frames=frames, surface_all=rounds == 5)
                    self.assertEqual((a, b), (image["rgba_sha256"], image["rgba_sha256"]))
                    head, *rows = map(json.loads, (root/f"{tag}.jsonl").read_text().splitlines())
                    self.assertEqual((head["layout"], head["extent"]), (layout, "1920x1080"))
                    for row in rows:
                        if "round" not in row:
                            continue
                        window_shadows.check_cascades(layout, row["shadow_work"], n, frames)
                        if layout == "turn":
                            window_shadows.check_camera(row["camera_culled"], n, frames)
                        for key in (["shadow_work", "camera_culled"] if layout == "turn" else ["shadow_work"]):
                            reference = passed[key]
                            if frames == 100:
                                reference = reference[:124] + reference[-16:]
                            self.assertEqual(row[key], reference)

    DEPTH_PROGRAMS = {"grid-oa": "df5f2f588fb797d9a2b677bceb6e1a26bcbb485ea00c0160abd149983684abf4",
                      "grid-ob": "6323eb0eabf4a87c8b22f2d2e01b3d4f548244337b12b3db74e25274d184c0a6"}

    def test_root_slot_timings_and_versions(self):
        root = EVIDENCE / "root-slots"
        hashes = {"root-oc": "45b5fc08418bed92be0b67bcfaf41027ef5d52129d1b71afa22a056c3277d2e7",
                  "root-od": "419461bf9a4b5448335943b69e188ccd26ce3a3047c6297e963a25808137571f",
                  "root-oe": "5ba3e1235cad7953f2cdf71a3554cb903e81aa8ed524de2c86b38ba8f7b3d918",
                  "root-of": "ec22dce14bd2529d8624f469297988d856d046cbd1c5706bdbddac5af47b98a4"}
        base = {"root-oc": hashes["root-oc"]}
        first = root_slots.verify(root / "before.jsonl", base)["root-oc"][0]
        reference = [r["world"] for r in first]
        for file, name in (("paired", "root-od"), ("packed", "root-oe"), ("ranges", "root-of"),
                           ("reverse", "root-of")):
            programs = {**base, name: hashes[name]}
            if file == "reverse":
                programs = dict(reversed(list(programs.items())))
            root_slots.verify(root/f"{file}.jsonl", programs, reference)

        raw = (root/"before.jsonl").read_text().splitlines()
        lines = ["grid count={count} moving={moving} gap={gap} reuse={reuse} changes={changes} "
                 "hash={world} cold={cold} ns={ns}".format(**r).lower() for r in first]
        self.assertEqual(root_slots.parse("\n".join(lines)), first)
        with self.assertRaises(ValueError):
            root_slots.parse("\n".join(lines[1:]))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/"wrong.jsonl"
            for field, value in (("world", "f"*16), ("ns", [1]*99), ("changes", 3), ("reuse", True)):
                wrong = json.loads(raw[0])
                wrong["cases"][0][field] = value
                path.write_text("\n".join([json.dumps(wrong), *raw[1:]]), encoding="utf8")
                with self.assertRaises(ValueError):
                    root_slots.verify(path, base, reference)
            for bad in (raw[1:], raw[::-1]):
                path.write_text("\n".join(bad), encoding="utf8")
                with self.assertRaises(ValueError):
                    root_slots.verify(path, base, reference)

    def test_root_slot_windows(self):
        folder = "root-slots"
        programs = {"grid-oc": "f8ae6765fdeb539528cae2f01b1ceecee300acc21dd43488b864d0ef592b38d7",
                    "grid-od": "905a42f378b501131a8a37eba2d6188da4a7e4200d1030511f1068c7c0526627"}
        images = {}
        for n in (100000, 175000, 200000, 250000):
            for reverse in ([False, True] if n in (100000, 175000, 200000) else [False]):
                tag = ("back" if reverse else "grid") + f"-{n}"
                names = list(programs)[::-1 if reverse else 1]
                frames = 1000 if n == 175000 else 100
                h = self.check_dynamic(f"{folder}/{tag}", names, 1 if n == 100000 else 8, n, images,
                                       short_frames=frames, static_frames=frames)
                self.assertEqual(h["binaries"], programs)
                self.assertEqual(h["default_threads"], n == 100000)
                self.assertEqual(h["percentile"], 99)
                path = EVIDENCE / folder / f"{tag}.jsonl"
                target = [r for r in map(json.loads, path.read_text().splitlines())
                          if r.get("case") == f"{n}-1"]
                self.assertEqual(len(target), 11)
                for row in target:
                    self.assertTrue(row["passed"])
                    self.assertEqual(row["late"], 0)
        for name, sha in programs.items():
            head = self.check_dynamic(f"{folder}/single-{name}", [name], 1, 100000, images)
            self.assertEqual(head["binaries"], {name: sha})
            self.assertTrue(head["default_threads"])
        first = EVIDENCE / folder / "grid-175000.jsonl"
        devices = {r["device"] for r in map(json.loads, first.read_text().splitlines()) if "device" in r}
        self.assertEqual(len(devices), 1)
        self.check_thousand_traces(EVIDENCE / folder, programs, images, devices)
        for layout in ("interleaved", "turn"):
            for n in (32768, 24336):
                tag = f"{folder}/{layout}-{n}"
                batches = [(tag, list(programs))]
                if n == 32768:
                    batches.append((f"{folder}/back-{layout}-{n}", list(reversed(programs))))
                fields = ["shadow_work", "camera_culled"] if layout == "turn" else ["shadow_work"]
                poses = reference = None
                for batch, names in batches:
                    pair = self.check_shadow_windows(batch, names, programs, n, 5, "coast", surface_all=True)
                    last = names[-1]
                    self.assertEqual(pair, self.check_shadow_windows(batch+"-long", [last],
                                     {last: programs[last]}, n, 1, "coast", frames=6000))
                    short = list(map(json.loads, (EVIDENCE/f"{batch}.jsonl").read_text().splitlines()))
                    long = list(map(json.loads, (EVIDENCE/f"{batch}-long.jsonl").read_text().splitlines()))
                    for head in (short[0], long[0]):
                        self.assertEqual((head["extent"], head["layout"]), ("1920x1080", layout))
                    if reference is None:
                        poses, reference = pair, long[-1]
                        window_shadows.check_cascades(layout, reference["shadow_work"], n, 6000)
                        if layout == "turn":
                            window_shadows.check_camera(reference["camera_culled"], n, 6000)
                    self.assertEqual(poses, pair)
                    self.assertEqual(long[-1]["device"], reference["device"])
                    for field in fields:
                        self.assertEqual(long[-1][field], reference[field])
                    for row in short:
                        if "round" not in row:
                            continue
                        self.assertEqual(row["device"], reference["device"])
                        for field in fields:
                            self.assertEqual(row[field], reference[field][:124] + reference[field][-16:])

    def test_root_slot_coast_stages(self):
        folder = "root-slots"
        root = EVIDENCE / folder
        short = root / "interleaved-32768.jsonl"
        header = json.loads(short.read_text().splitlines()[0])
        ref = json.loads((root/"interleaved-32768-long.jsonl").read_text().splitlines()[-1])
        for name, digest in header["binaries"].items():
            tag = f"stages-{name}"
            source = root/f"{tag}.jsonl"
            self.check_shadow_windows(f"{folder}/{tag}", [name], {name: digest}, 32768,
                                      1, "coast", frames=6000)
            late = coast_trace.verify_replay(short, source)
            sample = json.loads(source.read_text().splitlines()[-1])
            self.assertEqual(sample["shadow_work"], ref["shadow_work"])
            self.assertEqual(sum(late), sample["late"])
            self.assertEqual(len(coast_trace.thread_samples(source)[name]), 6000)

    def test_shadow_texel_weights_and_cascade_band(self):
        eye = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
        frame = eye + [0]*48 + eye*4 + [.5, .65, .8, 1, 0, 0, 1, 4, 1, 1, 1, 1, 0, .2, 0, .01]
        point = (0, 0, .45)
        layers = wall_filter.footprint(frame, point)
        self.assertEqual([row[0] for row, _ in layers], [0, 1])
        self.assertAlmostEqual(layers[0][1], .5)
        self.assertEqual(layers[0][0][3], [(511, 511, .25), (512, 511, .25),
                                           (511, 512, .25), (512, 512, .25)])
        self.assertEqual(wall_filter.taps(0, 1, 2), [(0, 1, .25)]*4)
        for v in wall_filter.darkening(layers, [[0, 1, 1, 1], [1]*4]):
            self.assertAlmostEqual(v, .078125)
        self.assertEqual(wall_filter.darkening(layers, [[.43]*4]*2), (0, 1))
        # 首层四点等距，不能断言最近点一定受挡。略偏向右下后，左上只影响过滤。
        depths = [[0, 1, 1, 1], [1]*4]
        low, high = wall_filter.nearest_bounds(layers, depths)
        self.assertEqual(low, 0)
        self.assertAlmostEqual(high, .5)
        shifted = wall_filter.footprint(frame, (.0001, -.0001, .45))
        self.assertEqual(wall_filter.nearest_bounds(shifted, depths), (0, 0))
        self.assertGreater(wall_filter.darkening(shifted, depths)[0], .01)
        with self.assertRaises(ValueError):
            wall_filter.darkening(layers, [[0.]*4])
        with self.assertRaises(ValueError):
            wall_filter.darkening(layers, [[float("nan")]*4]*2)
        with self.assertRaises(ValueError):
            wall_filter.screen_delta([960, 541, [1]*3, [0]*3], eye, point)
        frame[140] = 1
        with self.assertRaisesRegex(ValueError, "双线性"):
            wall_filter.footprint(frame, point)

    def test_texel_rays_match_both_programs_and_all_depths(self):
        root = EVIDENCE/"coast-texels"
        for n in (24336, 32768):
            first = wall_filter.read_lines(root/f"rays-{n}.jsonl")
            scan = wall_filter.read_lines(root/f"scan-{n}.jsonl")
            self.assertEqual(first[0]["binary"], "9ab9ea55523bcf24236f4041cc63fd9898d696ef32373dd5d6f9f667eed58b99")
            self.assertEqual(scan[0]["binary"], "03e3d80afb3c3420fa70d336b6e37da18278783c2734850ee3bbc28ea3f062b5")
            self.assertEqual(first[0], dict(scan[0], side="grid-oj", binary=first[0]["binary"]))
            self.assertEqual(first[1:], [row for row in scan[1:] if row.get("size") != 2048])
            points = wall_scan.analyze(scan, n)
            report = wall_scan.summary(points)
            self.assertEqual((report["pixels"], report["visible"], report["isolated"]),
                             (148, 131, 55) if n == 24336 else (210, 201, 51))
            self.assertEqual(report["small"]["blocked"], 138 if n == 24336 else 197)
            self.assertEqual(report["large"]["blocked"], 0)
            self.assertEqual(report["large"]["geometry"], {"wall": len(points)})
            self.assertEqual(report["large"]["white"], len(points))
            self.assertEqual(report["middle"]["white"], 147 if n == 24336 else 210)
            self.assertEqual(sum(q["middle"]["low"] > .01 and q["middle"]["rgb"] == [255]*3
                                 for q in points), 77 if n == 24336 else 125)
            self.assertEqual(report["large"]["clear"], 146 if n == 24336 else 205)
            self.assertEqual((report["middle"]["blocked"], report["middle"]["clear"], report["middle"]["to_4096"]),
                             (3, 70, 12) if n == 24336 else (0, 85, 0))
            row = next(row for row in scan if row.get("size") == 2048)
            before = row["casters"]
            row["casters"] = "00"*32
            with self.assertRaisesRegex(ValueError, "投射"):
                wall_scan.analyze(scan, n)
            row["casters"] = before
            row["points"][0]["taps"][1]["uv"][0] += 1
            with self.assertRaisesRegex(ValueError, "纹素"):
                wall_scan.analyze(scan, n)

    def test_projected_receivers_and_grey_wall_motion(self):
        prefix = "coast-receivers"
        root = EVIDENCE / prefix
        old, new = "grid-ol", "grid-on"
        programs = {old: "03e3d80afb3c3420fa70d336b6e37da18278783c2734850ee3bbc28ea3f062b5",
                    new: "8628d984cc63eeabaca2728439899446a66a4074c5e8937dac62f6b3f737fda6"}
        for count in (24336, 32768):
            header = wall_filter.read_lines(root/f"scan-{count}.jsonl")[0]
            self.assertEqual((header["side"], header["binary"]), (new, programs[new]))
            extra, grey = receiver_motion.verify(root, count)
            self.assertEqual((len(extra), sum(extra), sum(x > 0 for x in extra)),
                             (240, 303778 if count == 24336 else 253440, 151))
            self.assertEqual(grey["points"], 148 if count == 24336 else 210)
            self.assertEqual(grey["white"], [0, 0, 0])
            self.assertEqual(grey["improved"], [240, 240, 239])
            self.assertEqual(grey["differences"], [35838, 1878] if count == 24336 else [58536, 3447])
            initial, raised = grey["totals"]
            self.assertTrue(all(b < a for a, b in zip(initial, raised, strict=True)))
            for tag, layout in [("a", "interleaved"), ("a", "turn"), ("b", "turn"),
                                ("hi" if count == 24336 else "trace", "turn")]:
                size = 2048 if tag == "hi" else 1024
                file = f"{tag}-{layout}-{count}"
                names = [new, old] if tag == "b" else [old, new]
                path = root/f"{file}.jsonl"
                ref = wall_filter.read_lines(EVIDENCE/"coast-texels"/f"sizes-{layout}-{count}.jsonl")
                images, _, _ = self.check_shadow_windows(
                    f"{prefix}/{file}", names, programs, count, 5, "coast", surface_all=True, resolution=size)
                self.assertEqual(images, ref[0]["image"]["rgba_sha256"])
                meta, *rows = wall_filter.read_lines(path)
                self.assertEqual((meta["extent"], meta["layout"]), ("1920x1080", layout))
                work = {}
                for row in rows:
                    if "round" not in row:
                        continue
                    side = row["side"]
                    self.assertEqual(row["device"], header["device"])
                    if tag != "trace":
                        self.assertEqual(row["sample_size"], size)
                        self.assertIn(row["sample_rgba"], {r["run"]["sample_rgba"] for r in ref
                                                          if "run" in r and r["size"] == size})
                    steps = row["shadow_work"]
                    window_shadows.check_cascades(layout, steps, count, 100)
                    self.assertEqual(work.setdefault(side, steps), steps)
                    if layout == "turn":
                        self.assertEqual(row["camera_culled"], header["camera_culled"][:124]
                                         + header["camera_culled"][-16:])
                    if tag == "trace":
                        resident = [None]*4
                        for packing, (times, _), (_, skipped) in zip(
                                row["packing"], row["shadow_steps"], steps[:124], strict=True):
                            rigid_packing.cascade_cost(packing["cascades"], count+1, times[2],
                                                       skipped, resident=resident)
                self.assertTrue(all(a[0] == b[0] and a[1] <= b[1]
                                    for a, b in zip(work[old], work[new], strict=True)))
                if layout == "turn" and size == 1024:
                    self.assertEqual(work[new], header["shadow_work"][:124]+header["shadow_work"][-16:])
                if tag == "trace":
                    coast_trace.analyze(path, device=True)
                    layers = [[tuple(stage[0] for stage in sample["cascades"])
                               for row in rows if row.get("side") == name and "round" in row
                               for sample in row["packing"][24:]] for name in names]
                    changes = []
                    for before, after in zip(*layers, strict=True):
                        self.assertEqual(before[:3], after[:3])
                        changes.append(after[3] - before[3])
                    self.assertEqual((len(changes), changes.count(0), sum(changes)), (500, 105, 673240))
                if layout == "turn" and (count, tag) in ((24336, "hi"), (32768, "a")):
                    for side in names:
                        name = f"long-{side}-{layout}-{count}" + ("-2048" if size == 2048 else "")
                        self.check_shadow_windows(f"{prefix}/{name}", [side], {side: programs[side]},
                                                  count, 1, "coast", frames=6000, resolution=size)
                        long_path = root/f"{name}.jsonl"
                        self.assertEqual(len(coast_trace.verify_replay(path, long_path)), 6)
                        sample, = (r for r in wall_filter.read_lines(long_path) if "round" in r)
                        self.assertEqual(sample["sample_size"], size)
                        self.assertEqual(sample["sample_rgba"], next(
                            r["sample_rgba"] for r in rows if "round" in r and r["side"] == side))

    def test_three_shadow_resolutions_match_order_and_images(self):
        folder = EVIDENCE/"coast-texels"
        errors = wall_filter.read_lines(folder/"image-error.jsonl")
        self.assertEqual(len(errors), 4)
        for layout in ("interleaved", "turn"):
            for n in (24336, 32768):
                tag = f"{layout}-{n}"
                path = folder/f"sizes-{tag}.jsonl"
                head, ref, *_ = wall_filter.read_lines(EVIDENCE/"root-slots"/f"{tag}-long.jsonl")
                source = wall_filter.read_lines(path)
                first = source[0]
                self.assertEqual(first["head"]["binaries"], {"grid-ol": "03e3d80afb3c3420fa70d336b6e37da18278783c2734850ee3bbc28ea3f062b5"})
                for key in ("layout", "bodies", "surface_sha256", "extent"):
                    self.assertEqual(first["head"][key], head[key])
                self.assertEqual(first["image"]["rgba_sha256"], ref["rgba_sha256"])
                rows = coast_sizes.analyze(path)
                report, = [v for v in errors if (v["layout"], v["count"]) == (layout, n)]
                totals = coast_sizes.image_totals(report, first, rows)
                self.assertGreater(totals[2048][0], 0)
                if tag == "turn-32768":
                    peak = report["hist"]["2048"]
                    self.assertEqual(peak["first_xy"], [1395, 163])
                    self.assertEqual([pixel[0] for pixel in peak["colors"]], [255, 63, 242])
                    self.assertEqual(totals[2048][1], 179)
                for size in coast_sizes.SIZES:
                    places = [p.index(coast_sizes.SIZES.index(size)) for p in coast_sizes.ORDER]
                    self.assertEqual(sorted(places), [0, 0, 1, 1, 2, 2])
                if n == 24336:
                    long_run = coast_sizes.check_long(folder/f"long-{tag}.jsonl", path)
                    self.assertEqual(long_run["sample_size"], 2048)
                    self.assertEqual(len(long_run["frame_us"]), 6000)
                report["hist"]["1024"]["channels"][0] += 1
                with self.assertRaisesRegex(ValueError, "直方图"):
                    coast_sizes.image_totals(report, first, rows)
                with tempfile.TemporaryDirectory() as temp:
                    malformed = Path(temp)/"sizes.jsonl"
                    for key in ("sample_size", "p99_us"):
                        row = source[1]["run"]
                        actual = row[key]
                        row[key] += 1
                        malformed.write_text("\n".join(map(json.dumps,source)))
                        with self.assertRaisesRegex(ValueError, "计时"):
                            coast_sizes.analyze(malformed)
                        row[key] = actual

    def test_wall_filter_evidence(self):
        root = EVIDENCE / "coast-device-long"
        for n, frames, total, delta in ((24336, 67, 148, 34374), (32768, 64, 210, 63777)):
            rows = wall_filter.read_lines(root / f"wall-{n}.jsonl")
            self.assertEqual(rows[0]["side"], "grid-oi")
            self.assertEqual(rows[0]["binary"], "1e0cd6e62811d48580ae916d5055e7bd25e1d4430be9ef2f0d908ad1d4529831")
            data = wall_filter.analyze(rows, n)
            report = wall_filter.summary(data)
            self.assertEqual((report["frames"], report["pixels"], sum(q["delta"] for q in data)),
                             (frames, total, delta))
            self.assertTrue(all(0 <= q["low"] <= q["high"] <= 1 for q in data))
            self.assertTrue(all(q["layers"] == [3] and len(q["adjacent"]) == 2 for q in data))
            self.assertEqual(report["lower_above_one_percent"], total)
            keys = ("nearest_blocked", "neighbors_only", "neighbors_delta", "full",
                    "full_delta", "isolated", "isolated_delta")
            self.assertEqual(tuple(report[k] for k in keys),
                             (138, 10, 261, 55, 24663, 65, 12633) if n == 24336 else
                             (197, 13, 447, 114, 51057, 57, 11301))
            patch_frame = 45 if n == 24336 else 90
            subset = wall_filter.summary([q for q in data if q["step"] == patch_frame])
            self.assertEqual((subset["nearest_blocked"], subset["full"], subset["isolated"]),
                             (7, 6, 6) if n == 24336 else (11, 5, 2))
            point = next(p for row in rows[1:] for p in row["points"] if p["depths"])
            point["samples"][1][0] += 1
            with self.assertRaisesRegex(ValueError, "位置"):
                wall_filter.analyze(rows, n)
            point["samples"][1][0] -= 1
            point["depths"][0].pop()
            with self.assertRaisesRegex(ValueError, "纹素"):
                wall_filter.analyze(rows, n)
            with self.assertRaisesRegex(ValueError, "240"):
                wall_filter.analyze(rows[:-1], n)

    def test_wall_coverage_matches_changed_pixels(self):
        root = EVIDENCE / "root-slots"
        previous = EVIDENCE / "cascade-journey"
        for n in (32768, 24336):
            poses = json.loads((root/f"poses-{n}.jsonl").read_text())
            reference = json.loads((previous/f"poses-{n}.jsonl").read_text())
            self.assertEqual(poses, dict(reference, side="grid-od", binary="905a42f378b501131a8a37eba2d6188da4a7e4200d1030511f1068c7c0526627"))
            proof, center = root/f"rays-{n}.jsonl", previous/f"rays-{n}.jsonl"
            coast_turn.verify_visibility(proof, EVIDENCE/f"caster-depth/images-{n}.jsonl")
            totals = coast_turn.wall_coverage(proof, center)
            values = totals["counts"][1][0]
            self.assertEqual([values[0], sum(values[1:16]), values[16], values[17]],
                             [210, 1875, 12, 1218] if n == 32768 else [148, 2174, 17, 1198])
            self.assertEqual(totals["energy"][1][0][0], 63777 if n == 32768 else 34374)
            rows = list(map(json.loads, proof.read_text().splitlines()))
            i = next(k for k, r in enumerate(rows) if sum(r["wall_counts"][1][0]))
            with tempfile.TemporaryDirectory() as tmp:
                path = Path(tmp)/"wrong.jsonl"
                row = rows[i]
                for field in ("step", "wall_counts", "wall_energy"):
                    bad = json.loads(json.dumps(row))
                    if field == "step":
                        bad[field] += 1
                    else:
                        bad[field][1][0][0] += 1
                    path.write_text("\n".join(map(json.dumps, [*rows[:i], bad, *rows[i+1:]])), encoding="utf8")
                    with self.assertRaises(ValueError):
                        coast_turn.wall_coverage(path, center)

    def test_cascade_journey_thousand_frames(self):
        root = EVIDENCE / "cascade-journey"
        programs = self.DEPTH_PROGRAMS
        images, devices = {}, set()
        target = {side: [] for side in programs}
        for tag, names in [("first", list(programs)), ("second", list(reversed(programs)))]:
            head = self.check_dynamic(f"cascade-journey/{tag}", names, 8, 175000,
                                      images, short_frames=1000, static_frames=1000)
            self.assertEqual(head["binaries"], programs)
            self.assertEqual(head["percentile"], 99)
            for r in map(json.loads, (root/f"{tag}.jsonl").read_text().splitlines()[1:]):
                if "device" in r:
                    devices.add(r["device"])
                elif r["case"] == "175000-1":
                    self.assertLessEqual(r["p99_us"], 16666)
                    self.assertEqual(r["late"], 0)
                    target[r["side"]].append(r["p99_us"])
        self.assertEqual(len(devices), 1)
        self.assertEqual(target["grid-ob"], [6861, 8169, 6706, 6972, 7526, 6747, 6848, 6733, 7075, 7088, 6908])
        self.assertEqual(target["grid-oa"], [6816, 6680, 7242, 7119, 6846, 7396, 7160, 6689, 7261, 7046, 6798])
        self.check_thousand_traces(root, programs, images, devices)

    def check_thousand_traces(self, root, programs, images, devices):
        order = []
        for i in range(1, 6):
            for name in list(programs)[::1 if i % 2 else -1]:
                path = root/f"trace-{i}-{name}.jsonl"
                h, row = map(json.loads, path.read_text().splitlines())
                self.assertEqual(h["binary"], programs[name])
                self.assertIn(h["device"], devices)
                self.assertEqual(h["plan"], run.plan(["175000d"], 24, 1000))
                self.assertEqual((h["moving"], h["common"]), (frame_phases.MOVING, frame_phases.COMMON))
                self.assertEqual(row["case"], "175000-1")
                self.assertEqual(row["png_sha256"], images[row["case"]])
                frame_phases.validate(row)
                self.assertEqual(len(list(frame_phases.thread_spans(row))), 1000)
                self.assertEqual(row["upload_bytes"], [175000*96]*2 + [175000*16]*1022)
                order.append(dict(round=i, side=name, binary=h["binary"]))
        self.assertEqual(list(map(json.loads, (root/"trace-order.jsonl").read_text().splitlines())), order)

    def test_cascade_journey_visibility(self):
        root = EVIDENCE / "cascade-journey"
        for n in (32768, 24336):
            poses = json.loads((root/f"poses-{n}.jsonl").read_text())
            previous = EVIDENCE / "caster-depth"
            expected = json.loads((previous/f"frames-{n}.jsonl").read_text())
            check_workers(f"{n}-3", poses["workers"], 8, 240)
            self.assertEqual(poses, dict(expected, side="grid-oc", binary="f8ae6765fdeb539528cae2f01b1ceecee300acc21dd43488b864d0ef592b38d7"))
            proof = root/f"rays-{n}.jsonl"
            diff = previous/f"images-{n}.jsonl"
            totals = coast_turn.verify_visibility(proof, diff)
            for field, expected in (("counts", (529867, 104641, 229) if n == 32768 else (560046, 115274, 379)),
                                    ("energy", (92359149, 4251626, 6557) if n == 32768 else (98877925, 4685200, 6964))):
                values = totals[field]
                self.assertFalse(any(values[5]))
                self.assertFalse(any(t[2] for t in values))
                same = sum(t[i % 2] for i, t in enumerate(values[:4]))
                opposite = sum(t[1 - i % 2] for i, t in enumerate(values[:4]))
                self.assertEqual((same, opposite, sum(values[4])), expected)
            rows = list(map(json.loads, proof.read_text().splitlines()))
            i = next(j for j, row in enumerate(rows) if row["peak"])
            r = rows[i]
            with tempfile.TemporaryDirectory() as tmp:
                path = Path(tmp)/"invalid.jsonl"
                for bad in (dict(r, step=i+1), dict(r, largest=[1920, 0, 0, 0]), dict(r, peak=0),
                            dict(r, counts=[[0]*3]*6), dict(r, energy=r["energy"][:-1])):
                    path.write_text("\n".join(map(json.dumps, [*rows[:i], bad, *rows[i+1:]])), encoding="utf8")
                    with self.assertRaises(ValueError):
                        coast_turn.verify_visibility(path, diff)
                with patch.dict(coast_turn.os.environ, XGC_GRID_LAYOUT="turn"):
                    surface = Path(tmp)/"mat"
                    surface.mkdir()
                    ref = dict(poses, surface_sha256=window_shadows.surface_digest(surface))
                    for altered in (dict(ref, plan=""), ref):
                        (Path(tmp)/"frames.json").write_text(json.dumps(altered), encoding="utf8")
                        (Path(tmp)/"turn-0.rgba").write_bytes(b"wrong")
                        with self.assertRaises(ValueError):
                            coast_turn.capture(Path(tmp)/"out", path, n, surface,
                                               "1920x1080", reference=Path(tmp))

    def test_caster_depth_projection_and_images(self):
        root = EVIDENCE / "caster-depth"
        for lit, wide, label, prior in (("vertical", "zenith", "start", "receiver"),
                                        ("oblique", "diagonal", "slant", "oblique")):
            source = root / f"{lit}.jsonl"
            other = root / f"{wide}.jsonl"
            old = EVIDENCE / f"sphere-poles/{prior}.jsonl"
            head, *rows = map(json.loads, source.read_text().splitlines())
            before, *initial = map(json.loads, old.read_text().splitlines())
            self.assertEqual(head["binary"], "8272f160b3df82ac37560f0cd60dd53b353be6cbc76768813ab7e4be97798e1a")
            self.assertEqual(head, dict(before, wide=False, binary=head["binary"]))
            metrics = receiver.compare_ranges(source, other)
            self.assertEqual(metrics["blend"], 24)
            self.assertEqual(sum(metrics["layers"]), 320)
            self.assertGreaterEqual(min(metrics["reach"]), 0)
            self.assertLessEqual(max(metrics["reach"]), 120.0002)
            self.assertEqual(sum(bool(r["rgb"][-1][0]) for r in initial), 57 if lit == "vertical" else 320)
            for a, b in zip(rows, initial, strict=True):
                for k in ("step", "distance", "layer", "splits", "sun", "blend"):
                    self.assertEqual(a[k], b[k])
            for tag, ref in ((label, old), (wide, other)):
                _, *prev = map(json.loads, ref.read_text().splitlines())
                for case in ("north", "empty"):
                    index = receiver.CASES.index(case)
                    report = root / f"{lit}-{tag}-{case}.jsonl"
                    seq = [[r["rgba"][index] for r in data] for data in (prev, rows)]
                    diff = depth_images.verify(report, *seq)
                    if tag == wide or case == "empty":
                        self.assertEqual(sum(diff.values()), 0)
                    else:
                        self.assertEqual(diff["frames"], 308 if lit == "vertical" else 216)
                        self.assertEqual(diff["changed"], 245653 if lit == "vertical" else 132910)
            with tempfile.TemporaryDirectory() as tmp:
                path = Path(tmp) / "negative.jsonl"
                for bad in (dict(rows[0], depth_scale=[1.] * 4),
                            dict(rows[0], caster_z=[[-.01, .1]] + rows[0]["caster_z"][1:])):
                    path.write_text("\n".join(map(json.dumps, [head, bad, *rows[1:]])), encoding="utf8")
                    with self.assertRaises(ValueError):
                        receiver.compare_ranges(path, other)
                first, *tail = map(json.loads, report.read_text().splitlines())
                for bad in (dict(first, before="f" * 64), dict(first, motion=1), dict(first, peak=256)):
                    path.write_text("\n".join(map(json.dumps, [bad, *tail])), encoding="utf8")
                    with self.assertRaises(ValueError):
                        depth_images.verify(path, *seq)

    def test_caster_depth_windows(self):
        folder = "caster-depth"
        root = EVIDENCE / folder
        programs = self.DEPTH_PROGRAMS

        def check_pair(tag, n, scene, order, device=False):
            # 改了可见投射体，已启用阴影的各档分别对自己的基准图做确定性检查。
            runs = {}
            for name, binary in programs.items():
                stem = f"{tag}-{name}"
                path = root / f"{stem}.jsonl"
                first, _, _ = self.check_shadow_windows(f"{folder}/{stem}", [name], {name: binary}, n, 5, "coast")
                head, _, *data = map(json.loads, path.read_text().splitlines())
                self.assertEqual((head["layout"], head["extent"]), (scene, "1920x1080"))
                _, shots, ref = map(json.loads, (EVIDENCE / (f"sphere-poles/{scene}-long-{n}.jsonl"
                                      if name == "grid-oa" else f"{folder}/{scene}-{n}-long.jsonl"))
                                    .read_text().splitlines())
                self.assertEqual(first, shots["rgba_sha256"])
                for r in data:
                    for k in ("shadow_work", "camera_culled") if scene == "turn" else ("shadow_work",):
                        self.assertEqual(r[k], ref[k][:124] + ref[k][-16:])
                    runs[r["round"], name] = dict(round=r["round"], side=name, device=r["device"],
                                                   surface_sha256=head["surface_sha256"])
                if device:
                    for samples in (coast_trace.analyze(path, device=True), coast_trace.thread_samples(path)):
                        self.assertEqual(list(samples), [name])
                        self.assertEqual(len(samples[name]), 500)
                if name == "grid-oa":
                    old = first
                else:
                    for f in range(4):
                        self.assertEqual(first[f"0-{f}"], old[f"0-{f}"])
            self.assertEqual(len({r["device"] for r in runs.values()}), 1)
            sequence = [runs[i, name] for i in range(1, 6) for name in (order if i % 2 else order[::-1])]
            self.assertEqual(list(map(json.loads, (root/f"{tag}-order.jsonl").read_text().splitlines())), sequence)

        for scene in ("interleaved", "turn"):
            for n in (32768, 24336):
                tag = f"{scene}-{n}"
                check_pair(tag, n, scene, list(programs))
                self.check_shadow_windows(f"{folder}/{tag}-long", ["grid-ob"], {"grid-ob": programs["grid-ob"]},
                                          n, 1, "coast", frames=6000)
                long_run = root/f"{tag}-long.jsonl"
                coast_trace.verify_replay(root/f"{tag}-grid-ob.jsonl", long_run)
                fixed = (root/f"{tag}-fixed.jsonl").read_text().splitlines()
                for row, name, ref in zip(map(json.loads, fixed), programs, reversed(programs), strict=True):
                    self.assertEqual((row["side"], row["reference"]), (name, ref))
                    path = root/f"{tag}-{name}.jsonl"
                    source = json.loads(path.read_text().splitlines()[1])
                    self.assertEqual(row["images"], source["rgba_sha256"])
                    ref_path = root/f"{tag}-{ref}.jsonl"
                    high = json.loads(ref_path.read_text().splitlines()[1])["rgba_sha256"]
                    self.assertEqual(row["errors"].keys(), source["errors"].keys())
                    for key, values in row["errors"].items():
                        same = source["rgba_sha256"]
                        phase = int(key.split("-")[-1])
                        self.assertEqual(len(values), 3 if phase else 2)
                        self.assertGreater(min(values), 0)
                        if same[f"4096-{phase}"] == high[f"4096-{phase}"]:
                            self.assertEqual(values[:2], source["errors"][key][:2])
                            if phase and same[f"4096-{phase-1}"] == high[f"4096-{phase-1}"]:
                                self.assertEqual(values, source["errors"][key])
                if scene == "turn":
                    old, new = [json.loads((EVIDENCE/f"{label}/frames-{n}.jsonl").read_text())
                                for label in ("sphere-poles", folder)]
                    self.assertEqual((new["side"], new["binary"]), ("grid-ob", programs["grid-ob"]))
                    for k in ("surface_sha256", "layout", "plan", "extent", "device", "camera_culled"):
                        self.assertEqual(new[k], old[k])
                    check_workers(f"{n}-3", new["workers"], 8, 240)
                    last = json.loads(long_run.read_text().splitlines()[-1])
                    for k in ("camera_culled", "shadow_work"):
                        self.assertEqual(new[k], last[k][:264] + last[k][-16:])
                    diff = depth_images.verify(root/f"images-{n}.jsonl", old["images"], new["images"], turn=True)
                    self.assertEqual(diff["frames"], 175 if n == 32768 else 170)
                    self.assertEqual(diff["changed"], 634737 if n == 32768 else 675699)
        check_pair("device", 32768, "interleaved", list(programs), True)
        check_pair("reverse", 32768, "interleaved", list(reversed(programs)), True)

    def test_caster_depth_controls(self):
        programs = self.DEPTH_PROGRAMS
        images = {}
        for n, workers in ((100000, 1), (175000, 8), (200000, 8), (250000, 8)):
            trials = [("model", list(programs))]
            if n in (100000, 175000):
                trials.append(("other", list(reversed(programs))))
            if workers == 1:
                trials.extend([("again-oa", ["grid-oa"]), ("again-ob", ["grid-ob"])])
            for label, names in trials:
                head = self.check_dynamic(f"caster-depth/{label}-{n}", names, workers, n, images)
                self.assertEqual(head["binaries"], {name: programs[name] for name in names})
                self.assertEqual(head["default_threads"], workers == 1)
            for row in map(json.loads, (EVIDENCE/f"sphere-poles/control-{n}.jsonl").read_text().splitlines()):
                if "case" in row:
                    self.assertEqual(images[row["case"]], row["png_sha256"])

    def test_cascade_receiver_motion(self):
        root = EVIDENCE / "sphere-poles"
        before = None
        for name, sha in (("probe", "8bd1b58e50370b585968e8cfd01a6c0abdcb2b42719ea157c33e8a4a1c6512e1"),
                          ("receiver", "d0259ec916ba9b44ae1d31b433712a4c9eda7ca7d7cde3d2ef969fc78bca8648"),
                          ("oblique", "d0259ec916ba9b44ae1d31b433712a4c9eda7ca7d7cde3d2ef969fc78bca8648")):
            source = root/f"{name}.jsonl"
            head, *rows = map(json.loads, source.read_text().splitlines())
            self.assertEqual(head.pop("binary"), sha)
            self.assertIn("Vulkan", head["device"])
            rain = receiver.RAIN.read_bytes().replace(b"\r\n", b"\n")
            self.assertIn(head["shader"], {hashlib.sha256(rain.replace(b"\n", eol)).hexdigest()
                                           for eol in (b"\n", b"\r\n")})
            if name == "probe":
                before = [head, *rows]
            else:
                self.assertEqual(head["oblique"], name == "oblique")
                if name == "receiver":
                    # 重编后额外记录包围球在光源正交深度中的范围。原有字段逐帧对齐。
                    projection = [{k: v for k, v in head.items() if k != "oblique"}]
                    projection.extend({k: v for k, v in r.items() if k != "caster_z"} for r in rows)
                    self.assertEqual(before, projection)
                    clipped = [r["caster_z"][r["layer"]][1] < 0 for r in rows]
                    self.assertEqual(sum(clipped), 263)
                    self.assertEqual(clipped, [r["rgb"][-1][0] == 0 for r in rows])
            analysis = receiver.analyze(source)
            self.assertEqual(len({r["rgba"][0] for r in rows}), 320)
            self.assertEqual({r["layer"] for r in rows if r["blend"]}, {0, 1, 2})
            for group in ("all", "blend"):
                stats = analysis[group]
                self.assertEqual(sum(stats["north"].values()), 0)
                self.assertGreater(stats["empty"]["frames"], 0)
                self.assertGreater(stats["r24s16"]["frames"], 0)
                self.assertGreater(stats["r24s16"]["temporal"], 0)
            if name == "oblique":
                self.assertEqual(analysis["all"]["empty"]["frames"], 320)
                self.assertEqual(analysis["blend"]["empty"]["frames"], 24)
                self.assertEqual({r["layer"] for r in rows if r["rgb"][2][0]}, {0, 1, 2, 3})
            for r in rows:
                self.assertEqual(r["rgba"][0], r["rgba"][1])
                self.assertEqual(r["changes"][0], [0]*5)
            with tempfile.TemporaryDirectory() as folder:
                def reject(bad):
                    path = Path(folder)/"bad.jsonl"
                    test = [head, bad, *rows[1:]]
                    path.write_text("\n".join(map(json.dumps, test)), encoding="utf8")
                    with self.assertRaises(ValueError):
                        receiver.analyze(path)
                reject(dict(rows[0], distance=25))
                reject(dict(rows[0], layer=3))
                reject(dict(rows[0], sun=[1, 0, 0]))
                reject(dict(rows[0], rgba=["0"*64, *rows[0]["rgba"][1:]]))
                reject(dict(rows[0], changes=rows[0]["changes"][:-1]))

    def test_sphere_poles_fourth_layer(self):
        prior = json.loads((EVIDENCE/"cluster-union/proxy.jsonl").read_text())
        actual = json.loads((EVIDENCE/"sphere-poles/proxy.jsonl").read_text())
        self.assertEqual(actual["binary"], "d0259ec916ba9b44ae1d31b433712a4c9eda7ca7d7cde3d2ef969fc78bca8648")
        self.assertEqual(actual["grid"], "df5f2f588fb797d9a2b677bceb6e1a26bcbb485ea00c0160abd149983684abf4")
        check_workers("32768-3", actual["workers"], 8, 100)
        for key in prior.keys() - {"passes", "binary", "grid", "workers"}:
            self.assertEqual(actual[key], prior[key])
        for a, b in zip(actual["passes"], prior["passes"], strict=True):
            self.assertEqual(a[:3], b[:3])
            self.assertTrue(0 <= a[3] < a[4])

    SPHERE_PROGRAMS = {"grid-nz": "589a4d7d9134f2fa78cbca3bd5e30183dd42896e4a4bb08ed39cbc8991a1001c",
                       "grid-oa": "df5f2f588fb797d9a2b677bceb6e1a26bcbb485ea00c0160abd149983684abf4"}

    def test_sphere_poles_windows(self):
        folder = "sphere-poles"
        root = EVIDENCE / folder
        programs = self.SPHERE_PROGRAMS
        self.check_coast_views(folder, programs)
        for name, order in (("device", list(programs)), ("reverse", list(reversed(programs)))):
            path = root / f"{name}.jsonl"
            first, second, _ = self.check_shadow_windows(
                f"{folder}/{name}", order, programs, 32768, 5, "coast", surface_all=True)
            self.assertEqual(first, second)
            header, *runs = map(json.loads, path.read_text().splitlines())
            self.assertEqual((header["extent"], header["layout"]), ("1920x1080", "interleaved"))
            for captures in (coast_trace.analyze(path, device=True), coast_trace.thread_samples(path)):
                self.assertEqual(list(captures), order)
                for records in captures.values():
                    self.assertEqual(len(records), 500)
            _, image, passed = map(json.loads, (root/"interleaved-long-32768.jsonl").read_text().splitlines())
            self.assertEqual(image["rgba_sha256"], first)
            for r in runs:
                if "round" in r:
                    self.assertEqual(r["shadow_work"], passed["shadow_work"][:124] + passed["shadow_work"][-16:])
        for n in (24336, 32768):
            ref = json.loads((EVIDENCE/f"turn-camera/frames-{n}-ns.jsonl").read_text())
            row = json.loads((root/f"frames-{n}.jsonl").read_text())
            self.assertEqual((row["side"], row["binary"]), ("grid-oa", programs["grid-oa"]))
            for key in ("surface_sha256", "layout", "plan", "extent", "device", "images", "shadow_work", "camera_culled"):
                self.assertEqual(row[key], ref[key])
            check_workers(f"{n}-3", row["workers"], 8, 240)
            _, _, long_run = map(json.loads, (root/f"turn-long-{n}.jsonl").read_text().splitlines())
            for key in ("camera_culled", "shadow_work"):
                self.assertEqual(row[key], long_run[key][:264] + long_run[key][-16:])

    def test_sphere_poles_controls(self):
        folder = "sphere-poles"
        programs = self.SPHERE_PROGRAMS
        images = {}
        for n, workers in ((100000, 1), (175000, 8), (200000, 8), (250000, 8)):
            orders = [("control", list(programs))]
            if workers == 1:
                orders.append(("other", list(reversed(programs))))
            for label, names in orders:
                head = self.check_dynamic(f"{folder}/{label}-{n}", names, workers, n, images)
                self.assertEqual(head["binaries"], programs)
                self.assertEqual(head["default_threads"], workers == 1)
            for r in map(json.loads, (EVIDENCE/f"turn-camera/control-{n}.jsonl").read_text().splitlines()):
                if "case" in r:
                    self.assertEqual(images[r["case"]], r["png_sha256"])

    def test_sphere_poles_wide_repeats(self):
        root = EVIDENCE / "sphere-poles"
        source = root/"interleaved-32768.jsonl"
        header = json.loads(source.read_text().splitlines()[0])
        _, image, ref = map(json.loads, (root/"interleaved-long-32768.jsonl").read_text().splitlines())
        for i, side in enumerate(("grid-nz", "grid-oa", "grid-oa", "grid-nz"), 1):
            tag = f"repeat-{i}"
            path = root/f"{tag}.jsonl"
            coast_trace.verify_replay(source, path)
            before, after, _ = self.check_shadow_windows(
                f"sphere-poles/{tag}", [side], {side: header["binaries"][side]}, 32768, 1, "coast", frames=6000)
            self.assertEqual((before, after), (image["rgba_sha256"], image["rgba_sha256"]))
            row = json.loads(path.read_text().splitlines()[-1])
            self.assertEqual(row["shadow_work"], ref["shadow_work"])

    def test_moving_blocks_fourth_shadow_layer(self):
        root = EVIDENCE / "moving-blocks"
        program = {"grid-ns": "19b0b69c282305fe8d2cfb0989c1a0355d84f83f4be44e79f5a5260a1deecb1f"}
        device = root / "device.jsonl"
        images, _, _ = self.check_shadow_windows("moving-blocks/device", list(program), program, 32768, 5, "coast")
        self.assertEqual(len(coast_trace.analyze(device, device=True)["grid-ns"]), 500)
        self.assertEqual(len(coast_trace.thread_samples(device)["grid-ns"]), 500)
        header, _, *runs = map(json.loads, device.read_text().splitlines())
        far = json.loads((root / "far.jsonl").read_text())
        self.assertEqual(far["binary"], "370693be2c30e011eb75bfa5d395d2764052971ff465bcbab2d1e642f6fcdbc4")
        self.assertEqual((far["grid"], far["surface"]), (program["grid-ns"], header["surface_sha256"]))
        self.assertEqual((far["plan"], far["key"], far["rgba_sha256"]), (header["plan"], "1024-0", images))
        self.assertEqual(far["layout"], "interleaved")
        self.assertIn("Vulkan", far["device"])
        check_workers("32768-3", far["workers"], 8, 100)
        for row in runs:
            self.assertEqual((row["device"], row["shadow_work"]), (far["window"], far["shadow_work"]))
        self.assertEqual(far["geometry"], [[24, 36, 10924], [134, 384, 10923], [825, 4608, 10922]])
        self.assertEqual(len(far["depth"]["layers"]), 4)
        last = far["depth"]["layers"][-1]
        replay = far["replay"]
        self.assertEqual(replay["all"], [last["sha256"], last["covered"]])
        self.assertEqual(replay["all"][1], 1029049)
        self.assertEqual([replay[k][1] for k in ("clear", "scissor", "reject")], [0, 1, 0])
        self.assertEqual(len({d for d, _ in replay.values()}), 8)
        labels = ["clear", "cube", "cylinder", "sphere", "without_sphere", "all", "scissor", "reject"]
        self.assertEqual(set(replay), set(labels))
        self.assertEqual(len(far["passes"]), 5 * 40 * 8)
        for i, (r, step, label, start, end) in enumerate(far["passes"]):
            self.assertEqual((r, step), (i // 320, (i // 8) % 40))
            self.assertEqual(label, labels[(i + step + r) % 8])
            self.assertTrue(0 <= start < end)
            # 每轮单独结束采集，时间戳以该轮第一项为零点。
            if i % 320:
                self.assertGreaterEqual(start, far["passes"][i-1][-1])
            else:
                self.assertEqual(start, 0)

    def test_moving_blocks_second_200k_order(self):
        programs = {"grid-ny": "40e366671f7db634effa109ad81acca558971462b62e27abba711db8b1375ae8",
                    "grid-nz": "589a4d7d9134f2fa78cbca3bd5e30183dd42896e4a4bb08ed39cbc8991a1001c"}
        images = {}
        for label in ("control", "reverse", "repeat-reverse", "repeat-control"):
            order = list(programs)
            if label.endswith("reverse"):
                order.reverse()
            head = self.check_dynamic(f"cluster-union/{label}-200000", order, 8, 200000, images)
            self.assertEqual(head["binaries"], programs)
            self.assertFalse(head["default_threads"])

    def test_depth_error_separates_coverage_from_bias(self):
        a = struct.pack("<5f", 1, .5, .25, .125, 1)
        b = struct.pack("<5f", .125, 1, .25, .375, 1)
        self.assertEqual(instance_replay.depth_error(a, b), dict(
            lost=1, gained=1, common=2, changed=1, changed_p99=.25, worst=.25))
        self.assertEqual(instance_replay.depth_error(a, a)["changed_p99"], 0)
        for bad in (a[:-4], a[:-1], a[:-4] + struct.pack("<f", float("nan"))):
            with self.assertRaises(ValueError):
                instance_replay.depth_error(a, bad)

    def test_moving_blocks_sphere_shadow_proxies(self):
        root = EVIDENCE / "cluster-union"
        prev = json.loads((EVIDENCE/"moving-blocks/far.jsonl").read_text())
        baseline = json.loads((root/"fourth.jsonl").read_text())
        trial = json.loads((root/"proxy.jsonl").read_text())
        labels = [p[2] for p in prev["passes"][:8]]
        for row, grid, binary in (
                (baseline, "40e366671f7db634effa109ad81acca558971462b62e27abba711db8b1375ae8",
                 "120787c42c5adff87148458aa069eb9dd295faa9b2171092fba46797a2c92eae"),
                (trial, "589a4d7d9134f2fa78cbca3bd5e30183dd42896e4a4bb08ed39cbc8991a1001c",
                 "f9f6b130551fdbb909c7e7b2afc347a24e27054f85461a5b6bf22652d5033868")):
            self.assertEqual((row["grid"], row["binary"]), (grid, binary))
            for field in ("device", "window", "layout", "key", "plan", "geometry", "surface",
                          "shadow_work", "rgba_sha256", "planes", "depth"):
                self.assertEqual(row[field], prev[field])
            check_workers("32768-3", row["workers"], 8, 100)
            for name, image in prev["replay"].items():
                self.assertEqual(row["replay"][name], image)
            cases = labels + [name for name, _ in row.get("proxies", [])]
            width = len(cases)
            steps = 40 if row is baseline else 48
            self.assertEqual(len(row["passes"]), 5 * steps * width)
            for i, (r, step, name, start, end) in enumerate(row["passes"]):
                self.assertEqual((r, step), (i // (steps*width), (i // width) % steps))
                self.assertEqual(name, cases[(i + step + r) % width])
                self.assertTrue(0 <= start < end)
                if i % (steps*width):
                    self.assertGreaterEqual(start, row["passes"][i-1][-1])
                else:
                    self.assertEqual(start, 0)
        proxies = {"north": 1504, "poles": 1472, "r12s32": 768, "r24s16": 768,
                   "r12s16": 384, "r8s16": 256, "r6s8": 96, "r4s8": 64}
        self.assertEqual(trial["proxies"], [[k, v] for k, v in proxies.items()])
        self.assertEqual(set(trial["errors"]), set(proxies))
        lo, mid, hi = trial["sphere_texels"]
        self.assertTrue(0 < lo <= mid <= hi < 1024)
        for name in proxies:
            for ref, suffix in (("all", ""), ("sphere", "-sphere")):
                error = trial["errors"][name][ref]
                sha, count = trial["replay"][name + suffix]
                initial, covered = trial["replay"][ref]
                self.assertEqual(covered, error["common"] + error["lost"])
                self.assertEqual(count, error["common"] + error["gained"])
                self.assertTrue(0 <= error["changed"] <= error["common"] <= 1024**2)
                self.assertTrue(0 <= error["changed_p99"] <= error["worst"] <= 1)
                self.assertEqual(sha == initial, not (error["changed"] or error["lost"] or error["gained"]))
                self.assertEqual(error["changed"] > 0, error["worst"] > 0)

        # 完整层覆盖数不能证明球体轮廓相同，地面或其他模型也可能写入相同的纹素。
        for ref in ("all", "sphere"):
            for label in ("north", "poles"):
                self.assertEqual(trial["errors"][label][ref]["worst"], 0)
                self.assertEqual(trial["replay"][label if ref == "all" else label+"-sphere"],
                                 trial["replay"][ref])
        half = trial["errors"]["r24s16"]
        self.assertEqual((half["all"]["lost"], half["all"]["gained"]), (0, 0))
        self.assertEqual((half["sphere"]["lost"], half["all"]["changed"]), (685, 122692))
        for name in list(proxies)[2:]:
            self.assertGreater(trial["errors"][name]["sphere"]["lost"], 0)

    def test_turning_camera_keeps_complete_color_and_casts_shadows(self):
        folder = "turn-camera"
        root = EVIDENCE / folder
        programs = {"grid-nr": "a951c88942d8174f1045a64e746b940bef5f8e16bd5d1320da925a88688fd122",
                    "grid-ns": "19b0b69c282305fe8d2cfb0989c1a0355d84f83f4be44e79f5a5260a1deecb1f"}
        for n in (32768, 24336):
            def path(tag):
                return root / f"{tag}-{n}.jsonl"

            frames = [json.loads((root / f"frames-{n}-{s}.jsonl").read_text()) for s in ("nr", "ns")]
            coast_turn.verify(frames, path("pair"), path("after"))
            for short, long in (("pair", "after"), ("reverse", "prior"), ("wide", "wide-long")):
                coast_trace.verify_replay(path(short), path(long))
            labels = {"prior": ["grid-nr"], "after": ["grid-ns"], "wide-long": ["grid-ns"],
                      "before": ["grid-nr"], "reverse": list(reversed(programs))}
            captures = {}
            work = {}
            for tag in ("before", "device", "pair", "reverse", "after", "prior", "wide", "wide-long"):
                names = labels.get(tag, list(programs))
                hashes = {name: programs[name] for name in names}
                timed = tag in ("prior", "after", "wide-long")
                length = 6000 if timed else 100
                layout = "interleaved" if tag.startswith("wide") else "turn"
                a, b, _ = self.check_shadow_windows(f"{folder}/{tag}-{n}", names, hashes, n,
                    1 if timed else 5, "coast", frames=length, surface_all=len(names) == 2)
                self.assertEqual((a, b), (captures.setdefault(layout, a), captures[layout]))
                head, *rows = map(json.loads, path(tag).read_text().splitlines())
                self.assertEqual((head["layout"], head["extent"]), (layout, "1920x1080"))
                if tag in ("before", "device"):
                    samples = coast_trace.analyze(path(tag), device=True)
                    self.assertEqual([len(samples[s]) for s in names], [500] * len(names))
                for s in rows:
                    if "frame_us" not in s:
                        continue
                    self.assertIn("1920x1080", s["device"].split())
                    window_shadows.check_cascades(layout, s["shadow_work"], n, length)
                    k = layout, length
                    self.assertEqual(s["shadow_work"], work.setdefault(k, s["shadow_work"]))
                    if layout == "turn":
                        hidden = s["camera_culled"]
                        window_shadows.check_camera(hidden, n, length)
                        expected = frames[list(programs).index(s["side"])]["camera_culled"]
                        self.assertEqual(hidden[:124] + hidden[-16:], expected[:124] + expected[-16:])
                        if s["side"] == "grid-nr":
                            self.assertFalse(any(hidden))
                        else:
                            self.assertGreater(max(hidden[24:-16]), n // 4)
            # 只按正式长测实录排序。物体独立转动，不能将 240 个回读计数简单复制 25 轮。
            trial = json.loads(path("after").read_text().splitlines()[-1])
            skipped = trial["camera_culled"][24:-16]
            times = trial["frame_us"]
            self.assertEqual(len(skipped), len(times))
            worst = sorted(range(len(times)), key=times.__getitem__, reverse=True)[:60]
            near_full = [x * 4 < n + 1 for x in skipped]  # 含接影墙
            self.assertEqual((sum(near_full), sum(near_full[i] for i in worst)),
                             (2154, 54) if n == 32768 else (2550, 59))

            old = EVIDENCE / f"parallel-clusters/long-{n}-1920x1080.jsonl"
            self.assertEqual(captures["interleaved"], json.loads(old.read_text().splitlines()[1])["rgba_sha256"])
            self.assertNotEqual(captures["turn"], captures["interleaved"])
            # 故意交换相邻两帧、改投影计数、将主相机伪装成完整提交，各自必须被拒绝。
            row = frames[-1]
            for field, value in (("images", row["images"][:135] + row["images"][135:137][::-1] + row["images"][137:]),
                                 ("shadow_work", row["shadow_work"][:201] + [[12, 1]] + row["shadow_work"][202:]),
                                 ("camera_culled", [0] * len(row["camera_culled"]))):
                with self.assertRaises(ValueError):
                    coast_turn.verify([frames[0], dict(row, **{field: value})], path("pair"), path("after"))

    def test_turn_camera_preserves_dynamic_controls(self):
        programs = {"grid-nr": "a951c88942d8174f1045a64e746b940bef5f8e16bd5d1320da925a88688fd122",
                    "grid-ns": "19b0b69c282305fe8d2cfb0989c1a0355d84f83f4be44e79f5a5260a1deecb1f"}
        images = {}
        for n in (100000, 175000, 200000, 250000):
            head = self.check_dynamic(f"turn-camera/control-{n}", list(programs), 1 if n == 100000 else 8, n, images)
            self.assertEqual(head["binaries"], programs)
            self.assertEqual(head["default_threads"], n == 100000)
            if n == 200000:
                reverse = self.check_dynamic("turn-camera/return-200000", list(reversed(programs)),
                                             8, n, images)
                self.assertEqual(reverse["binaries"], programs)
                self.assertFalse(reverse["default_threads"])
            for row in map(json.loads, (EVIDENCE/f"parallel-clusters/control-{n}.jsonl").read_text().splitlines()):
                if "case" in row:
                    self.assertEqual(images[row["case"]], row["png_sha256"])

    def test_turn_frames_are_excluded_from_timing(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(run.os.environ, XGC_GRID_LAYOUT="turn",
                                                               XGC_GRID_TURN_FRAMES="1",
                                                               XGC_GRID_TURN_REFERENCE="stale",
                                                               XGC_GRID_GREY_WALL="2048",
                                                               XGC_GRID_WALL_SCAN="stale",
                                                               XGC_GRID_SHADOW_SIZE="2048",
                                                               XGC_GRID_WALL_DEPTH="1"):
            root = Path(tmp)
            for enabled, frames in ((True, 240), (False, 100), (False, 6000)):
                with patch.object(run.subprocess, "Popen", side_effect=InterruptedError) as spawn:
                    with self.assertRaises(InterruptedError):
                        run.run(root / str(frames), "xgc", window_shadows.plan(32768, frames),
                                60, 8, extent="1920x1080", turn_frames=enabled)
                    self.assertEqual("XGC_GRID_TURN_FRAMES" in spawn.call_args.kwargs["env"], enabled)
                    self.assertNotIn("XGC_GRID_TURN_REFERENCE", spawn.call_args.kwargs["env"])
                    self.assertNotIn("XGC_GRID_GREY_WALL", spawn.call_args.kwargs["env"])
                    self.assertNotIn("XGC_GRID_WALL_SCAN", spawn.call_args.kwargs["env"])
                    self.assertNotIn("XGC_GRID_SHADOW_SIZE", spawn.call_args.kwargs["env"])
                    self.assertNotIn("XGC_GRID_WALL_DEPTH", spawn.call_args.kwargs["env"])
            for enabled, grey in ((False, 1024), (True, 512)):
                with self.assertRaises(ValueError):
                    run.run(root/f"bad-{grey}", "xgc", window_shadows.plan(32768, 240), 60, 8, surface=root,
                            extent="1920x1080", turn_frames=enabled, grey_wall=grey)
            with patch.object(run.subprocess, "Popen", side_effect=InterruptedError) as spawn:
                with self.assertRaises(InterruptedError):
                    run.run(root/"grey", "xgc", window_shadows.plan(32768, 240), 60, 8, surface=root,
                            extent="1920x1080", turn_frames=True, grey_wall=4096)
                self.assertEqual(spawn.call_args.kwargs["env"]["XGC_GRID_GREY_WALL"], "4096")
            for enabled, size in ((False, "1920x1080"), (True, "1280x720")):
                with self.assertRaises(ValueError):
                    run.run(root / size, "xgc", window_shadows.plan(32768, 240), 60, 8, surface=root,
                            extent=size, turn_frames=enabled, turn_reference=root)
            with patch.object(run.subprocess, "Popen", side_effect=InterruptedError) as spawn:
                with self.assertRaises(InterruptedError):
                    run.run(root/"rays", "xgc", window_shadows.plan(32768, 240), 60, 8, surface=root,
                            extent="1920x1080", turn_frames=True, turn_reference=root, wall_depth=True)
                self.assertEqual(spawn.call_args.kwargs["env"]["XGC_GRID_TURN_REFERENCE"], str(root.resolve()))
                self.assertEqual(spawn.call_args.kwargs["env"]["XGC_GRID_WALL_DEPTH"], "1")
                source = root / "points.jsonl"
                source.touch()
                with self.assertRaises(InterruptedError):
                    run.run(root/"scan", "xgc", window_shadows.plan(32768, 240), 60, 8, surface=root,
                            extent="1920x1080", turn_frames=True, wall_scan=source)
                self.assertEqual(spawn.call_args.kwargs["env"]["XGC_GRID_WALL_SCAN"], str(source.resolve()))
                self.assertNotIn("XGC_GRID_WALL_DEPTH", spawn.call_args.kwargs["env"])
            with patch.object(run.subprocess, "Popen", side_effect=InterruptedError) as spawn:
                with self.assertRaises(InterruptedError):
                    run.run(root/"size", "xgc", window_shadows.plan(32768), 60, 8, surface=root,
                            extent="1920x1080", shadow_size=4096)
                self.assertEqual(spawn.call_args.kwargs["env"]["XGC_GRID_SHADOW_SIZE"], "4096")
                self.assertNotIn("XGC_GRID_WALL_SCAN", spawn.call_args.kwargs["env"])
            for size, sequence in ((2048, True), (4095, False)):
                with self.assertRaisesRegex(ValueError, "改变阴影尺寸"):
                    run.run(root/f"invalid-{size}", "xgc", window_shadows.plan(32768), 60, 8, surface=root,
                            extent="1920x1080", shadow_size=size, turn_frames=sequence)
            with self.assertRaisesRegex(ValueError, "反查纹素"):
                run.run(root/"mixed", "xgc", window_shadows.plan(32768, 240), 60, 8, surface=root,
                        extent="1920x1080", turn_frames=True, wall_scan=source, turn_reference=root)
            with self.assertRaisesRegex(ValueError, "墙面深度"):
                run.run(root/"invalid-depth", "xgc", window_shadows.plan(32768), 60, 8, wall_depth=True)
            with self.assertRaises(ValueError):
                run.run(root / "wrong", "xgc", window_shadows.plan(32768), 60, 8, turn_frames=True)
            run.os.environ["XGC_GRID_LAYOUT"] = "interleaved"
            with self.assertRaises(ValueError):
                run.run(root / "straight", "xgc", window_shadows.plan(32768, 240), 60, 8, turn_frames=True)
            self.assertEqual(run.os.environ["XGC_GRID_TURN_FRAMES"], "1")

    def test_continuous_gpu_work_matches_uninstrumented_coast(self):
        folder = "coast-device-long"
        root = EVIDENCE / folder
        programs = {"grid-of": "e0c5a9fb79c6cc2e3a3e3be3dc2082db7cda6890049ff8d9bc012bf04c05a50d",
                    "grid-og": "50a82d004ecdb9de403b984b476874b79ed78df1dd70fe6382331eeae08f482f"}
        for layout, name in (("interleaved", "grid-of"), ("turn", "grid-of"),
                             ("interleaved", "grid-og"), ("turn", "grid-og")):
            paired = name == "grid-og"
            reference_tag = f"{layout}-32768"
            tag = "one-" + reference_tag if paired else reference_tag
            program = {name: programs[name]}
            short_programs = programs if paired else program
            short = self.check_shadow_windows(f"{folder}/{tag}", list(short_programs),
                                              short_programs, 32768, 5, "coast", surface_all=paired)
            self.assertEqual(short, self.check_shadow_windows(
                f"{folder}/{tag}-device", [name], program, 32768, 1, "coast", frames=6000))
            reference = EVIDENCE / "root-slots" / f"{reference_tag}-long.jsonl"
            _, images, baseline = map(json.loads, reference.read_text().splitlines())
            path = root / f"{tag}-device.jsonl"
            head, captured, sample = map(json.loads, path.read_text().splitlines())
            self.assertEqual((head["extent"], head["layout"]), ("1920x1080", layout))
            self.assertEqual(captured["rgba_sha256"], images["rgba_sha256"])
            self.assertEqual(captured["errors"], images["errors"])
            self.assertEqual(sample["device"], baseline["device"])
            self.assertEqual(sample["shadow_work"], baseline["shadow_work"])
            if layout == "turn":
                self.assertEqual(sample["camera_culled"], baseline["camera_culled"])
            self.assertEqual(len(coast_trace.thread_samples(path)[name]), 6000)
            timeline = coast_trace.long_device_summary(path)
            self.assertEqual(timeline["side"], name)
            self.assertEqual(timeline["frame_p99_us"], sample["p99_us"])
            self.assertEqual(timeline["cpu"][0], coast_trace.verify_replay(root/f"{tag}.jsonl", path))
            self.assertEqual(sum(timeline["cpu"][0]), sample["late"])
            self.assertEqual(sum(timeline["camera_cycles"]["late"]), sample["late"])
            expected = {("interleaved", "grid-of"): (6, 1), ("turn", "grid-of"): (2, 0),
                        ("interleaved", "grid-og"): (3, 0), ("turn", "grid-og"): (0, 0)}
            self.assertEqual((sample["late"], sum(timeline["gpu"][0])), expected[layout, name])
            for half in timeline["delta_correlation"]:
                self.assertEqual(half.index(max(half))-8, -3 if paired else -4)
            gpu = sample["gpu"]
            self.assertEqual(gpu["boundaries"][-1], [36144, 18072])
            self.assertEqual(len(gpu["boundaries"]), 6024)
            # 第 4097 个通道跨入下一查询集。中途丢一个通道和末尾少一次提交均应被拒绝。
            for key, pos in (("passes", 4096), ("submissions", -1), ("boundaries", -1)):
                values = gpu[key].copy()
                del values[pos]
                with self.assertRaises(ValueError):
                    coast_trace.device_steps(dict(sample, gpu=dict(gpu, **{key: values})))

    def test_coast_device_clocks_and_uninstrumented_runs(self):
        folder = "coast-texels"
        root = EVIDENCE/folder
        name = "grid-oj"
        programs = {name: "9ab9ea55523bcf24236f4041cc63fd9898d696ef32373dd5d6f9f667eed58b99"}
        for layout in ("turn", "interleaved"):
            short = f"{layout}-a-short"
            shots = self.check_shadow_windows(f"{folder}/{short}", [name], programs, 32768, 5, "coast")
            reference = EVIDENCE / "coast-device-long" / f"{layout}-32768-device.jsonl"
            _, previous, original = map(json.loads, reference.read_text().splitlines())
            self.assertEqual(shots[0], previous["rgba_sha256"])
            for stage in ("a-observe", "b-plain", "c-observe"):
                tag = f"{layout}-{stage}"
                path = root / f"{tag}.jsonl"
                self.assertEqual(shots, self.check_shadow_windows(
                    f"{folder}/{tag}", [name], programs, 32768, 1, "coast", frames=6000))
                head, _, row = map(json.loads, path.read_text().splitlines())
                self.assertEqual((head["extent"], head["layout"]), ("1920x1080", layout))
                for key in ("device", "shadow_work", "camera_culled"):
                    self.assertEqual(row.get(key), original.get(key))
                self.assertEqual(sum(coast_trace.verify_replay(root/f"{short}.jsonl", path)), row["late"])
                tails = coast_power.endpoints(row)
                self.assertLessEqual(tails["slower"], 960)
                if stage == "b-plain":
                    self.assertNotIn("first", tails)
                    for key in ("thread", "gpu", "sensors", "phase_ns"):
                        self.assertNotIn(key, row)
                else:
                    self.assertEqual(row["sensors"]["driver"], "610.88")
                    self.assertEqual(tails["worst_frame"]-tails["interval_frame"], 4)
                    self.assertEqual(tails["first"]["sensors"][3], 99)
                    self.assertEqual(tails["last"]["sensors"][3], 99)
                    self.assertEqual(len(coast_trace.thread_samples(path)[name]), 6000)
                    cycles = coast_power.analyze(path)
                    self.assertEqual(len(cycles), 25)
                    self.assertEqual(sum(v[3] for v in cycles), row["late"])

    def test_camera_periods_require_aligned_sensor_samples(self):
        frames = [10000]*6000
        step = 2_400_000_000
        stamp = 100_000_000_000
        anchors = [[i*step, stamp+i*step, i*step+100] for i in range(26)]
        samples = [[t, t+1, 1600, 7000, 70, 96, 42, 110000]
                   for t in range(stamp-1_000_000, stamp+26*step, 300_000_000)]
        def periods():
            return coast_power.periods(frames, dict(samples=samples, anchors=anchors))
        self.assertEqual(len(periods()), 25)
        self.assertEqual(periods()[0][1:4], [10000, 10000, 0])
        anchors[2][1] += 10_000_000
        with self.assertRaisesRegex(ValueError, "漂移"):
            periods()
        anchors[2][1] -= 10_000_000
        frames[-1] += 3000
        with self.assertRaisesRegex(ValueError, "帧时"):
            periods()
        frames[-1] -= 3000
        samples[66][5] = 101
        with self.assertRaisesRegex(ValueError, "不合法"):
            periods()
        samples[66][5] = 99
        samples.pop(0)
        with self.assertRaisesRegex(ValueError, "覆盖"):
            periods()

    @staticmethod
    def cycle_programs():
        root = EVIDENCE/"coast-cycle"
        names = ["grid-on", "grid-oo", "grid-op"]
        binaries = dict(zip(names, [
            "8628d984cc63eeabaca2728439899446a66a4074c5e8937dac62f6b3f737fda6",
            "36afe759359f02929fc5ec9a428ef02cc88b3984d2cd2133d76bd45d2642aaa9",
            "53ec9e5da5f06bfe8bab4dc4eae7788175ba5608721ef14e916c570389a770ff",
        ], strict=True))
        return root, names, binaries

    def test_coast_cycle_groups_preserve_shadows_and_visible_pixels(self):
        root, names, binaries = self.cycle_programs()
        ref = EVIDENCE/"coast-receivers"
        read = wall_filter.read_lines
        for count, size in ((24336, 2048), (32768, 1024)):
            original = read(ref/f"scan-{count}.jsonl")
            by_side = {names[0]: original[0]}
            for leaf, side in ((4, names[1]), (2, names[2])):
                key = side.removeprefix("grid-")
                capture = read(root/f"{key}-{count}.jsonl")
                groups = read(root/f"{key}-cpu.jsonl")
                changes = coast_cycle.motion(original, capture, groups, count, leaf)
                self.assertEqual(len(changes), 240)
                self.assertGreater(min(row[1] for row in changes), 0)
                self.assertEqual((capture[0]["side"], capture[0]["binary"]),(side, binaries[side]))
                by_side[side] = capture[0]
            coast_cycle.compare_work(by_side[names[1]], by_side[names[2]], count, 240)
            for tag, order in (("a", names), ("b", [names[2], names[0], names[1]])):
                file = f"{tag}-{count}"
                path = root/f"{file}.jsonl"
                data = coast_cycle.trials(path, names)
                self.assertEqual(list(data), order)
                self.check_shadow_windows(f"coast-cycle/{file}", order, binaries, count, 5, "coast",
                                          frames=240, surface_all=True, resolution=size)
                for side, samples in data.items():
                    r = samples[0]
                    self.assertEqual(r["camera_culled"], by_side[side]["camera_culled"])
                    if size == 1024:
                        self.assertEqual(r["shadow_work"], by_side[side]["shadow_work"])
                    else:
                        self.assertEqual(r["shadow_work"][-16:], by_side[side]["shadow_work"][-16:])
                previous = ref/("long-grid-on-turn-32768.jsonl" if count == 32768 else
                                "long-grid-on-turn-24336-2048.jsonl")
                self.assertEqual(sum(coast_trace.verify_replay(path, previous)), 0)
            if count == 32768:
                for tag, order in [("device4", names[:2]), ("device2", [names[2], names[0]])]:
                    file = f"{tag}-{count}"
                    path = root/f"{file}.jsonl"
                    traced = coast_cycle.trials(path, sorted(order, key=names.index))
                    self.assertEqual(list(traced), order)
                    self.assertEqual({s: binaries[s] for s in order}, read(path)[0]["binaries"])
                    for side in order:
                        self.assertEqual(traced[side][0]["shadow_work"], by_side[side]["shadow_work"])
                        self.assertEqual(traced[side][0]["camera_culled"], by_side[side]["camera_culled"])
                    self.assertTrue(all(len(r) == 5 for r in coast_cycle.depth_report(path).values()))

    def test_coast_cycle_long_and_straight_controls(self):
        root, names, binaries = self.cycle_programs()
        read = wall_filter.read_lines
        for count, size in ((24336, 2048), (32768, 1024)):
            move = f"coast-cycle/move-{count}"
            self.check_shadow_windows(move, [names[1], names[2], names[0]], binaries, count, 5, "coast",
                                      surface_all=True, resolution=size)
            header, *rows = read(EVIDENCE/f"{move}.jsonl")
            self.assertEqual(header["layout"], "interleaved")
            runs = [row for row in rows if "round" in row]
            self.assertEqual(len({row["sample_rgba"] for row in runs}), 1)
            for row in runs:
                self.assertEqual(row["sample_size"], size)
                window_shadows.check_cascades(header["layout"], row["shadow_work"], count, 100)
            data = coast_cycle.trials(root/f"b-{count}.jsonl", names)
            for side in names:
                long = f"coast-cycle/long-{side}-{count}"
                self.check_shadow_windows(long, [side], {side: binaries[side]}, count, 1, "coast",
                                          frames=6000, resolution=size)
                path = EVIDENCE/f"{long}.jsonl"
                replay = read(path)[-1]
                self.assertEqual(replay["sample_size"], size)
                self.assertEqual(replay["sample_rgba"], data[side][0]["sample_rgba"])
                for tag in ("a", "b"):
                    late = coast_trace.verify_replay(root/f"{tag}-{count}.jsonl", path)
                    self.assertEqual(sum(late), replay["late"])
                frames = replay["frame_us"]
                cycles = [stability.frame_stats(frames[i:i+240]) for i in range(0, len(frames), 240)]
                self.assertEqual(len(cycles), 25)
                self.assertEqual(sum(c["late"] for c in cycles), replay["late"])
                self.assertEqual(max(c["worst_us"] for c in cycles), replay["worst_us"])
                if count == 32768:
                    expected = {names[0]: 14974, names[1]: 14935, names[2]: 15264}
                    self.assertEqual(max(c["p99_us"] for c in cycles), expected[side])
                boundary, = read(root/f"boundary-{side}-{count}.jsonl")
                self.assertEqual((boundary["bodies"], boundary["side"]), (count, side))
                for sensor in (boundary["before"], boundary["after"]):
                    self.assertEqual(sensor["driver_version"], "610.88")
                    self.assertGreater(int(sensor["clocks.current.graphics"]), 0)
                    self.assertGreater(int(sensor["temperature.gpu"]), 0)
            with tempfile.TemporaryDirectory() as tmp:
                altered = Path(tmp)/"late.jsonl"
                entries = read(path)
                tail = entries[-1]["camera_culled"]
                tail[24+239] = 1 if tail[24+239] == 0 else 0
                altered.write_text("".join(json.dumps(e)+"\n" for e in entries), encoding="utf8")
                with self.assertRaises(ValueError):
                    coast_trace.verify_replay(root/f"a-{count}.jsonl", altered)

    def test_coast_terraces_filter_distant_casters(self):
        root, names, binaries = self.cycle_programs()
        read = wall_filter.read_lines
        for count in window_shadows.GRIDS:
            file = "platform.jsonl" if count == 20736 else f"platform-{count}.jsonl"
            platform = read(root/file)
            sides = names[:2] + ["grid-oq" if count == 32768 else names[2]]
            ids = {**binaries, "grid-oq": "2a48efd05499cb5511f6eb2103b5e37e5dfb690dfb3e91db2ff81cc80b65225f"}
            self.assertEqual([r["side"] for r in platform], sides)
            self.assertEqual(len(set(platform[0]["shots"].values())), 16)
            for row in platform:
                self.assertEqual(row["binary"], ids[row["side"]])
                self.assertEqual(row["plan"], window_shadows.plan(count))
                self.assertEqual(row["device"], platform[0]["device"])
                self.assertEqual(row["layout"], "terraces")
                self.assertEqual(row["shots"], platform[0]["shots"])
                window_shadows.check_cascades(row["layout"], row["work"], count, 100)
            for frames in zip(*(row["work"] for row in platform), strict=True):
                self.assertEqual([s[0] for s in frames], [frames[0][0]] * 3)
                self.assertLessEqual(frames[0][1], frames[1][1])
                self.assertLessEqual(frames[1][1], frames[2][1])
            if count == 32768:
                failed, = read(root/"platform-32768-failure.jsonl")
                self.assertEqual(failed["binary"], binaries[names[2]])
                self.assertEqual(len(failed["shots"]), 12)
                for pose, digest in failed["shots"].items():
                    self.assertEqual(digest, platform[0]["shots"][pose])
                work = platform[-1]["work"]
                self.assertEqual([3*(count+1)-v for _, v in work[-4:]], [-68, -34, -12, 6])
                with self.assertRaises(ValueError):
                    window_shadows.check_cascades("interleaved", work, count, 100)
                work[-4][1] = 4*(count+1)-11
                with self.assertRaises(ValueError):
                    window_shadows.check_cascades("terraces", work, count, 100)

    def test_coast_final_executable_repeats_measured_work(self):
        root, names, _ = self.cycle_programs()
        read = wall_filter.read_lines
        final = read(root/"final.jsonl")
        self.assertEqual({row["binary"] for row in final}, {"242cee4869b4471ab6eb68711da04e7ff3a09bfb3986ebfb9eab01b04b9c2b1e"})
        self.assertEqual(len({row["device"] for row in final}), 1)
        cases = [("terraces", n) for n in window_shadows.GRIDS] + [("turn", 24336), ("turn", 32768)]
        for (layout, count), row in zip(cases, final, strict=True):
            self.assertEqual((row["layout"], row["bodies"], row["side"]), (layout, count, "grid-or"))
            if layout == "terraces":
                file = "platform.jsonl" if count == 20736 else f"platform-{count}.jsonl"
                control = read(root/file)[1]
                self.assertEqual(control["side"], names[1])
                for key in ("device", "shots", "work", "plan"):
                    self.assertEqual(row[key], control[key])
            else:
                header, *records = read(root/f"a-{count}.jsonl")
                self.assertEqual(row["plan"], header["plan"])
                for sample in records:
                    if sample["side"] != names[1]:
                        continue
                    if "round" in sample:
                        for key, field in (("camera", "camera_culled"), ("work", "shadow_work"),
                                           ("sample", "sample_rgba"), ("device", "device")):
                            self.assertEqual(row[key], sample[field])
                    else:
                        self.assertEqual(row["shots"], sample["rgba_sha256"])

    def test_coast_peak_follows_the_same_receiver(self):
        root = EVIDENCE/"coast-cycle"
        read = wall_filter.read_lines
        fixed = read(root/"peak.jsonl")
        results = coast_cycle.peak(fixed)
        self.assertEqual(len(results), 24)
        mixed = [9218, 9218, 7682, 7682]
        for phase, size, index, xy, _, key, status, rgb, shade, levels in results:
            if index == 0:
                self.assertEqual((key, status), [(7682, 2), (7682, 3), (12274, 4), (12274, 4)][phase])
                continue
            self.assertEqual((key, status), (7682, 2))
            self.assertEqual(xy, [1395 + 12*phase, 163 - 2*phase])
            self.assertEqual([level for level, _ in levels], [1])
            edge = size == 1024 or (size == 4096 and phase < 2)
            self.assertEqual([owner for _, owner in levels[0][1]], mixed if edge else [9218]*4)
            self.assertAlmostEqual(shade[0], shade[1])
            if edge:
                self.assertTrue(0 < shade[0] < 1)
            else:
                self.assertAlmostEqual(shade[0], 1)
            if size == 4096 and phase >= 2:
                self.assertEqual(rgb, fixed[3*phase+1]["samples"][1]["rgb"])
        fixed[0]["samples"][0]["rgb"][0] -= 1
        with self.assertRaises(ValueError):
            coast_cycle.peak(fixed)

    def test_turn_cycle_requires_matching_plan_and_short_process(self):
        head = dict(plan=window_shadows.plan(32768, 240), layout="turn", bodies=32768,
                    extent="1920x1080", surface_sha256="same", identical=True)
        self.assertEqual(window_shadows.short_frames(head), 240)
        for bad in (dict(plan=window_shadows.plan(32768, 239)), dict(layout="interleaved"),
                    dict(extent="1280x720"), dict(identical=False), dict(surface_sha256=None)):
            with self.assertRaises(ValueError):
                window_shadows.short_frames(dict(head, **bad))
        with tempfile.TemporaryDirectory() as tmp, patch.dict(run.os.environ, XGC_GRID_LAYOUT="turn"):
            root = Path(tmp)
            with self.assertRaises(ValueError):
                window_shadows.measure(root, [root/"a.exe"], 32768, True, 1, root, long_run=True,
                                       cycle=True, extent="1920x1080")
            with patch.object(window_shadows, "measure") as launch, patch.object(coast_trace, "write_profile"):
                coast_trace.capture(root, [root/"a.exe"], root, 32768, cycle=True, device=True,
                                    extent="1920x1080")
                self.assertTrue(launch.call_args.kwargs["cycle"])
                self.assertFalse(launch.call_args.kwargs["long_run"])

    def test_camera_cycles_compare_the_same_phases(self):
        times = list(range(1, 241))*25
        times[-960:] = [2*t for t in times[-960:]]
        result = coast_trace.camera_cycles(times)
        self.assertEqual(result, dict(late=[0]*25, first_us=120.5, last_us=241,
                                      delta_us=120.5, slower=960))
        with self.assertRaises(ValueError):
            coast_trace.camera_cycles(times[1:])
        for prefix, peak, count in (("", 22, 143), ("back-", 11, 92)):
            path = EVIDENCE/"root-slots"/f"{prefix}interleaved-32768-long.jsonl"
            sample = json.loads(path.read_text().splitlines()[-1])
            result = coast_trace.camera_cycles(sample["frame_us"])
            self.assertEqual(sum(result["late"]), sample["late"])
            self.assertEqual((result["late"].index(count), max(result["late"])), (peak, count))

    def test_device_timeline_keeps_boundaries_and_both_clocks(self):
        cpu = {0, 1, 999, 1000, 5999}
        gpu = {0, 998, 999, 5998}
        frames = [(16666 + (i in cpu), 16666666 + (i in gpu), [], None if i == 5999 else (0, []))
                  for i in range(6000)]
        with patch.object(coast_trace, "neighbors", return_value={"grid": frames}):
            summary = coast_trace.long_device_summary(None)
            self.assertEqual(summary["cpu"], ([3, 1, 0, 0, 0, 1], 2))
            self.assertEqual(summary["gpu"], ([3, 0, 0, 0, 0, 1], 2))
            self.assertEqual(summary["overlap"][6:11],
                             [(-2, 3, 1), (-1, 4, 4), (0, 5, 2), (1, 4, 0), (2, 4, 0)])
            self.assertEqual(summary["delta_correlation"][1], [None]*17)
            self.assertAlmostEqual(summary["delta_correlation"][0][7], 1.0)
            self.assertEqual((summary["frame_p99_us"], summary["interval_p99_ns"]), (16666, 16666666))
            frames[2999] = (16666, 16666666, [], None)
            with self.assertRaisesRegex(ValueError, "连续"):
                coast_trace.long_device_summary(None)

    def test_long_coast_device_capture_keeps_one_continuous_process(self):
        with tempfile.TemporaryDirectory() as tmp:
            root, exe, surface = Path(tmp), Path("grid"), Path("coast")
            def inspect(folder, programs, count, identical, rounds, project, **options):
                self.assertEqual((folder, programs, count, identical, rounds, project),
                                 (root, [exe], 32768, True, 1, surface))
                self.assertTrue(options["long_run"])
                self.assertEqual(options["extent"], "1920x1080")
                for name in ("DEVICE", "TRACE", "THREAD"):
                    self.assertEqual(run.os.environ[f"XGC_GRID_{name}"], "1")
            with patch.object(window_shadows, "measure", side_effect=inspect) as launch, \
                    patch.object(coast_trace, "write_profile") as write:
                coast_trace.capture(root, [exe], surface, 32768, device=True, thread=True,
                                    long_run=True, extent="1920x1080")
                launch.assert_called_once()
                write.assert_called_once_with(root, 32768, True, False, True, True)
                with self.assertRaisesRegex(ValueError, "单程序"):
                    coast_trace.capture(root, [exe, Path("b")], surface, 32768, device=True, long_run=True)
                launch.assert_called_once()

    def test_requested_device_clock_also_collects_shadow_intervals(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            data = root/"1-a"
            data.mkdir()
            (root/"samples.jsonl").write_text('{"binaries":{"a":"program"}}\n'
                                              '{"round":1,"side":"a","frame_us":[1]}\n')
            (data/"32768-3.shadows").write_text(json.dumps([town_shadow.LABELS, [[[], 0]]]))
            (data/"32768-3.uploads").write_text("[]")
            (data/"32768-3.device").write_text("{}")
            with patch.object(window_shadows, "measure") as launch, \
                    patch.object(frame_phases, "read_points", return_value={"phase_ns": []}):
                coast_trace.capture(root, [Path("a")], Path("coast"), 32768, device=True, extent="1600x900")
            self.assertEqual(launch.call_args.kwargs["extent"], "1600x900")
            head, row = map(json.loads, (root/"profile.jsonl").read_text().splitlines())
            self.assertEqual(head["shadow_labels"], town_shadow.LABELS)
            self.assertEqual(row["shadow_steps"], [[[], 0]])

    def test_parallel_visibility_window_controls(self):
        folder = "parallel-clusters"
        programs = {"grid-np": "e6605d8cb2315dcea4859c1293a2358aa4cc286db5d641db2f505795a860a8b2",
                    "grid-nq": "40648726b5be9ca2debe14a1157421afd2990fd1a9c8716ca632ab98db06bbae"}
        images = {}
        for n, workers in ((100000, 1), (175000, 8), (200000, 8), (250000, 8)):
            for kind, order in (("control", list(programs)), ("reverse", list(reversed(programs)))):
                head = self.check_dynamic(f"{folder}/{kind}-{n}", order, workers, n, images)
                self.assertEqual(head["binaries"], programs)
                self.assertEqual(head["default_threads"], workers == 1)
            if n == 250000:
                continue
            previous = EVIDENCE/f"prepared-frame/control-{n}.jsonl"
            for r in map(json.loads, previous.read_text().splitlines()[1:]):
                if "case" in r:
                    self.assertEqual(r["png_sha256"], images[r["case"]])
            for name, sha in programs.items():
                path = EVIDENCE/f"{folder}/motion-{n}-{name}.jsonl"
                head, row = map(json.loads, path.read_text().splitlines())
                self.assertEqual((head["binary"], head["plan"]), (sha, run.plan([f"{n}d"], 24, 6000)))
                self.assertEqual(head["moving"], frame_phases.MOVING)
                self.assertEqual(row["png_sha256"], images[f"{n}-1"])
                self.assertEqual(row["upload_bytes"], [n*96]*2 + [n*16]*6022)
                self.assertIn(f"threads={workers}", head["device"].split())
                self.assertEqual(len(frame_phases.present_intervals_ns(row, threads=workers)), 5999)
                with self.assertRaises(ValueError):
                    frame_phases.validate(row, threads=8 if workers == 1 else 1)

    def test_native_coast_extents_reference_and_cascade_load(self):
        folder = "parallel-clusters"
        root = EVIDENCE/folder
        programs = {"grid-np": "e6605d8cb2315dcea4859c1293a2358aa4cc286db5d641db2f505795a860a8b2",
                    "grid-nq": "40648726b5be9ca2debe14a1157421afd2990fd1a9c8716ca632ab98db06bbae"}
        for n in (32768, 24336):
            load = None
            signatures = set()
            for extent in ("1280x720", "1600x900", "1920x1080"):
                tag = f"{n}-{extent}"
                short, long, profile = [root/f"{kind}-{tag}.jsonl" for kind in ("pair", "long", "device")]
                coast_trace.verify_replay(short, long)
                params = [("pair", list(programs), 5, 100), ("device", ["grid-np"], 5, 100),
                          ("long", ["grid-nq"], 1, 6000)]
                expected = None
                for kind, names, rounds, frames in params:
                    hashes = {key: programs[key] for key in names}
                    a, b, _ = self.check_shadow_windows(f"{folder}/{kind}-{tag}", names, hashes, n,
                        rounds, "coast", frames=frames, surface_all=len(names)==2)
                    expected = expected or a
                    self.assertEqual((a, b), (expected, expected))
                    head, *rows = map(json.loads, (root/f"{kind}-{tag}.jsonl").read_text().splitlines())
                    self.assertEqual((head["extent"], head["layout"]), (extent, "interleaved"))
                    for r in rows:
                        if "round" not in r:
                            continue
                        self.assertIn(extent, r["device"].split())
                        steps = r["shadow_work"]
                        window_shadows.check_cascades("interleaved", steps, n, frames)
                        same_frames = steps[:124] + steps[-16:]
                        load = load or same_frames
                        self.assertEqual(same_frames, load)
                if extent == "1280x720":
                    old = EVIDENCE/f"prepared-frame/after-{n}.jsonl"
                    self.assertEqual(expected, json.loads(old.read_text().splitlines()[1])["rgba_sha256"])
                signatures.update(expected.values())
                traces = coast_trace.analyze(profile, device=True)
                self.assertEqual(len(traces["grid-np"]), 500)
                regions = json.loads((root/f"regions-{tag}.jsonl").read_text())
                shadow_regions.verify(long, regions)
            self.assertEqual(len(signatures), 48)

    def test_prepared_game_controls_and_long_replays(self):
        folder = "prepared-frame"
        root = EVIDENCE / folder
        binaries = {"grid-nm": "c67cc4f6dc654c5f24bde8090f94d752b4f0667c3eed4f779d86358b26614717",
                    "grid-no": "2bc69482fe81bbaecdafb1359d147bf6f4643e4cde6c991bb70888b18a3b1eeb"}
        images = {}
        for n, workers in [(100000, 1), (175000, 8), (200000, 8)]:
            meta = self.check_dynamic(f"{folder}/control-{n}", list(binaries), workers, n, images)
            self.assertEqual((meta["binaries"], meta["default_threads"]), (binaries, workers == 1))
        for tag, side in zip(("before", "after"), binaries, strict=True):
            for n in (175000, 200000):
                path = root/f"motion-{n}-{tag}.jsonl"
                head, row = map(json.loads, path.read_text().splitlines())
                self.assertEqual((head["binary"], head["plan"]), (binaries[side], run.plan([f"{n}d"], 24, 6000)))
                self.assertEqual(("pre_acquire_ns" in row, row["png_sha256"]), (tag == "after", images[f"{n}-1"]))
                self.assertEqual(len(frame_phases.present_intervals_ns(row)), 5999)
                self.assertEqual(row["upload_bytes"], [n*96]*2 + [n*16]*6022)
        for n in (32768, 24336):
            prior = EVIDENCE/f"view-dot/new-{n}.jsonl"
            reference = json.loads(prior.read_text().splitlines()[1])["rgba_sha256"]
            for tag, names in (("pair", list(binaries)), ("reverse", list(binaries)[::-1])):
                a, b, _ = self.check_shadow_windows(f"{folder}/{tag}-{n}", names, binaries,
                                                     n, 5, "coast", surface_all=True)
                self.assertEqual((a, b), (reference, reference))
                for stage in ("before", "after"):
                    coast_trace.verify_replay(root/f"{tag}-{n}.jsonl", root/f"{stage}-{n}.jsonl")
            for stage, side in zip(("before", "after"), binaries, strict=True):
                self.check_shadow_windows(f"{folder}/{stage}-{n}", [side], {side: binaries[side]},
                                          n, 1, "coast", frames=6000)
                data = json.loads((root/f"{stage}-regions-{n}.jsonl").read_text())
                shadow_regions.verify(root/f"{stage}-{n}.jsonl", data)
            probe = root/f"probe-{n}.jsonl"
            poses = list(map(json.loads, probe.read_text().splitlines()))
            expected = json.loads((EVIDENCE/f"view-dot/repeat-probe-{n}.jsonl").read_text().splitlines()[0])
            key = expected["checkpoints"]["samples"][0]["hashes"]
            for trial, checks in zip(poses, [4, 102], strict=True):
                self.assertEqual((trial["program"], trial["sha256"]), ("grid-no", binaries["grid-no"]))
                self.assertEqual(trial["key"], expected["key"])
                self.assertEqual(coast_probe.checkpoint_changes(trial), {})
                self.assertEqual([s["hashes"] for s in trial["checkpoints"]["samples"]], [key]*checks)
            self.assertEqual(coast_probe.compare(probe, root/f"pair-{n}.jsonl"),
                             [(100, 8, [], []), (6000, 8, [], [])])

    def test_game_frame_trace_uses_true_acquisition_order(self):
        folder = "prepared-frame"
        root = EVIDENCE / folder
        programs = json.loads((root/"pair-32768.jsonl").read_text().splitlines()[0])["binaries"]
        for n in (32768, 24336):
            for label, names in (("before", ["grid-nm"]), ("trace", list(programs))):
                tag = f"diagnostic-{label}-{n}"
                path = root/f"{tag}.jsonl"
                hashes = {k: programs[k] for k in names}
                a, b, _ = self.check_shadow_windows(f"{folder}/{tag}", names, hashes, n, 5, "coast",
                                                     surface_all=len(names) == 2)
                self.assertEqual(a, b)
                clocks = coast_trace.thread_samples(path)
                tasks = rigid_packing.task_clocks(path)
                device = coast_trace.neighbors(path)
                for side in names:
                    for data in (clocks, tasks, device):
                        self.assertEqual(len(data[side]), 500)
                spans = {s: [] for s in names}
                for row in map(json.loads, path.read_text().splitlines()):
                    if "round" not in row:
                        continue
                    self.assertEqual("pre_acquire_ns" in row, row["side"] == "grid-no")
                    spans[row["side"]].extend(frame_phases.present_intervals_ns(row))
                    if "pre_acquire_ns" in row:
                        for bad in ([-1]*124, [0]*123, [values[-3]+1 for values in row["phase_ns"]]):
                            with self.assertRaises(ValueError):
                                frame_phases.validate(dict(row, pre_acquire_ns=bad))
                if label == "trace":
                    for side, intervals in spans.items():
                        self.assertEqual(len(intervals), 495)
                        expected = 28 if n == 32768 and side == "grid-nm" else 0
                        for rounding in (0, 999):
                            self.assertEqual(sum((d+rounding)*60 > 10**9 for d in intervals), expected)
                        self.assertEqual(sum(ns*60 > 10**9 for _, ns, _, _ in device[side]), 0)

    def test_view_cosine_long_frame_breakdown(self):
        root = EVIDENCE / "view-dot"
        for tag, expected in [("long", (464, 1, 901, 895, 12081, 16966, 20051)),
                              ("invert-long", (508, 0, 899, 893.5, 12147, 17046, 19971))]:
            header, shots, sample = map(json.loads, (root/f"{tag}-32768.jsonl").read_text().splitlines())
            times, updates = sample["frame_us"], sample["update_us"]
            typical, cost = median(times), median(updates)
            late, fast = [], []
            for elapsed, update in zip(times, updates, strict=True):
                (late if elapsed*60 > 1_000_000 else fast).append((elapsed, update))
            above = sum(2*(u-cost) >= t-typical for t, u in late)
            parts = [median(u for _, u in rows) for rows in (fast, late)]
            rest = [median(t-u for t, u in rows) for rows in (fast, late)]
            self.assertEqual((len(late), above, *parts, *rest, sorted(times)[5993]), expected)

    def test_view_cosine_reversed_pairs(self):
        root = EVIDENCE/"view-dot"
        binaries = {"grid-nh": "7eecb07ff37c564f947578f48694f55591e5f7426af77a55f642dd7e17849f65",
                    "grid-nm": "c67cc4f6dc654c5f24bde8090f94d752b4f0667c3eed4f779d86358b26614717"}
        for n in (24336, 32768):
            def rows(tag):
                return list(map(json.loads, (root/f"{tag}-{n}.jsonl").read_text().splitlines()))
            order = rows("invert-order")
            self.assertEqual([(s["round"], s["side"]) for s in order],
                             [(i, p) for i in range(1, 6) for p in (list(binaries)[::-1] if i%2 else binaries)])
            for side, label in zip(binaries, ["old", "new"]):
                ref, shots, *samples = rows(label)
                meta, image, *data = rows("invert-"+label)
                self.assertEqual((ref, shots), (meta, image))
                self.check_shadow_windows(f"view-dot/invert-{label}-{n}", [side], {side: binaries[side]}, n, 5, "coast")
                for a, b, event in zip(samples, data, [e for e in order if e["side"] == side], strict=True):
                    self.assertEqual(event["surface_sha256"], meta["surface_sha256"])
                    self.assertEqual(a["device"], event["device"])
                    self.assertEqual(a["device"], b["device"])
                    self.assertEqual(a["shadow_work"], b["shadow_work"])
            self.check_shadow_windows(f"view-dot/invert-long-{n}", ["grid-nh"],
                                      {"grid-nh": binaries["grid-nh"]}, n, 1, "coast", frames=6000)
            coast_trace.verify_replay(root/f"invert-old-{n}.jsonl", root/f"invert-long-{n}.jsonl")
            self.assertEqual(rows("invert-replay"), [{"changes": {}}])

    def test_view_cosine_real_windows(self):
        folder = "view-dot"
        root = EVIDENCE / folder
        binaries = {"grid-nh": "7eecb07ff37c564f947578f48694f55591e5f7426af77a55f642dd7e17849f65",
                    "grid-nm": "c67cc4f6dc654c5f24bde8090f94d752b4f0667c3eed4f779d86358b26614717"}
        for n in (32768, 24336):
            def rows(name):
                return list(map(json.loads, (root/f"{name}-{n}.jsonl").read_text().splitlines()))

            previous = None
            images = {}
            sides = {}
            records = rows("order")
            self.assertEqual([(r["round"], r["side"]) for r in records],
                             [(i, name) for i in range(1, 6)
                              for name in (list(binaries) if i % 2 else list(binaries)[::-1])])
            for tag, name in [("old", "grid-nh"), ("new", "grid-nm"), ("long", "grid-nm")]:
                path = root / f"{tag}-{n}.jsonl"
                sides[tag] = path
                turns, frames = (1, 6000) if tag == "long" else (5, 100)
                images[tag] = self.check_shadow_windows(f"{folder}/{tag}-{n}", [name],
                    {name: binaries[name]}, n, turns, "coast", frames=frames)[0]
                header, *samples = rows(tag)
                self.assertEqual(header["layout"], "interleaved")
                for sample in samples:
                    if "round" not in sample:
                        continue
                    self.assertEqual(sample["device"], records[0]["device"])
                    if tag != "long":
                        order = next(v for v in records if v["side"] == name and v["round"] == sample["round"])
                        self.assertEqual(order["device"], sample["device"])
                        self.assertEqual(order["surface_sha256"], header["surface_sha256"])
                        previous = previous or sample["shadow_work"]
                        self.assertEqual(previous, sample["shadow_work"])
                    window_shadows.check_cascades("interleaved", sample["shadow_work"], n, frames)
                shadow_regions.verify(path, rows(tag+"-regions")[0])
            self.assertEqual(rows("old")[1]["errors"], rows("new")[1]["errors"])
            coast_trace.verify_replay(sides["new"], sides["long"])
            self.assertEqual(images["new"], images["long"])
            lighting, replay = rows("delta")
            self.assertEqual(replay, {"name": "replay", "changes": {}})
            self.assertEqual(lighting["name"], "lighting")
            a, b = images["old"], images["new"]
            self.assertEqual(set(lighting["changes"]), {k for k in a if a[k] != b[k]})
            for key, change in lighting["changes"].items():
                self.assertEqual(change["hashes"], [a[key], b[key]])
                self.assertTrue(change["pixels"])
                for x, y, channel, old, new in change["pixels"]:
                    self.assertTrue(0 <= x < 1280 and 0 <= y < 720)
                    self.assertIn(channel, "RGB")
                    self.assertEqual(abs(old-new), 1)

    def test_view_cosine_single_program_replay_reference(self):
        root = EVIDENCE / "view-dot"
        for n in (32768, 24336):
            ref = root/f"new-{n}.jsonl"
            source = root/f"phase-probe-{n}.jsonl"
            self.assertEqual(coast_probe.compare(source, ref), [(100, 8, [], []), (6000, 8, [], [])])
            self.assertEqual(coast_probe.compare(root/f"repeat-probe-{n}.jsonl", ref), [(6000, 8, [], [])])
            with self.assertRaisesRegex(ValueError, "单程序"):
                coast_probe.compare(source, root/f"old-{n}.jsonl")
            with self.assertRaisesRegex(ValueError, "单程序"):
                coast_probe.compare(source, root/f"long-{n}.jsonl")
            with tempfile.TemporaryDirectory() as tmp:
                edits = Path(tmp)/"short.jsonl"
                original = ref.read_text().splitlines()
                for field, value in (("round", 2), ("device", "other"), ("side", "other"), ("frame_us", [])):
                    bad = list(map(json.loads, original))
                    bad[-1][field] = value
                    edits.write_text("\n".join(map(json.dumps, bad)), encoding="utf8")
                    with self.assertRaisesRegex(ValueError, "单程序"):
                        coast_probe.compare(source, edits)

    def test_view_cosine_real_gpu_precision(self):
        root = EVIDENCE / "view-dot"
        a, b = map(json.loads, (root/"gpu.jsonl").read_text().splitlines())
        self.assertEqual(a, b)
        sample = a["VIEW_COSINE"]
        self.assertEqual(sample["count"], 65539)
        self.assertEqual(sample["backend"], "Vulkan")
        self.assertIn("RTX 2060", sample["gpu"])
        self.assertTrue(10000 <= sample["floor"] < 55000)
        self.assertEqual(a["SCHLICK"]["count"], sample["count"])
        self.assertLessEqual(max(a["SCHLICK"]["maximum"]), 1e-6)
        for m, e, k in zip(sample["maximum"], sample["rms"], sample["nearest"], strict=True):
            self.assertTrue(0 < e <= m <= 2e-7 and 0 < k <= sample["count"])
        points = []
        for n in (32768, 24336):
            metrics, records = self.check_dot_records("candidate-", n,
                "5f598ea18cf625f29846a7510c35d9d8fb16e5aa42a026892d67667a70a6e20f")
            self.assertEqual(len(metrics), 1)
            measured = metrics[0]
            base = json.loads((root/f"reference-{n}.jsonl").read_text())
            self.assertEqual(measured["view"], base["view"])
            self.assertEqual(measured["measures"]["gpu"], measured["measures"]["yxz-ff"])
            self.assertLess(measured["measures"]["gpu"][3], base["measures"]["gpu"][3])
            actual = json.loads((root/f"repeat-probe-{n}.jsonl").read_text())
            colors = actual["checkpoints"]["samples"][0]["hashes"]
            for r in records:
                for state in r["states"]:
                    self.assertEqual(state["hashes"][-2:], [colors["hdr"], colors["rgba"]])
            for path, values in measured["measures"].items():
                if path != "gpu":
                    self.assertEqual(values[1:], base["measures"][path][1:])
            points.extend(records[0]["states"][0]["points"])
        self.assertEqual(len(points), 3)
        for point, results in zip(points, sample["points"], strict=True):
            for bits in results:
                self.assertLess(abs(coast_dot.value(bits)-coast_dot.value(point["ideal"])), 2e-7)

    def test_view_cosine_legacy_pose_against_prior_hdr(self):
        folder = EVIDENCE / "view-dot"
        for n in (24336, 32768):
            source = folder/f"base-probe-{n}.jsonl"
            ref = folder/f"old-{n}.jsonl"
            record = json.loads(source.read_text())
            self.assertEqual(record["program"], "grid-nh")
            self.assertEqual(record["checkpoints"]["interval"], 60)
            samples = record["checkpoints"]["samples"]
            self.assertEqual(len(samples), 102)
            changed = coast_probe.checkpoint_changes(record)
            self.assertLessEqual(set(changed), {"rgba", "hdr"})
            result, = coast_probe.compare(source, ref)
            self.assertEqual(result[:2], (6000, 8))
            self.assertEqual(set(result[2]), {"repeat-"+k for k in changed})
            self.assertEqual({k: len(v) for k, v in changed.items()},
                             dict.fromkeys(["hdr", "rgba"], 40 if n == 32768 else 28))
            self.assertEqual(result[3], ["1024-0", "4096-0", "512-0"] if n == 32768 else [])
            pairs = {}
            for s in samples:
                h = s["hashes"]
                pairs.setdefault((h["hdr"], h["rgba"]), []).append(s["frame"])
            prior = list(map(json.loads, (EVIDENCE/f"lighting-phases/ng-{n}.jsonl").read_text().splitlines()))
            self.assertLessEqual(set(pairs), {(s["hashes"]["hdr"], s["hashes"]["rgba"])
                                               for row in prior for s in row["checkpoints"]["samples"]})
            check = folder/f"base-transfers-{n}.jsonl"
            for row, ((hdr, rgba), frames) in zip(map(json.loads, check.read_text().splitlines()), pairs.items(), strict=True):
                self.assertEqual((row["hdr"], row["rgba"], row["rebuilt"]), (hdr, rgba, rgba))
                self.assertEqual(row["frames"], frames)
                self.assertEqual(row["mismatches"], [0]*4)

    def test_view_cosine_normal_pipeline_repeated_poses(self):
        root = EVIDENCE / "view-dot"
        table = EVIDENCE / "rigid-extents/lx-srgb.jsonl"
        for n, key in ((32768, "1024-0"), (24336, "1024-3")):
            def rows(tag):
                return list(map(json.loads, (root/f"{tag}-{n}.jsonl").read_text().splitlines()))

            short = next(s for s in rows("new") if "rgba_sha256" in s)
            first = None
            old = list(map(json.loads, (EVIDENCE/f"lighting-phases/ng-{n}.jsonl").read_text().splitlines()))
            previous = {(s["hashes"]["hdr"], s["hashes"]["rgba"])
                        for r in old for s in r["checkpoints"]["samples"]}
            for tag, interval, sizes in (("phase", 60, [4, 102]), ("repeat", 120, [52])):
                probes, transfers = rows(tag+"-probe"), rows(tag+"-transfers")
                for i, (r, transfer, checks) in enumerate(zip(probes, transfers, sizes, strict=True)):
                    self.assertEqual((r["program"], r["sha256"], r["key"]),
                                     ("grid-nm", "c67cc4f6dc654c5f24bde8090f94d752b4f0667c3eed4f779d86358b26614717", key))
                    self.assertEqual(r["checkpoints"]["interval"], interval)
                    self.assertEqual(coast_probe.checkpoint_changes(r), {})
                    samples = r["checkpoints"]["samples"]
                    self.assertEqual(len(samples), checks)
                    self.assertEqual(transfer["frames"], [s["frame"] for s in samples])
                    self.assertEqual(transfer["transfer_sha256"], hashlib.sha256(table.read_bytes()).hexdigest())
                    self.assertEqual(transfer["mismatches"], [0]*4)
                    hashes = samples[0]["hashes"]
                    first = first or hashes
                    self.assertEqual(first, hashes)
                    for plane in ("frame", "instances", "casters", "depth"):
                        self.assertEqual(hashes[plane], old[0]["planes"][plane][1])
                    self.assertEqual(transfer["hdr"], hashes["hdr"])
                    self.assertEqual(transfer["rgba"], hashes["rgba"])
                    self.assertEqual(transfer["rebuilt"], hashes["rgba"])
                    self.assertEqual(r["rgba_sha256"], short["rgba_sha256"])
                    self.assertEqual(rows(f"{tag}-vs-short-{i}"), [dict(plan=r["plan"], changes={})])
            baseline, = rows("base-probe")
            series = [s["hashes"] for s in baseline["checkpoints"]["samples"]]
            self.assertEqual(first, next(h for h in series if h != series[0]))
            self.assertEqual({(h["hdr"], h["rgba"]) for h in series}, previous)
            deltas = rows("hdr-delta")
            self.assertEqual(sorted(len(d["pixels"]) for d in deltas), [0, 26 if n == 32768 else 28])
            self.assertEqual({(d["hashes"][0], d["display"][0]) for d in deltas}, previous)
            for d in deltas:
                self.assertEqual([d["hashes"][1], d["display"][1]], [first["hdr"], first["rgba"]])
                for x, y, c, bits, values in d["pixels"]:
                    self.assertTrue(0 <= x < 1280 and 0 <= y < 720)
                    self.assertIn(c, "RGB")
                    self.assertEqual(abs(bits[1] - bits[0]), 1)
                    self.assertEqual(values, list(struct.unpack("<ee", struct.pack("<HH", *bits))))

    def test_view_cosine_single_model_controls(self):
        binaries = {"grid-nh": "7eecb07ff37c564f947578f48694f55591e5f7426af77a55f642dd7e17849f65",
                    "grid-nm": "c67cc4f6dc654c5f24bde8090f94d752b4f0667c3eed4f779d86358b26614717"}
        images = {}
        for n, workers in [(100000, 1), (175000, 8), (200000, 8)]:
            meta = self.check_dynamic(f"view-dot/control-{n}", list(binaries), workers, n, images)
            self.assertEqual(meta["binaries"], binaries)
            self.assertEqual(meta["default_threads"], workers == 1)

    def test_three_program_single_model_controls(self):
        folder = "view-dot"
        root = EVIDENCE / folder
        binaries = {r["name"]: r for r in map(json.loads, (root/"sections.jsonl").read_text().splitlines())}
        self.assertEqual(set(binaries), {"grid-ng", "grid-nh", "grid-nk"})
        self.assertEqual(binaries["grid-nh"]["sections"][".text"], binaries["grid-nk"]["sections"][".text"])
        self.assertNotEqual(binaries["grid-ng"]["sections"][".text"], binaries["grid-nk"]["sections"][".text"])
        prior = json.loads((EVIDENCE/"caster-reuse/grid-100000.jsonl").read_text().splitlines()[0])
        for name, sha in prior["binaries"].items():
            self.assertEqual(binaries[name]["sha256"], sha)
        diff = json.loads((root/"headers.jsonl").read_text())
        self.assertEqual(len(diff["different"]), 9)
        for key in ("first", "second"):
            data = diff[key]
            binary = binaries[data["file"]]
            self.assertEqual(binary["sha256"], data["sha256"])
            self.assertEqual([v for _, v in data["timestamps"]], [binary["stamp"]]*4)
            for pos in diff["different"]:
                self.assertTrue(any(0 <= pos-start < 4 for start, _ in (*data["timestamps"], data["pdb_age"])))
        images = {}
        names = ["grid-nk", "grid-ng", "grid-nh"]
        for n, threads in ((100000, 1), (175000, 8)):
            for tag, order in (("grid", names), ("back", names[::-1])):
                header = self.check_dynamic(f"{folder}/{tag}-{n}", order, threads, n, images,
                                            short_frames=500, static_frames=500)
                self.assertEqual(header["binaries"], {k: v["sha256"] for k, v in binaries.items()})
                self.assertEqual(header["default_threads"], threads == 1)

    def test_view_dot_reference_rounding_and_bad_slots(self):
        from fractions import Fraction
        for lo in (1, 2, 0x800000, 0x12345678, 0x3f000001, 0x3f000002):
            x, y = [Fraction(coast_dot.value(b)) for b in (lo, lo+1)]
            self.assertEqual(coast_dot.nearest(x), lo)
            self.assertEqual(coast_dot.nearest(y), lo+1)
            self.assertEqual(coast_dot.nearest((x+y)/2), lo+lo%2)
            self.assertEqual(coast_dot.nearest(-(x+y)/2), (lo+lo%2) | 0x80000000)
        point = dict(normal=[0, 0, coast_dot.bits(1)], view=[0, 0, coast_dot.bits(-1)],
                     product=[0, 0, coast_dot.bits(-1)], dot=coast_dot.bits(1e-4))
        self.assertEqual(len(coast_dot.reference(point)["matching"]), 24)
        with self.assertRaisesRegex(ValueError, "乘积"):
            coast_dot.reference(dict(point, product=[0, 0, 0]))
        with self.assertRaisesRegex(ValueError, "越界"):
            coast_dot.observe(0, 0, bytes(16), bytes(8), bytes(16400), bytes(8), bytes(4))
        data = struct.pack("<I", 1)+bytes(16396)
        with self.assertRaisesRegex(ValueError, "通过深度"):
            coast_dot.observe(0, 0, bytes(16), struct.pack("<II", 1, 3), data, bytes(8), bytes(4))

    def test_caster_reuse_tracks_exact_work_for_both_orders(self):
        root = EVIDENCE / "caster-reuse"
        programs = {"grid-ng": "b08954d7d3f427c9cba2b6108997e404bd0892f7f0d55ba1056f5f801db21e81",
                    "grid-nh": "7eecb07ff37c564f947578f48694f55591e5f7426af77a55f642dd7e17849f65"}
        for tag, names in [("before", ["grid-ng"]), ("normal", list(programs)), ("reverse", list(programs)[::-1])]:
            source = root / f"{tag}.jsonl"
            head, *rows = map(json.loads, source.read_text().splitlines())
            self.assertEqual(list(head["binaries"]), names)
            self.assertEqual(head["binaries"], {s: programs[s] for s in names})
            self.assertEqual((head["layout"], head["bodies"], head["rounds"]), ("interleaved", 32768, 5))
            timed = [r for r in rows if "round" in r]
            self.assertEqual([(r["round"], r["side"]) for r in timed],
                             [(i, s) for i in range(1, 6) for s in (names if i % 2 else names[::-1])])
            phases = coast_trace.analyze(source, device=True)
            samples = rigid_packing.cascade_samples(source)
            self.assertEqual(set(rigid_packing.matched_cascades(source, device=True)), set(names))
            self.assertEqual(set(rigid_packing.task_clocks(source)), set(names))
            for side in names:
                self.assertEqual([v[0] for v in samples[side]], [v[0] for v in phases[side]])
                rows = [step["cascades"] for r in timed if r["side"] == side for step in r["packing"][24:]]
                self.assertEqual(len(rows), 500)
                size = sum(step[-1] for _, step in samples[side])
                self.assertEqual(size, sum(level[2] for record in rows for level in record))
                hits = [sum(record[k][1] > 0 and record[k][2] == 0 for record in rows) for k in range(4)]
                if side == "grid-ng":
                    self.assertEqual((size, hits), (74530140, [0]*4))
                else:
                    self.assertEqual((size, hits), (16682720, [500, 500, 500, 370]))

    def test_fragment_readback_joins_hdr_by_frame(self):
        from bisect import bisect_right
        root = EVIDENCE / "caster-reuse"
        table = EVIDENCE / "rigid-extents/lx-srgb.jsonl"
        levels = json.loads(table.read_text().splitlines()[0])["thresholds"]
        for n in (24336, 32768):
            def read(tag):
                return list(map(json.loads, (root/f"{tag}-{n}.jsonl").read_text().splitlines()))

            capture = read("probe")
            states = read("fragments")
            transfers = iter(read("transfers"))
            self.assertEqual(len(capture), 2)
            for i, (source, record) in enumerate(zip(capture, states, strict=True)):
                self.assertEqual(source["sha256"], "849cb054d437111cd8708403eecc17cbd2171cbcd585ebff7869899c07053b45")
                self.assertEqual((record["program"], record["plan"], record["key"]),
                                 (source["sha256"], source["plan"], source["key"]))
                changes = coast_probe.checkpoint_changes(source)
                differing = n == 32768 and i == 1
                self.assertEqual(set(changes), {"hdr", "rgba"} if differing else set())
                self.assertEqual(len(record["states"]), 2 if differing else 1)
                self.assertEqual(record["states"][0]["changes"], dict.fromkeys(coast_fragments.FIELDS, 0))
                prior = EVIDENCE/"lighting-phases"/f"ng-{n}.jsonl"
                points = json.loads(prior.read_text().splitlines()[i])["checkpoints"]["samples"]
                known = {(v["hashes"]["hdr"], v["hashes"]["rgba"]) for v in points}
                for group in record["states"]:
                    self.assertIn(tuple(group["hashes"][2:]), known)
                if differing:
                    other = record["states"][1]
                    self.assertEqual(len(other["frames"]), 18)
                    self.assertEqual(changes, dict(hdr=other["frames"], rgba=other["frames"]))
                    self.assertEqual(list(other["changes"].values()), [0, 165352, 0, 0, 38875, 45680])
                    blue = other["blue_changes"]
                    self.assertEqual(len(blue), 12)
                    display = [(a["x"], a["y"], a["blue"], b["blue"]) for a, b in blue if a["blue"] != b["blue"]]
                    self.assertEqual(display, [(1176, 455, 39, 38), (974, 658, 200, 201)])
                    for k, total in zip(coast_fragments.FIELDS, (0, 12, 0, 0, 10, 12), strict=True):
                        self.assertEqual(sum(a[k] != b[k] for a, b in blue), total)
                samples = source["checkpoints"]["samples"]
                self.assertEqual(len(samples), (3, 52)[i])
                frames = {v["frame"]: [v["hashes"][k] for k in ("hdr", "rgba")] for v in samples}
                for pair in dict.fromkeys(map(tuple, frames.values())):
                    transfer = next(transfers)
                    self.assertEqual((transfer["hdr"], transfer["rgba"]), pair)
                    self.assertEqual(transfer["frames"], [t for t, p in frames.items() if tuple(p) == pair])
                    self.assertEqual(transfer["rebuilt"], pair[1])
                    self.assertEqual(transfer["mismatches"], [0]*4)
                    self.assertEqual(transfer["transfer_sha256"], hashlib.sha256(table.read_bytes()).hexdigest())
                seen = {}
                for entry in record["states"]:
                    self.assertEqual(len(entry["hashes"]), 4)
                    for frame in entry["frames"]:
                        self.assertNotIn(frame, seen)
                        seen[frame] = entry["hashes"][2:]
                    self.assertEqual(list(entry["changes"]), list(coast_fragments.FIELDS))
                    self.assertEqual([(p["x"], p["y"]) for p in entry["watched"]], coast_fragments.WATCH[n])
                    for a, b in entry["blue_changes"]:
                        self.assertEqual((a["x"], a["y"]), (b["x"], b["y"]))
                        self.assertNotEqual(a["hdr_b"], b["hdr_b"])
                        for point in (a, b):
                            # 只核对这批非负样本的实测区间，不假定其他硬件的舍入方式。
                            lo, hi = [struct.unpack("<e", struct.pack("<H", point["hdr_b"]+d))[0] for d in (0, 1)]
                            self.assertLessEqual(lo, point["light_b"])
                            self.assertLess(point["light_b"], hi)
                            self.assertEqual(point["blue"], bisect_right(levels, point["hdr_b"])-1)
                self.assertEqual(seen, frames)
            self.assertIsNone(next(transfers, None))

    def test_caster_reuse_window_and_shadow_depth(self):
        folder = "caster-reuse"
        root = EVIDENCE / folder
        programs = self.check_town_grids(folder, ["grid-ng", "grid-nh"])
        self.assertEqual(programs, json.loads((root/"normal.jsonl").read_text().splitlines()[0])["binaries"])
        images = {}
        for n in (100000, 175000):
            header = self.check_dynamic(f"{folder}/back-{n}", ["grid-nh", "grid-ng"],
                                        1 if n == 100000 else 8, n, images)
            self.assertEqual(header["default_threads"], n == 100000)
            self.assertEqual(header["binaries"], programs)
            for line in (root/f"grid-{n}.jsonl").read_text().splitlines():
                row = json.loads(line)
                if "case" in row:
                    self.assertEqual(images[row["case"]], row["png_sha256"])
        for n in (24336, 32768):
            name = f"coast-{n}"
            stem = f"{folder}/{name}"
            path = root / f"{name}.jsonl"
            long_run = root / f"{name}-long.jsonl"
            prior = json.loads((EVIDENCE/"lighting-phases"/f"ng-{n}.jsonl").read_text().splitlines()[0])
            shots = root/f"replay-{n}.jsonl"
            for record in map(json.loads, shots.read_text().splitlines()):
                self.assertEqual(record["sha256"], programs["grid-nh"])
                for field in ("planes", "layers", "shadow_work"):
                    self.assertEqual(record[field], prior[field])
            self.assertEqual(coast_probe.compare(shots, path), [(100, 8, [], [])]*3)
            self.check_shadow_windows(stem, list(programs), programs, n, 5, "coast", surface_all=True)
            self.check_shadow_windows(stem+"-long", ["grid-nh"], {"grid-nh": programs["grid-nh"]},
                                      n, 1, "coast", frames=6000)
            for source in (path, long_run):
                regions = source.with_name(source.stem+"-regions.jsonl")
                shadow_regions.verify(source, json.loads(regions.read_text()))
            coast_trace.verify_replay(path, long_run)
            self.assertEqual(json.loads((root/f"{name}-delta.jsonl").read_text()),
                             {"stem": name, "changes": {}})

    def test_view_readback_is_bound_to_its_own_draw(self):
        root = EVIDENCE / "caster-reuse"
        for n in (24336, 32768):
            def read(tag):
                return list(map(json.loads, (root/f"{tag}-{n}.jsonl").read_text().splitlines()))

            transfers = iter(read("view-transfers"))
            expected = read("fragments")
            run = read("view-probe")
            self.assertEqual(len(run), 2)
            for i, (row, capture) in enumerate(zip(run, read("view-fragments"), strict=True)):
                self.assertEqual(row["sha256"], "b22821ddb4ce09e2728f6d74e3e552fb3110c8b389eaf124981c98b368deec82")
                self.assertEqual((row["sha256"], row["plan"], row["key"]),
                                 (capture["program"], capture["plan"], capture["key"]))
                self.assertLessEqual(set(coast_probe.checkpoint_changes(row)), {"hdr", "rgba"})
                frames = {s["frame"]: (s["hashes"]["hdr"], s["hashes"]["rgba"])
                          for s in row["checkpoints"]["samples"]}
                self.assertEqual(len(frames), (3, 52)[i])
                for pair in dict.fromkeys(frames.values()):
                    transfer = next(transfers)
                    self.assertEqual(transfer["frames"], [k for k, v in frames.items() if v == pair])
                    self.assertEqual((transfer["hdr"], transfer["rgba"]), pair)
                    self.assertEqual(transfer["rebuilt"], pair[1])
                    self.assertEqual(transfer["mismatches"], [0]*4)
                known = {tuple(s["hashes"][2:]): s for s in expected[i]["states"]}
                groups = capture["states"]
                self.assertEqual([len(s["frames"]) for s in groups], [(3, 52)[i]])
                self.assertEqual(groups[0]["changes"], dict.fromkeys(coast_fragments.VIEW_FIELDS, 0))
                for state in groups:
                    key = tuple(state["hashes"][2:])
                    for t in state["frames"]:
                        self.assertEqual(frames.pop(t), key)
                    self.assertEqual(list(state["changes"]), list(coast_fragments.VIEW_FIELDS))
                    for p in state["watched"]:
                        self.assertAlmostEqual(sum(p[c]**2 for c in ("view_x", "view_y", "view_z")), 1, places=5)
                    self.assertIn(key, known)
                    for a, b in zip(state["watched"], known[key]["watched"], strict=True):
                        for component in ("x", "y", "light_b", "hdr_b", "blue"):
                            self.assertEqual(a[component], b[component])
                self.assertFalse(frames)
            self.assertIsNone(next(transfers, None))

    def test_two_fragment_layouts_reject_malformed_data(self):
        with self.assertRaisesRegex(ValueError, "大小"):
            coast_fragments.diff_counts(bytes(4), bytes(4), 4)
        raw = [bytes(16), bytes(8), bytes(8), bytes(4)]
        with self.assertRaisesRegex(ValueError, "视线"):
            coast_fragments.sample(raw, 0, 0, coast_fragments.VIEW_FIELDS)
        raw[0] = struct.pack("<IIff", 0, 0, 1.0, 2.0)
        with self.assertRaisesRegex(ValueError, "可见性"):
            coast_fragments.sample(raw, 0, 0, coast_fragments.FIELDS)

    def test_repeat_view_readback_uses_a_new_process_and_denser_samples(self):
        root = EVIDENCE / "caster-reuse"
        for n in (24336, 32768):
            def read(tag):
                return list(map(json.loads, (root/f"repeat-{tag}-{n}.jsonl").read_text().splitlines()))

            row, = read("probe")
            record, = read("fragments")
            self.assertEqual(row["sha256"], "b22821ddb4ce09e2728f6d74e3e552fb3110c8b389eaf124981c98b368deec82")
            self.assertEqual((row["sha256"], row["plan"], row["key"]),
                             (record["program"], record["plan"], record["key"]))
            self.assertEqual(row["checkpoints"]["interval"], 60)
            changes = coast_probe.checkpoint_changes(row)
            self.assertLessEqual(set(changes), {"hdr", "rgba"})
            frames = {v["frame"]: (v["hashes"]["hdr"], v["hashes"]["rgba"]) for v in row["checkpoints"]["samples"]}
            self.assertEqual(len(frames), 102)
            for pair, entry in zip(dict.fromkeys(frames.values()), read("transfers"), strict=True):
                self.assertEqual((entry["hdr"], entry["rgba"]), pair)
                self.assertEqual(entry["frames"], [k for k, v in frames.items() if v == pair])
                self.assertEqual(entry["rebuilt"], pair[1])
                self.assertEqual(entry["mismatches"], [0]*4)
            prior = EVIDENCE/"lighting-phases"/f"ng-{n}.jsonl"
            states = json.loads(prior.read_text().splitlines()[1])["checkpoints"]["samples"]
            known = {(v["hashes"]["hdr"], v["hashes"]["rgba"]) for v in states}
            for group in record["states"]:
                key = tuple(group["hashes"][2:])
                self.assertIn(key, known)
                self.assertEqual(list(group["changes"]), list(coast_fragments.VIEW_FIELDS))
                for t in group["frames"]:
                    self.assertEqual(frames.pop(t), key)
            self.assertFalse(frames)
            if n == 24336:
                self.assertEqual(changes, {})
                self.assertEqual(len(record["states"]), 1)
                continue
            first, other = record["states"]
            self.assertEqual(len(first["frames"]), 66)
            self.assertEqual(len(other["frames"]), 36)
            self.assertEqual(changes, dict(hdr=other["frames"], rgba=other["frames"]))
            self.assertEqual(list(other["changes"].values()), [0, 0, 0, 0, 165352, 45680])
            previous = json.loads((root/f"fragments-{n}.jsonl").read_text().splitlines()[1])
            self.assertEqual([s["hashes"][2:] for s in record["states"]],
                             [s["hashes"][2:] for s in previous["states"]])
            blue = other["blue_changes"]
            self.assertEqual(len(blue), 12)
            for pair, ref in zip(blue, previous["states"][1]["blue_changes"], strict=True):
                for point, old in zip(pair, ref, strict=True):
                    for k in ("x", "y", "light_b", "hdr_b", "blue"):
                        self.assertEqual(point[k], old[k])
                a, b = pair
                for k in ("surface", "view_x", "view_y", "view_z"):
                    self.assertEqual(a[k], b[k])
                self.assertNotEqual(a["n_dot_v"], b["n_dot_v"])
                if a["blue"] != b["blue"]:
                    u, v = [struct.unpack("<I", struct.pack("<f", p["n_dot_v"]))[0] for p in pair]
                    self.assertEqual(abs(u-v), 1)

    def test_schlick_gpu_and_dynamic_windows(self):
        folder = "lighting-phases"
        root = EVIDENCE / folder
        records = list(map(json.loads, (root/"schlick.jsonl").read_text().splitlines()))
        self.assertEqual([(r["program"], r["trial"]) for r in records],
                         [(exe, i) for exe in ("ne", "nf") for i in range(2)])
        self.assertEqual(len({r["sha256"] for r in records}), 2)
        gpu = records[0]["result"]
        for record in records:
            self.assertEqual(record["result"], gpu)
        self.assertEqual(gpu["count"], 65539)
        self.assertLess(max(gpu["maximum"]), 1e-6)
        self.assertEqual(gpu["nearest"][-1], gpu["count"])
        self.check_phase_windows("nf", "grid-nf")

    def test_coast_checkpoints_disabled_in_timing_processes(self):
        self.check_phase_windows("control", "grid-ng")

    def check_phase_windows(self, prefix, candidate):
        folder = "lighting-phases"
        root = EVIDENCE / folder
        programs = None
        for n in (24336, 32768):
            name = f"{prefix}-{n}"
            stem = f"{folder}/{name}"
            path = root / f"{name}.jsonl"
            header = json.loads(path.read_text().splitlines()[0])
            if programs is None:
                programs = header["binaries"]
            self.assertEqual(header["layout"], "interleaved")
            baseline = json.loads((root/f"ne-{n}.jsonl").read_text().splitlines()[0])
            self.assertEqual(programs["grid-nb"], baseline["sha256"])
            if candidate == "grid-ng":
                probe = json.loads((root/f"ng-{n}.jsonl").read_text().splitlines()[0])
                self.assertEqual(programs[candidate], probe["sha256"])
            self.check_shadow_windows(stem, ["grid-nb", candidate], programs, n, 5,
                                      "coast", surface_all=True)
            self.check_shadow_windows(stem+"-long", [candidate], {candidate: programs[candidate]},
                                      n, 1, "coast", frames=6000)
            long_run = root / f"{name}-long.jsonl"
            for source in (path, long_run):
                regions = source.with_name(source.stem+"-regions.jsonl")
                shadow_regions.verify(source, json.loads(regions.read_text()))
            if n == 24336:
                coast_trace.verify_replay(path, long_run)
            else:
                with self.assertRaisesRegex(ValueError, "3 张长测回读与短测不一致"):
                    coast_trace.verify_replay(path, long_run)
            delta = json.loads((root/f"{name}-delta.jsonl").read_text())
            a, b = [shadow_regions.inputs(f)[1]["rgba_sha256"] for f in (path, long_run)]
            keys = {k for k in a if a[k] != b[k]}
            self.assertEqual(keys, set() if n == 24336 else {"512-0", "1024-0", "4096-0"})
            self.assertEqual(delta["changes"], {k: dict(hashes=[a[k], b[k]], pixels=[
                [1176, 455, "B", 39, 38], [974, 658, "B", 200, 201]]) for k in keys})

    def test_coast_checkpoints_detect_in_process_changes(self):
        from bisect import bisect_right
        root = EVIDENCE / "lighting-phases"
        table = EVIDENCE / "rigid-extents/lx-srgb.jsonl"
        tables = list(map(json.loads, table.read_text().splitlines()))
        levels = tables[0]["thresholds"]
        self.assertEqual(levels, tables[1]["thresholds"])
        for n, key, changed in (
                (24336, "1024-3", [1083, 1203, 1323, 1443, 1563, 1683, 1803, 3243, 3483]),
                (32768, "1024-0", [1440, 2280, 2400, 2520, 2640, 2760, 3120, 3360,
                                   5280, 5400, 5520, 5640, 5760, 5880, 6000, 6024])):
            ref = EVIDENCE/"surface-variants"/f"coast-{n}.jsonl"
            prior = root / f"ne-{n}.jsonl"
            self.assertEqual(coast_probe.compare(prior, ref), [(100, 8, [], []), (6000, 8, [], [])])
            path = root / f"ng-{n}.jsonl"
            short, long_run = map(json.loads, path.read_text().splitlines())
            self.assertEqual(short["key"], key)
            self.assertEqual(short["sha256"], "b08954d7d3f427c9cba2b6108997e404bd0892f7f0d55ba1056f5f801db21e81")
            self.assertEqual(coast_probe.checkpoint_changes(short), {})
            self.assertEqual(coast_probe.checkpoint_changes(long_run), dict(hdr=changed, rgba=changed))
            fields = ["repeat-hdr", "repeat-rgba", "lit", "restored"]
            if n == 24336:
                fields.extend(["lit-vs-game", "restored-vs-game"])
                different = ["4096-3"]
            else:
                fields.insert(0, "hdr")
                different = ["1024-0", "4096-0", "512-0"]
            self.assertEqual(coast_probe.compare(path, ref),
                             [(100, 8, [], []), (6000, 8, fields, different)])
            for i, record in enumerate((short, long_run)):
                points = record["checkpoints"]
                self.assertEqual(points["interval"], 120)
                self.assertEqual(len(points["samples"]), (3, 52)[i])
                series = [(s["hashes"]["hdr"], s["hashes"]["rgba"]) for s in points["samples"]]
                verify = root / f"ng-{n}-verify-{i}.jsonl"
                checks = list(map(json.loads, verify.read_text().splitlines()))
                self.assertEqual(len(checks), i+1)
                for pair, check in zip(dict.fromkeys(series), checks, strict=True):
                    result = check["transfer"]
                    self.assertEqual((result["hdr"], result["rgba"]), pair)
                    self.assertEqual(result["rebuilt"], pair[1])
                    self.assertEqual(result["mismatches"], [0]*4)
                    self.assertEqual(result["plan"], record["plan"])
                    self.assertEqual(result["key"], key)
                    self.assertEqual(check["hdr"]["hashes"], [series[0][0], pair[0]])
                    self.assertEqual(check["rgba"]["hashes"], [series[0][1], pair[1]])
                    self.assertEqual(result["transfer_sha256"], hashlib.sha256(table.read_bytes()).hexdigest())
                    changes = check["hdr"]["pixels"]
                    self.assertEqual(len(changes), 0 if pair == series[0] else {24336: 28, 32768: 26}[n])
                    display = []
                    for x, y, channel, bits, values in changes:
                        self.assertEqual(abs(bits[0]-bits[1]), 1)
                        self.assertEqual([struct.unpack("<e", struct.pack("<H", v))[0] for v in bits], values)
                        codes = [bisect_right(levels, v)-1 for v in bits]
                        if codes[0] != codes[1]:
                            display.append([x, y, channel, *codes])
                    self.assertEqual(display, check["rgba"]["pixels"])
                    if changes and n == 24336:
                        self.assertEqual(check["hdr"], json.loads(
                            (EVIDENCE/"caster-endpoints/kp-hdr-delta.json").read_text()))
                        self.assertEqual(display, [[719, 150, "B", 35, 34]])
                    elif changes:
                        self.assertEqual(display, [[1176, 455, "B", 39, 38], [974, 658, "B", 200, 201]])
            points = long_run["checkpoints"]["samples"]
            del points[1]["hashes"]["depth"]
            with self.assertRaisesRegex(ValueError, "摘要格式"):
                coast_probe.checkpoint_changes(long_run)
            points.pop(1)
            with self.assertRaisesRegex(ValueError, "遗漏"):
                coast_probe.checkpoint_changes(long_run)
            short["checkpoints"]["samples"][-1]["hashes"]["hdr"] = "0"*64
            with self.assertRaisesRegex(ValueError, "末帧"):
                coast_probe.checkpoint_changes(short)
        with self.assertRaisesRegex(ValueError, "1024"):
            coast_probe.capture(None, None, None, 24336, [(100, 8)], "512-0", checkpoint_interval=120)
        with self.assertRaisesRegex(ValueError, "1024"):
            coast_probe.capture(None, None, None, 24336, [(100, 8)], "1024-3", checkpoint_interval=121)

    def test_project_shader_variant_dynamic_controls(self):
        folder = "surface-variants"
        prior = EVIDENCE/"cascade-spans/mj-interleaved-32768.jsonl"
        source = json.loads(prior.read_text().splitlines()[0])
        names = ["grid-mj", "grid-nb"]
        programs = None
        images = {}
        for n in (100000, 175000, 200000):
            head = self.check_dynamic(f"{folder}/grid-{n}", names, 1 if n == 100000 else 8, n, images)
            self.assertEqual(head["default_threads"], n == 100000)
            if programs is None:
                programs = head["binaries"]
                self.assertEqual(programs["grid-mj"], source["binaries"]["grid-mj"])
            self.assertEqual(head["binaries"], programs)
        for n in (24336, 32768):
            stem = f"{folder}/coast-{n}"
            path = EVIDENCE / f"{stem}.jsonl"
            head = json.loads(path.read_text().splitlines()[0])
            self.assertEqual(head["layout"], "interleaved")
            self.assertEqual(head["surface_sha256"], source["surface_sha256"])
            self.check_shadow_windows(stem, names, programs, n, 5, "coast", surface_all=True)
            self.check_shadow_windows(stem+"-long", ["grid-nb"], {"grid-nb": programs["grid-nb"]},
                                      n, 1, "coast", frames=6000)
            long_run = EVIDENCE / f"{stem}-long.jsonl"
            # 保留逐像素失败，既不能把误差取整后相同当作通过，也不能接受别的错误。
            keys, pixels = ({"1024-3", "4096-3"}, [[719, 150, "B", 35, 34]]) if n == 24336 else (
                {"512-0", "1024-0", "4096-0"}, [[1176, 455, "B", 39, 38], [974, 658, "B", 200, 201]])
            with self.assertRaisesRegex(ValueError, f"{len(keys)} 张长测回读与短测不一致"):
                coast_trace.verify_replay(path, long_run)
            records = [shadow_regions.inputs(f)[1] for f in (path, long_run)]
            a, b = [r["rgba_sha256"] for r in records]
            self.assertEqual({k for k in a if a[k] != b[k]}, keys)
            delta = json.loads((EVIDENCE / f"{stem}-delta.jsonl").read_text())
            self.assertEqual(delta["stem"], f"coast-{n}")
            self.assertEqual(delta["changes"],
                             {k: dict(hashes=[a[k], b[k]], pixels=pixels) for k in keys})
            for f in (path, long_run):
                data = json.loads(f.with_name(f.stem+"-regions.jsonl").read_text())
                shadow_regions.verify(f, data)

    def test_project_shader_revisits_match_uncached_frames(self):
        folder = EVIDENCE / "surface-variants"
        baseline, batches, stress = surface_variants.verify_suite(folder)
        rock = EVIDENCE.parents[1] / "crates/xgc-render/examples/coast/Shaders/Rock.wgsl"
        fresh = rock.read_text(encoding="utf8").replace("let tint = s.material.albedo",
            "let tint = vec3<f32>(0.989,0.967,0.983) * s.material.albedo")
        hashes = {hashlib.sha256(fresh.replace("\n", eol).encode()).hexdigest() for eol in ("\n", "\r\n")}
        self.assertIn((folder/"fresh/source.sha256").read_text().strip(), hashes)
        self.assertEqual(len(batches), 8)
        self.assertTrue(all(len(runs) == 10 for runs in batches.values()))
        self.assertGreater(sum(r["waiting_frames"] for r in stress), 0)
        for (side, mode, name), runs in batches.items():
            if name == baseline:
                continue
            self.assertEqual(sum(r["stats"]["variant_hit"] for run in runs for r in run), 90)
            rows = runs[0]
            visit = next(r for r in rows if r["op"] == "shader" and r["step"] == 1)
            with patch.dict(visit["stats"], variant_compiled=True):
                with self.assertRaisesRegex(ValueError, "命中"):
                    surface_variants.check_frames(rows, side, mode, True, {}, set())
            with patch.dict(visit, hash="0"*64):
                with self.assertRaisesRegex(ValueError, "首个可见帧"):
                    surface_variants.check_frames(rows, side, mode, True, {}, set())

    def test_material_updates_keep_pixels_and_bound_uploads(self):
        folder = EVIDENCE / "material-updates"
        plan, batches = surface_updates.verify(folder / "stream.jsonl")
        self.assertEqual((plan["rounds"], plan["repeats"]), (10, 4))
        self.assertNotEqual(plan["files"]["full"], plan["files"]["sync"])
        self.assertEqual(plan["files"]["sync"], plan["files"]["async"])
        stress = surface_updates.verify_stress(folder)
        self.assertGreater(sum(r["waiting_frames"] for r in stress), 0)
        self.assertEqual(stress[0]["hash"], batches[256, "async"][0][0]["hash"])

    def test_relative_output_survives_player_working_directory(self):
        with tempfile.TemporaryDirectory(dir=".") as tmp:
            folder = Path(tmp).resolve().relative_to(Path.cwd().resolve()) / "trial"
            with patch.object(run.subprocess, "Popen", side_effect=InterruptedError) as spawn:
                with self.assertRaises(InterruptedError):
                    run.run(folder, "xgc", run.plan(["100000d"], 24, 100), 60)
            child_dir = Path(spawn.call_args.kwargs["env"]["GRID_DIR"])
            self.assertEqual(child_dir, folder.resolve())
            self.assertTrue((child_dir / "plan.txt").is_file())

    def test_default_threads_do_not_inherit_a_parent_override(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(run.os.environ, XGC_THREADS="4"):
            for n, expected in [(None, None), (1, "1"), (8, "8")]:
                with patch.object(run.subprocess, "Popen", side_effect=InterruptedError) as spawn:
                    with self.assertRaises(InterruptedError):
                        run.run(Path(tmp) / str(n), "xgc", run.plan(["100000d"], 24, 100), 60, n)
                    self.assertEqual(spawn.call_args.kwargs["env"].get("XGC_THREADS"), expected)
            self.assertEqual(run.os.environ["XGC_THREADS"], "4")

    def test_grid_extent_is_explicit_and_pixel_counts_are_strict(self):
        sizes = {"1280x720": None, "1600x900": "1600x900", "1920x1080": "1920x1080"}
        with tempfile.TemporaryDirectory() as tmp, patch.dict(run.os.environ, XGC_GRID_EXTENT="1920x1080"):
            root = Path(tmp)
            for size, expected in sizes.items():
                with patch.object(run.subprocess, "Popen", side_effect=InterruptedError) as spawn:
                    with self.assertRaises(InterruptedError):
                        run.run(root / size, "xgc", window_shadows.plan(32768), 60, 8, extent=size)
                    self.assertEqual(spawn.call_args.kwargs["env"].get("XGC_GRID_EXTENT"), expected)
            for engine, size in (("xgc", "1024x768"), ("unity", "1920x1080"), ("godot", "1600x900")):
                with self.assertRaises(ValueError):
                    run.run(root / engine, engine, window_shadows.plan(32768), 60, 8, extent=size)
            self.assertEqual(run.os.environ["XGC_GRID_EXTENT"], "1920x1080")
            (root / "32768-1024-0.rgba").write_bytes(bytes(1600*900*4))
            self.assertEqual(window_shadows.image(root, 32768, 1024, 0, "1600x900").size, (1600, 900))
            with self.assertRaises(ValueError):
                window_shadows.image(root, 32768, 1024, 0)
            with self.assertRaises(ValueError):
                coast_trace.check_extent({"extent": "1920x1080"}, [{"device": "Vulkan 1280x720"}])

    def test_stability_requires_both_frame_budget_and_throughput(self):
        self.assertTrue(stability.frame_stats([16666] * 100)["passed"])
        self.assertFalse(stability.frame_stats([16667] * 100)["passed"])
        rare = stability.frame_stats([11000] * 95 + [20000] * 5)
        self.assertFalse(rare["passed"])
        self.assertTrue(stability.frame_stats([11000] * 99 + [20000])["passed"])
        self.assertFalse(stability.frame_stats([11000] * 98 + [20000] * 2)["passed"])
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

    def test_p99_windows(self):
        names = ["start", "ordered", "aligned"]
        images = {}
        # 固定相位沿用优化前同一网格，禁止在扩展混合档时偷换原档负载。
        for file in ["motion-parallel-group", "motion-single-group"]:
            for row in map(json.loads, (EVIDENCE / f"{file}.jsonl").read_text().splitlines()):
                if row.get("side") == "group" and "case" in row:
                    images[row["case"]] = row["png_sha256"]
        probe = self.check_dynamic("p99-probe", ["baseline"], 8, 175000, images, long_frames=1000)
        self.assertEqual(probe["binaries"]["baseline"], json.loads(
            (EVIDENCE / "motion-parallel-group.jsonl").read_text().splitlines()[0])["binaries"]["group"])
        data = self.check_dynamic("p99-parallel", names, 8, 175000, images,
                                  long_pass=False, missed=(1,))
        single = self.check_dynamic("p99-single", names, 1, 100000, images)
        self.assertEqual((data["percentile"], single["percentile"]), (99, 99))
        self.assertIs(single["default_threads"], True)
        self.assertIs(data["default_threads"], False)
        self.assertEqual(data["binaries"], single["binaries"])
        scores = self.check_shadow_windows("p99-mixed", names, data["binaries"])
        baseline = self.check_shadow_windows("p99-mixed-probe", ["start"], {"start": data["binaries"]["start"]})
        self.assertEqual(baseline[0], scores[0])
        names = ["start", "aligned", "slices"]
        final = self.check_dynamic("p99-parallel-slices", names, 8, 175000, images)
        control = self.check_dynamic("p99-single-slices", names, 1, 100000, images)
        self.assertEqual((final["percentile"], control["percentile"]), (99, 99))
        self.assertIs(control["default_threads"], True)
        self.assertIs(final["default_threads"], False)
        self.assertEqual(final["binaries"], control["binaries"])
        for name in names[:2]:
            self.assertEqual(data["binaries"][name], final["binaries"][name])
        self.assertEqual(scores, self.check_shadow_windows("p99-mixed-slices", names, final["binaries"]))
        self.assertEqual(scores, self.check_shadow_windows("p99-mixed-repeat", names, final["binaries"]))
        # 保留受争用的完整测量，逐帧复算还须准确复现失败轮次。
        repeat = self.check_dynamic("p99-parallel-repeat", names[1:], 8, 175000, images,
                                    long_pass=False, missed=(3, 4, 5))
        self.assertEqual(repeat["percentile"], 99)
        self.assertEqual(repeat["binaries"], {name: final["binaries"][name] for name in names[1:]})
        isolated = self.check_dynamic("p99-parallel-isolated", names[1:], 8, 175000, images,
                                      long_pass=False)
        self.assertEqual(isolated, repeat)
        monitored = self.check_dynamic("p99-parallel-monitored", names[1:], 8, 175000, images)
        self.assertEqual(monitored, repeat)
        binaries = json.loads((EVIDENCE / "surface-builtin.jsonl").read_text().splitlines()[0])["binaries"]
        for count, threads in [(100000, 1), (175000, 8), (200000, 8)]:
            # 扩展到二十万时第三轮与长测均超限。复算必须还原两次失败。
            challenge = count == 200000
            grid = self.check_dynamic(f"surface-grid-{count}", ["slices", "surface"], threads, count,
                                      images, long_pass=not challenge, missed=(3,) if challenge else ())
            self.assertEqual(grid["percentile"], 99)
            self.assertEqual(grid["binaries"], binaries)
            self.assertEqual(grid["default_threads"], threads == 1)
        transition = self.check_dynamic("surface-transition", ["slices", "surface"], 1, 100000,
                                        images, static_frames=1000)
        self.assertEqual(transition["binaries"], binaries)
        self.assertTrue(transition["default_threads"])
        self.assertEqual(transition["percentile"], 99)
        programs = self.stream_programs()
        self.assertEqual(programs["surface"], binaries["surface"])
        for prefix, candidate in [("grid", "streams"), ("final", "resident")]:
            for count in [100000, 175000, 200000]:
                names = ["surface", candidate]
                header = self.check_dynamic(f"span-{prefix}-{count}", names,
                                            1 if count == 100000 else 8, count, images,
                                            static_frames=1000)
                self.assertEqual(header["binaries"], {k: programs[k] for k in names})
                self.assertEqual(header["percentile"], 99)
                self.assertEqual(header["default_threads"], count == 100000)
        limit = self.check_dynamic("span-limit-300000", ["surface", "resident"], 8, 300000,
                                   images, static_frames=1000)
        self.assertEqual(limit["binaries"], {k: programs[k] for k in ["surface", "resident"]})
        self.assertEqual(limit["percentile"], 99)
        self.assertFalse(limit["default_threads"])
        for count in [100000, 175000, 200000, 300000]:
            names = ["resident", "ordered"]
            if count == 200000:
                names.insert(0, "surface")
            header = self.check_dynamic(f"span-order-{count}", names,
                                        1 if count == 100000 else 8, count, images,
                                        static_frames=1000)
            self.assertEqual(header["percentile"], 99)
            self.assertEqual(header["default_threads"], count == 100000)
            self.assertEqual(header["binaries"], {k: programs[k] for k in names})

    def stream_programs(self):
        def programs(file):
            return json.loads((EVIDENCE / f"span-{file}.jsonl").read_text().splitlines()[0])["binaries"]

        first = programs("mixed")
        final = programs("final-mixed")
        self.assertEqual(first["streams"], final["streams"])
        combined = first | final
        order = programs("order-200000")
        for name in ("surface", "resident"):
            self.assertEqual(order[name], combined[name])
        combined["ordered"] = order["ordered"]
        self.assertEqual(len(set(combined.values())), 5)
        return combined

    def test_shadow_stream_and_residency(self):
        binaries = self.stream_programs()
        def check(file, names, size, rounds=5, shader=None, quality=False, frames=100):
            return self.check_shadow_windows(f"span-{file}", names, {k: binaries[k] for k in names},
                                             size, rounds, shader, quality, frames)

        base, filtered, _ = check("mixed", ["surface", "band", "streams"], 16128, quality=True)
        ref = json.loads((EVIDENCE / "surface-builtin.jsonl").read_text().splitlines()[1])
        self.assertEqual(base, ref["rgba_sha256"])
        pair = ["streams", "resident"]
        self.assertEqual(check("final-mixed", pair, 16128, 20)[0], filtered)
        large = check("large", pair, 20736)[0]
        self.assertEqual(check("order-mixed", ["resident", "ordered"], 20736)[0], large)
        rain = check("large-rain", ["resident"], 20736, shader="examples/rain.wgsl")[0]
        self.assertEqual(check("order-rain", ["ordered"], 20736, shader="examples/rain.wgsl")[0], rain)
        self.assertEqual(check("long-mixed", ["ordered"], 20736, rounds=1, frames=6000)[0], large)
        self.assertEqual(check("long-rain", ["ordered"], 20736, rounds=1, frames=6000,
                               shader="examples/rain.wgsl")[0], rain)
        for key in large:
            self.assertNotEqual(large[key], rain[key])

    def test_shadow_long_run_cannot_replace_short_pairs(self):
        with self.assertRaises(ValueError):
            window_shadows.measure(None, ["a"], 20736, True, 1, None)
        with self.assertRaises(ValueError):
            window_shadows.measure(None, ["a", "b"], 20736, True, 1, None, True)
        with self.assertRaises(ValueError):
            window_shadows.measure(None, ["a"], 20736, True, 5, None, True)

    def test_shadow_long_stats_keep_streaks_across_blocks(self):
        dt = [16666] * 6000
        dt[99:106] = [16667] * 7
        self.assertEqual(surface_report.long_stats(dt), {
            "p999_us": 16667, "max_streak": 7, "late_blocks": 2, "over_p99_blocks": 1,
        })
        with self.assertRaises(ValueError):
            surface_report.long_stats(dt[:-1])

    def test_trace_rejects_missing_or_reordered_cpu_markers(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "x.trace"
            points = [[r, name, i] for r in range(frame_phases.WARM + 1)
                      for i, name in enumerate(frame_phases.MOVING if r else frame_phases.COMMON)]
            path.write_text(json.dumps(points))
            rows = frame_phases.read_points(path, "200000-1", 1)["phase_ns"]
            self.assertEqual(sum(rows[-1]), len(frame_phases.MOVING) - 1)
            for bad in [points[:-1], points[1:], [points[1], points[0], *points[2:]],
                        [*points[:-1], [frame_phases.WARM, "events", 0]]]:
                path.write_text(json.dumps(bad))
                with self.assertRaises(ValueError):
                    frame_phases.read_points(path, "200000-1", 1)

    def test_trace_reconstructs_render_segments_around_acquire(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "x.trace"
            points = []
            for r in range(frame_phases.WARM + 1):
                names = ("update hierarchy " + ("mapping rigid clusters " if r else "")
                         + "list visibility shadows prepare upload main ready acquire finish present events")
                at = 0
                for name in names.split():
                    at += {"ready": 3, "acquire": 200, "finish": 7}.get(name, 1)
                    points.append([r, name, at])
            path.write_text(json.dumps(points))
            data = frame_phases.read_points(path, "200000-1", 1)
            steps = data["phase_ns"][-1]
            self.assertEqual(steps[2], 200)
            self.assertEqual(steps[-3], 10)
            self.assertEqual(data["pre_acquire_ns"], [3] * (frame_phases.WARM + 1))
            self.assertEqual(sum(steps), at)
            for bad in [points[:-5] + points[-4:], points[:-5] + [points[-4], points[-5]] + points[-3:],
                        points[:-5] + [[frame_phases.WARM, "ready", 0]] + points[-4:]]:
                path.write_text(json.dumps(bad))
                with self.assertRaises(ValueError):
                    frame_phases.read_points(path, "200000-1", 1)

    def test_rotating_cascade_images(self):
        initial = self.check_sweep("sweep")
        # 覆盖修正和斜率偏置各做了一次独立实测，图像误差升高的证据不可删掉。
        slope = self.check_sweep("slope")
        center = self.check_sweep("center")
        for scores in [slope, center]:
            for size in shadow_sweep.SIZES:
                self.assertEqual(initial[f"before/before-{size}"], scores[f"before/before-{size}"])
        for size in shadow_sweep.SIZES:
            for reference in ["before", "after"]:
                for data, improves in [(initial, False), (slope, False), (center, True)]:
                    a = data[f"{reference}/before-{size}"]
                    b = data[f"{reference}/after-{size}"]
                    for x, y in zip(a, b, strict=True):
                        self.assertEqual(y < x, improves)

    def check_sweep(self, version):
        source = EVIDENCE / f"cascade-{version}.jsonl"
        header, *frames = map(json.loads, source.read_text().splitlines())
        self.assertTrue(header["device"])
        self.assertEqual([r["frame"] for r in frames], list(range(25)))
        keys = {f"{side}-{size}" for side in ("before", "after") for size in (0, 512, 1024, 2048)}
        scores = {f"{ref}/{side}-{size}" for ref in ("before", "after")
                  for side in ("before", "after") for size in (512, 1024)}
        for i, frame in enumerate(frames):
            hashes = frame["hashes"]
            self.assertEqual(set(hashes), keys)
            self.assertTrue(all(len(bytes.fromhex(x)) == 32 for x in hashes.values()))
            self.assertEqual(hashes["before-0"], hashes["after-0"])
            self.assertTrue(all(hashes[k] != hashes["before-0"] for k in keys if not k.endswith("-0")))
            self.assertEqual(set(frame["scores"]), scores)
            for values in frame["scores"].values():
                self.assertEqual(len(values), 3 if i else 2)
                self.assertTrue(all(isinstance(v, int) and v >= 0 for v in values))
        self.assertEqual(len({r["hashes"]["after-0"] for r in frames}), 25)
        totals = shadow_sweep.summarize(source)
        for ref in ["before", "after"]:
            for side in ["before", "after"]:
                self.assertLess(totals[f"{ref}/{side}-1024"][0], totals[f"{ref}/{side}-512"][0])
        return totals

    def test_frame_phase_capture(self):
        images = {}
        programs = self.stream_programs()
        for file in ["traced", "streams", "resident", "ordered"]:
            capture = EVIDENCE / f"phases-{file}.jsonl"
            header, *rows = map(json.loads, capture.read_text().splitlines())
            self.assertEqual(header["plan"], frame_phases.CASES)
            self.assertEqual(header["common"], frame_phases.COMMON)
            self.assertEqual(header["moving"], frame_phases.MOVING)
            self.assertIn("threads=8", header["device"].split())
            self.assertEqual(len(bytes.fromhex(header["binary"])), 32)
            if file in programs:
                self.assertEqual(header["binary"], programs[file])
            for line, row in zip(header["plan"].splitlines(), rows, strict=True):
                n, mode, _, _, warm, frames = map(int, line.split())
                key = row["case"]
                self.assertEqual(key, f"{n}-{mode}")
                frame_phases.validate(row)
                self.assertEqual(len(row["frame_us"]), frames)
                if file != "traced":
                    if mode == 1:
                        expected = [n * 96] * 2 + [n * 16] * (frames + warm - 2)
                    elif mode == 0:
                        expected = [n * 96] + [0] * (frames + warm - 1)
                    else:
                        expected = [(n + 1) * 96] * (frames + warm)
                    self.assertEqual(row["upload_bytes"], expected)
                # 核更换后只有带阴影的图片会变化。
                if mode != 3 or file != "traced":
                    self.assertEqual(images.setdefault(key, row["png_sha256"]), row["png_sha256"])

    def test_surface_shader_and_larger_shadow_workload(self):
        def header(file):
            return json.loads((EVIDENCE / f"{file}.jsonl").read_text().splitlines()[0])

        previous = header("p99-parallel-monitored")["binaries"]["slices"]
        current = header("surface-builtin")["binaries"]["surface"]
        self.assertNotEqual(previous, current)
        base = self.check_shadow_windows("surface-before", ["slices"], {"slices": previous}, 16128)
        for name, shader in [("builtin", None), ("identity", "src/surface_default.wgsl")]:
            actual = self.check_shadow_windows(f"surface-{name}", ["slices", "surface"],
                                               {"slices": previous, "surface": current}, 16128, 20, shader)
            self.assertEqual(actual, base)
        rain = self.check_shadow_windows("surface-rain", ["surface"], {"surface": current},
                                         16128, 5, "examples/rain.wgsl")
        for key, value in base[0].items():
            self.assertNotEqual(rain[0][key], value)

    def test_project_material_shaders(self):
        def first(file):
            return json.loads((EVIDENCE / f"project-{file}.jsonl").read_text().splitlines()[0])

        previous = self.stream_programs()["ordered"]
        binaries = first("default")["binaries"] | first("tuned-default")["binaries"]
        self.assertEqual(binaries["ordered"], previous)
        self.assertEqual(len(set(binaries.values())), 3)
        outputs = {}
        for name, programs, rounds, source in [
            ("default", ["ordered", "bound"], 20, None),
            ("inert", ["ordered", "bound"], 20, "identity"),
            ("combined", ["bound"], 5, "materials"),
            ("long", ["bound"], 1, "materials"),
            ("tuned-default", ["ordered", "tuned"], 20, None),
            ("tuned-inert", ["ordered", "tuned"], 20, "identity"),
            ("tuned-mixed", ["bound", "tuned"], 20, "materials"),
            ("tuned-long", ["tuned"], 1, "materials"),
            ("repeat-default", ["ordered", "tuned"], 20, None),
            ("repeat-mixed", ["bound", "tuned"], 20, "materials"),
        ]:
            actual = self.check_shadow_windows(
                f"project-{name}", programs, {k: binaries[k] for k in programs},
                16128, rounds, source, frames=6000 if rounds == 1 else 100,
                surface_all=name in ("tuned-mixed", "repeat-mixed"),
            )
            custom = source == "materials"
            self.assertEqual(outputs.setdefault(custom, actual), actual)
        before = json.loads((EVIDENCE / "span-final-mixed.jsonl").read_text().splitlines()[1])
        self.assertEqual(before["rgba_sha256"], outputs[False][0])
        for key, value in outputs[False][0].items():
            self.assertNotEqual(outputs[True][0][key], value)

    def test_surface_repeat_pairs(self):
        base = EVIDENCE / "project-tuned-default.jsonl"
        repeat = EVIDENCE / "project-repeat-default.jsonl"
        with patch("builtins.print") as output:
            surface_report.report(base, repeat)
            rows = [call.args for call in output.call_args_list if "fps" in call.args]
            self.assertEqual([(row[0], row[6]) for row in rows], [("ordered", 40), ("tuned", 40)])
        with self.assertRaises(ValueError):
            surface_report.report(base, base)
        with self.assertRaises(ValueError):
            surface_report.report(base, EVIDENCE / "project-tuned-inert.jsonl")

    def test_material_update_windows(self):
        def header(name):
            return json.loads((EVIDENCE / f"{name}.jsonl").read_text().splitlines()[0])

        names = ["mapped", "streamed"]
        binaries = header("updates-window")["binaries"]
        self.assertEqual(binaries["mapped"], header("maps-coast")["binaries"]["mapped"])
        self.assertNotEqual(binaries["mapped"], binaries["streamed"])
        for tag, bodies, rounds, earlier in (("window", 16128, 20, "maps-coast"),
                                            ("heavy", 20736, 5, "maps-stress")):
            actual = self.check_shadow_windows(f"updates-{tag}", names, binaries, bodies,
                                               rounds, "coast", surface_all=True)
            image = json.loads((EVIDENCE / f"{earlier}.jsonl").read_text().splitlines()[1])
            self.assertEqual(actual[0], image["rgba_sha256"])
        for repeat in ("b", "c", "d"):
            other = self.check_shadow_windows(f"updates-heavy-{repeat}", names, binaries,
                                              20736, 5, "coast", surface_all=True)
            self.assertEqual(actual, other)
        long = self.check_shadow_windows("updates-long", ["streamed"],
                                         {"streamed": binaries["streamed"]},
                                         20736, 1, "coast", frames=6000)
        self.assertEqual(actual, long)

    def test_surface_texture_arrays(self):
        def header(file):
            return json.loads((EVIDENCE / file).read_text().splitlines()[0])

        binaries = header("maps-builtin.jsonl")["binaries"]
        self.assertEqual(binaries["tuned"], header("project-tuned-long.jsonl")["binaries"]["tuned"])
        self.assertNotEqual(binaries["mapped"], binaries["tuned"])
        outputs = {}
        for case, shader in [("builtin", None), ("surface", "materials"), ("neutral", "neutral"),
                             ("coast", "coast"), ("long", "coast")]:
            programs = ["mapped"] if shader == "coast" else ["tuned", "mapped"]
            result = self.check_shadow_windows(
                f"maps-{case}", programs, {k: binaries[k] for k in programs},
                16128, 1 if case == "long" else 20, shader,
                frames=6000 if case == "long" else 100, surface_all=case == "surface")
            self.assertEqual(result[0], result[1])
            outputs[case] = result
        self.assertEqual(outputs["coast"], outputs["long"])
        self.assertEqual(outputs["builtin"], outputs["neutral"])
        stress = {"mapped": binaries["mapped"]}
        short = self.check_shadow_windows("maps-stress", ["mapped"], stress, 20736, 5, "coast")
        long = self.check_shadow_windows("maps-stress-long", ["mapped"], stress, 20736, 1,
                                         "coast", frames=6000)
        self.assertEqual(short, long)
        for name, previous in [("builtin", "default"), ("surface", "mixed")]:
            before = EVIDENCE / f"project-tuned-{previous}.jsonl"
            self.assertEqual(outputs[name][0], json.loads(before.read_text().splitlines()[1])["rgba_sha256"])
            for key, value in outputs[name][0].items():
                self.assertNotEqual(value, outputs["coast"][0][key])

    def material_digests(self, source_name):
        # Git 检出和复制恒等函数时的行尾可能不同。分别按两种行尾复原清单。
        render = EVIDENCE.parents[1] / "crates" / "xgc-render"
        identity = source_name == "identity"
        materials = render / "examples" / ("materials" if identity else source_name)
        for text_eol in ("\n", "\r\n"):
            for shader_eol in ("\n", "\r\n"):
                files = {}
                for path in materials.rglob("*"):
                    if not path.is_file():
                        continue
                    if path.suffix == ".png":
                        files[path.relative_to(materials).as_posix()] = hashlib.sha256(path.read_bytes()).hexdigest()
                        continue
                    # 这些窗口记录采集于整数原点引入之前。按采集时的文件摘要重建清单。
                    if source_name == "materials" and path.relative_to(materials).as_posix() == "Shaders/Rock.wgsl":
                        files["Shaders/Rock.wgsl"] = LOCAL["materials/Shaders/Rock.wgsl"][int(shader_eol == "\r\n")]
                        continue
                    shader = path.suffix == ".wgsl"
                    source = render / "src/surface_default.wgsl" if identity and shader else path
                    line = shader_eol if shader else text_eol
                    text = source.read_text(encoding="utf-8").replace("\n", line)
                    files[path.relative_to(materials).as_posix()] = hashlib.sha256(text.encode()).hexdigest()
                yield hashlib.sha256(json.dumps(files, sort_keys=True).encode()).hexdigest()

    def check_shadow_windows(self, file, names, binaries, count=9216, rounds=5, shader=None,
                             quality_change=False, frames=100, surface_all=False, resolution=1024):
        path = EVIDENCE / f"{file}.jsonl"
        header, *data = map(json.loads, path.read_text().splitlines())
        self.assertEqual(header["binaries"], binaries)
        grid = {9216: "128 72", 16128: "168 96", 20736: "192 108", 24336: "208 117",
                32768: "256 128"}[count]
        plan = f"{count} 3 {grid} 24 {frames}\n"
        self.assertEqual(window_shadows.plan(count, frames), plan)
        self.assertEqual(header["plan"], plan)
        if count != 9216:
            self.assertEqual(header["identical"], not quality_change)
            self.assertEqual(header["rounds"], rounds)
            self.assertEqual(header.get("surface_all", False), surface_all)
            if shader in ("identity", "materials", "neutral", "coast"):
                self.assertIn(header["surface_sha256"], set(self.material_digests(shader)))
            elif shader == "examples/rain.wgsl":
                self.assertIn(header["surface_sha256"], LOCAL["rain.wgsl"])
            elif shader:
                source = EVIDENCE.parents[1] / "crates" / "xgc-render" / shader
                # 工作树行尾由 Git 配置决定，证据保留当时实际加载的文件摘要。
                text = source.read_text(encoding="utf-8")
                self.assertIn(header["surface_sha256"], {
                    hashlib.sha256(text.replace("\n", eol).encode()).hexdigest()
                    for eol in ("\n", "\r\n")
                })
            else:
                self.assertIsNone(header["surface_sha256"])
        self.assertEqual([header[k] for k in ("threads", "bodies", "receivers", "models",
                                               "materials", "cascades", "resolution")],
                         [8, count, 1, 3, 8, 4, resolution])
        records = {r["side"]: r for r in data if "errors" in r}
        base, final = records[names[0]], records[names[-1]]
        for name in names[1:-1]:
            for field in ("rgba_sha256", "errors"):
                expected = final if name in ("aligned", "band") else base
                self.assertEqual(records[name][field], expected[field])
        for r in records.values():
            self.assertEqual(len(set(r["rgba_sha256"].values())), 16)
            for f in range(4):
                self.assertEqual(r["rgba_sha256"][f"0-{f}"], base["rgba_sha256"][f"0-{f}"])
                for size in (512, 1024):
                    values = r["errors"][f"{size}-{f}"]
                    self.assertEqual(len(values), 3 if f else 2)
                    self.assertGreater(min(values), 0)
        if count != 9216 and not quality_change:
            self.assertEqual(base["rgba_sha256"], final["rgba_sha256"])
            self.assertEqual(base["errors"], final["errors"])
        elif len(names) > 1:
            for size in (512, 1024):
                before, after = (window_shadows.totals(r["errors"], size) for r in (base, final))
                self.assertTrue(all(x < y for x, y in zip(after, before, strict=True)))
        rows = iter(r for r in data if "round" in r)
        devices = set()
        for i in range(1, rounds + 1):
            for side in names if i % 2 else names[::-1]:
                r = next(rows)
                self.assertEqual((r["round"], r["side"], r["draws"]), (i, side, 3))
                if shader and (surface_all or side == names[-1]):
                    self.assertGreater(r["compile_us"], 0)
                else:
                    self.assertNotIn("compile_us", r)
                if shader in ("neutral", "coast") and (surface_all or side == names[-1]):
                    size, layers = (4, 3) if shader == "neutral" else (256, 6)
                    texels = sum((size >> i) ** 2 for i in range(size.bit_length()))
                    self.assertEqual(r["map_bytes"], texels * layers * 4)
                    self.assertGreaterEqual(r["ready_us"], r["compile_us"])
                else:
                    self.assertNotIn("map_bytes", r)
                    self.assertNotIn("ready_us", r)
                self.assertIn("threads=8", r["device"].split())
                devices.add(r["device"])
                dt = r["frame_us"]
                self.assertEqual(len(dt), frames)
                check_workers(f"{count}-3", r["workers"], 8, frames)
                self.assertTrue(all(0 < u <= t for u, t in zip(r["update_us"], dt, strict=True)))
                for field, expected in stability.frame_stats(dt).items():
                    self.assertEqual(r[field], expected)
        self.assertEqual(len(devices), 1)
        self.assertIsNone(next(rows, None))
        return base["rgba_sha256"], final["rgba_sha256"], final["errors"]

    def test_coast_caster_shares_motion_and_keeps_the_strict_long_run_gate(self):
        prefix = "coast-casters"
        root = EVIDENCE / prefix
        names = ["grid-cs", "grid-cp"]
        pair = json.loads((root / "pair-20736.jsonl").read_text().splitlines()[0])["binaries"]
        self.assertEqual(list(pair), names)
        self.assertEqual(len(set(pair.values())), 2)
        for n in (20736, 24336):
            short = root / f"pair-{n}.jsonl"
            shots = self.check_shadow_windows(f"{prefix}/pair-{n}", names, pair, n, 5, "coast",
                                              surface_all=True)
            single = {names[0]: pair[names[0]]}
            self.assertEqual(shots, self.check_shadow_windows(
                f"{prefix}/before-{n}", names[:1], single, n, 5, "coast"))
            self.assertEqual(shots, self.check_shadow_windows(
                f"{prefix}/profile-{n}", names, pair, n, 5, "coast", surface_all=True))
            before = coast_trace.analyze(root / f"before-{n}.jsonl", shadows=True)
            trials = coast_trace.analyze(root / f"profile-{n}.jsonl", shadows=True)
            self.assertEqual([sum(t*60 > 1_000_000 for t, _ in data)
                              for data in [*before.values(), *trials.values()]],
                             [1, 6, 1] if n == 20736 else [33, 23, 36])
            for start in range(0, 500, 100):
                for indices in ((5,), (12, 16)):
                    elapsed = [median(sum(cpu[i] for i in indices)
                                      for t, cpu in trials[name][start:start+100]) for name in names]
                    self.assertLess(elapsed[1], elapsed[0])
            for tag, version in zip(("baseline", "candidate"), names, strict=True):
                stem = f"{tag}-{n}"
                path = root / (stem + ".jsonl")
                replay = self.check_shadow_windows(
                    f"{prefix}/{stem}", [version], {version: pair[version]}, n, 1, "coast", frames=6000)
                if tag == "baseline" and n == 20736:
                    with self.assertRaisesRegex(ValueError, "7 张"):
                        coast_trace.verify_replay(short, path)
                    delta = json.loads((root / "baseline-20736-delta.json").read_text())
                    changes = {k: [v, replay[0][k]] for k, v in shots[0].items() if v != replay[0][k]}
                    self.assertEqual(changes, {k: v["hashes"] for k, v in delta.items()})
                    pixels = [p for v in delta.values() for p in v["pixels"]]
                    self.assertEqual(len(pixels), 8)
                    self.assertTrue(all(a-b == 1 for x, y, c, a, b in pixels))
                    continue
                late = coast_trace.verify_replay(short, path)
                self.assertEqual(shots, replay)
                if tag == "candidate":
                    self.assertEqual(late, [3, 9, 4, 9, 3, 9] if n == 20736 else [71, 75, 84, 87, 80, 76])

    def test_coast_gpu_clock_and_shadow_stages_reject_invalid_measurements(self):
        folder = "coast-casters"
        root = EVIDENCE / folder
        for n in (20736, 24336):
            src = root / f"device-{n}.jsonl"
            meta, *rows = map(json.loads, src.read_text().splitlines())
            shots = self.check_shadow_windows(f"{folder}/device-{n}", ["grid-cg"], meta["binaries"],
                                              n, 5, "coast")
            ref = next(r for r in map(json.loads, (root / f"pair-{n}.jsonl").read_text().splitlines())
                       if "errors" in r)
            self.assertEqual(shots[1:], (ref["rgba_sha256"], ref["errors"]))
            data = coast_trace.analyze(src, device=True)["grid-cg"]
            self.assertEqual(len(data), 500)
            self.assertTrue(all(len(t) == 28 and t[-4] >= max(t[-3:]) and t[-3] >= max(t[-8:-4])
                                for _, t in data))
            self.assertEqual(sum(t[-4]*60 > 10**9 for _, t in data), 0)
            self.assertEqual(sum(dt*60 > 1_000_000 for dt, _ in data), 1 if n == 20736 else 32)
        frame = next(r for r in rows if "round" in r)
        gpu = frame["gpu"]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "corrupt.jsonl"
            for row, i, value in [(frame["shadow_steps"][0], 1, 0),
                                  (frame["shadow_steps"][-1][0], 3, 10**12),
                                  (gpu["boundaries"][24], 1, 0),
                                  (gpu["submissions"][0], 1, 10**12),
                                  (gpu["passes"][-1], 2, 0)]:
                saved, row[i] = row[i], value
                path.write_text("\n".join(map(json.dumps, [meta, *rows])))
                with self.assertRaises(ValueError):
                    coast_trace.analyze(path, device=True)
                row[i] = saved

    def test_coast_lighting_replay_cross_checks_the_game_hdr_and_each_material_view(self):
        root = EVIDENCE / "coast-casters"
        for size, n in (("layers", 24336), ("small", 20736)):
            ref = root / f"pair-{n}.jsonl"
            original = None
            for tag in ("baseline", "candidate"):
                source = root / f"{size}-{tag}.jsonl"
                rows = list(map(json.loads, source.read_text().splitlines()))
                expected = [(100, 8, [], []), (6000, 8, [], [])]
                if n == 24336:
                    expected.insert(1, (6000, 1, [], []))
                self.assertEqual(coast_probe.compare(source, ref), expected)
                baseline = rows[0]["layers"]
                self.assertEqual(len(set(baseline.values())), 8)
                self.assertEqual(rows[0]["key"], "1024-0")
                if original is not None:
                    for key in ("planes", "layers", "rgba_sha256"):
                        self.assertEqual(rows[0][key], original[key])
                original = rows[0]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "layers.jsonl"
            rows = rows[:1]
            rows[0]["layers"]["restored"] = "0"*64
            path.write_text(json.dumps(rows[0]))
            self.assertEqual(coast_probe.compare(path, ref), [(100, 8, ["restored-vs-game"], [])])
            del rows[0]["layers"]["open"]
            path.write_text(json.dumps(rows[0]))
            with self.assertRaisesRegex(ValueError, "分层"):
                coast_probe.compare(path, ref)

    def test_four_coast_poses_measure_all_cascade_planes(self):
        root = EVIDENCE / "coast-casters"
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "sample.depth"
            path.write_bytes(struct.pack("<16f", *([1.]*8 + [0.75, 0.5, 0., 1.] + [1.]*4)))
            sample = coast_probe.depth_coverage(path, 2)
            self.assertEqual([layer["covered"] for layer in sample["layers"]], [0, 0, 3, 0])
            self.assertEqual(sample["layers"][2]["nearest"], 0)
            matrix = [2, 0, 0, 0, 0, 0, -1, 0, 0, 0.5, 0, 0, 0, -3, 0, 1]
            frame = bytearray(1008)
            struct.pack_into("<64f", frame, 256, *matrix*4)
            path.with_suffix(".frame").write_bytes(frame)
            row = dict(key="2-0", planes=dict(depth=[64, sample["sha256"]],
                                                frame=[1008, hashlib.sha256(frame).hexdigest()]))
            result = coast_probe.cascade_coverage(path, row)
            self.assertEqual([layer["world_z"] for layer in result["layers"]], [[4., 8.]]*4)
            row["planes"]["frame"][1] = "f"*64
            with self.assertRaisesRegex(ValueError, "帧参数"):
                coast_probe.cascade_coverage(path, row)
            path.write_bytes(struct.pack("<16f", *([1.]*15 + [float("nan")])))
            with self.assertRaisesRegex(ValueError, "范围"):
                coast_probe.depth_coverage(path, 2)
        clear = hashlib.sha256(struct.pack("<f", 1.) * 1024**2).hexdigest()
        for n, label in [(20736, "small"), (24336, "layers")]:
            first = json.loads((root / f"{label}-candidate.jsonl").read_text().splitlines()[0])
            first["coverage"] = json.loads((root / f"coverage-{n}.json").read_text())
            other = list(map(json.loads, (root / f"phases-{n}.jsonl").read_text().splitlines()))
            self.assertEqual(len(other), 3)
            for i, row in enumerate([first, *other]):
                for field in ("program", "sha256", "plan", "surface_sha256", "device", "rgba_sha256"):
                    self.assertEqual(row[field], first[field])
                self.assertEqual(row["key"], f"1024-{i}")
                coverage = row["coverage"]
                self.assertEqual(coverage["size"], 1024)
                self.assertEqual(row["planes"]["depth"], [16 * 1024**2, coverage["sha256"]])
                layers = coverage["layers"]
                for layer in layers[:3]:
                    self.assertEqual((layer["covered"], layer["nearest"], layer["sha256"]), (0, 1., clear))
                    self.assertGreater(layer["world_z"][0], 20)
                self.assertTrue(layers[3]["world_z"][0] < -5 < 2 < layers[3]["world_z"][1])
                self.assertEqual(len(layers), 4)
                self.assertTrue(0 < layers[3]["covered"] <= 1024**2)
                self.assertTrue(0 <= layers[3]["nearest"] < 1)

    def test_coast_caster_single_model_controls_use_the_measured_programs(self):
        folder = "coast-casters"
        versions = self.check_town_grids(folder, ["grid-cs", "grid-cg"])
        for n in (20736, 24336):
            for name, label in (("grid-cs", "before"), ("grid-cg", "device")):
                source = EVIDENCE / folder / f"{label}-{n}.jsonl"
                self.assertEqual(json.loads(source.read_text().splitlines()[0])["binaries"],
                                 {name: versions[name]})

    def test_coast_cascade_work_depth_and_device_samples(self):
        folder = "coast-cascades"
        root = EVIDENCE / folder
        versions = {}
        late_counts = {
            "es-coast-long-20736": 0,
            "es-coast-long-24336": 1,
            "es-depth-long-24336": 460,
            "ec-depth-long-24336": 467,
            "ef-coast-long-20736": 1,
            "ef-depth-long-24336": 18,
        }

        def check(stem, names, n, frames=100):
            source = root / f"{stem}.jsonl"
            meta, *rows = map(json.loads, source.read_text().splitlines())
            self.assertEqual(list(meta["binaries"]), names)
            for v, sha in meta["binaries"].items():
                self.assertEqual(versions.setdefault(v, sha), sha)
            scene = "terraces" if "depth" in stem or "terraces" in stem else "coast"
            self.assertEqual(meta["layout"], scene)
            for row in rows:
                if "round" not in row:
                    continue
                version = row["side"]
                work = [12, 0]
                if scene == "coast" and version != "grid-ec":
                    work = [3, (n+1)*3]
                if scene == "terraces" and version == "grid-ef":
                    work = [12, 63795]
                cascade_views.work(row["shadow_work"], scene, n, frames, work)
            return self.check_shadow_windows(
                f"{folder}/{stem}", names, meta["binaries"], n, 1 if frames == 6000 else 5,
                "coast", frames=frames, surface_all=len(names) == 2)

        for tag, layout, n in [("coast", "coast", 20736), ("coast", "coast", 24336),
                               ("depth", "terraces", 24336)]:
            base = f"before-{layout}-{n}"
            expected = check(base, ["grid-ec"], n)
            coast_trace.analyze(root / f"{base}.jsonl", device=True)
            if layout == "coast":
                previous = EVIDENCE / f"coast-casters/pair-{n}.jsonl"
                image = next(r for r in map(json.loads, previous.read_text().splitlines()) if "errors" in r)
                self.assertEqual(expected[1:], (image["rgba_sha256"], image["errors"]))
            for a, b in (("ec", "es"), ("es", "ef")):
                names = [f"grid-{a}", f"grid-{b}"]
                stub = f"{b}-{tag}"
                pair = f"{stub}-pair-{n}"
                timed = f"{stub}-device-{n}"
                self.assertEqual(check(pair, names, n), expected)
                self.assertEqual(check(timed, names, n), expected)
                values = cascade_views.compare(root / f"{pair}.jsonl", root / f"{timed}.jsonl")
                self.assertEqual(list(values), names)
                views = [root / f"{v}-{layout}-{n}-views.jsonl" for v in (a, b)]
                cascade_views.verify(root / f"{pair}.jsonl", views)
                if (tag, b) in (("coast", "es"), ("depth", "ef")):
                    for key in ("cascades_ns", "p99_us"):
                        before, after = [values[name][key] for name in names]
                        self.assertEqual(len(after), 5)
                        for old, new in zip(before, after, strict=True):
                            self.assertLess(new, old)

            if layout == "coast":
                primary = root / f"ef-coast-pair-{n}.jsonl"
                header, _ = surface_report.load_batch(primary)
                for index in range(2, 5):
                    extra = f"ef-coast-repeat{index}-{n}"
                    meta, _ = surface_report.load_batch(root / f"{extra}.jsonl")
                    self.assertEqual(meta, header)
                    self.assertEqual(check(extra, ["grid-es", "grid-ef"], n), expected)

            for v in (["es", "ef"] if n == 20736 else ["ec", "es", "ef"]):
                stem = f"{v}-{tag}-long-{n}"
                replay = check(stem, ["grid-" + v], n, frames=6000)
                short = root / f"{'ef' if v == 'ef' else 'es'}-{tag}-pair-{n}.jsonl"
                long = root / (stem + ".jsonl")
                if stem in ("ec-coast-long-24336", "ef-coast-long-24336"):
                    with self.assertRaisesRegex(ValueError, "1 张.*512-0"):
                        coast_trace.verify_replay(short, long)
                    delta = json.loads((root / "ec-delta.json").read_text())
                    self.assertEqual(delta, json.loads((root / "ef-coast-24336-delta.json").read_text()))
                    self.assertEqual(json.loads(long.read_text().splitlines()[-1])["late"],
                                     439 if v == "ec" else 2)
                    changes = {k: [h, replay[0][k]] for k, h in expected[0].items() if h != replay[0][k]}
                    self.assertEqual(changes, {k: d["hashes"] for k, d in delta.items()})
                    self.assertEqual(delta["512-0"]["pixels"], [[653, 167, "G", 142, 141]])
                else:
                    self.assertEqual(replay, expected)
                    late = coast_trace.verify_replay(short, long)
                    self.assertEqual(sum(late), late_counts[stem])
        self.assertEqual(len(set(versions.values())), 3)
        line = (root / "ef-depth-long-24336.jsonl").read_text().splitlines()[-1]
        frames = json.loads(line)["frame_us"]
        self.assertEqual((frames.index(max(frames)) + 1, max(frames)), (315, 59203))
        self.assertEqual(surface_report.long_stats(frames), dict(
            p999_us=17150, max_streak=1, late_blocks=15, over_p99_blocks=3))

    def test_invalid_cascade_work_and_missing_geometry_are_rejected(self):
        root = EVIDENCE / "coast-cascades"
        pair = root / "ef-depth-pair-24336.jsonl"
        control = root / "es-terraces-24336-views.jsonl"
        with self.assertRaisesRegex(ValueError, "配置不一致"):
            cascade_views.compare(pair, root / "ef-coast-device-24336.jsonl")
        rows = list(map(json.loads, (root / "ef-terraces-24336-views.jsonl").read_text().splitlines()))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.jsonl"
            for obj, k, value in [(rows[0]["shadow_work"][24], 0, 9),
                                  (rows[1]["shadow_work"][-1], 1, 63796),
                                  (rows[2]["coverage"]["layers"][0], "covered", 0),
                                  (rows[3]["planes"]["hdr"], 1, "0"*64)]:
                saved, obj[k] = obj[k], value
                path.write_text("\n".join(map(json.dumps, rows)))
                with self.assertRaises(ValueError):
                    cascade_views.verify(pair, [control, path])
                obj[k] = saved

    def test_complete_caster_replay_and_layout_guard(self):
        root = EVIDENCE / "coast-cascades"
        source = root / "ec-issue.jsonl"
        ref = root / "es-coast-pair-24336.jsonl"
        self.assertEqual(coast_probe.compare(source, ref), [(100, 8, [], []), (6000, 8, [], [])])
        for frames, row in zip([100, 6000], map(json.loads, source.read_text().splitlines()), strict=True):
            self.assertEqual((row["key"], row["program"]), ("512-0", "grid-ec"))
            self.assertEqual(row["planes"]["hdr"][1], row["layers"]["restored"])
            cascade_views.work(row["shadow_work"], "coast", 24336, frames, [12, 0])
        source = root / "ef-issue.jsonl"
        ref = root / "ef-coast-pair-24336.jsonl"
        layers = ["hdr", "lit", "restored"]
        self.assertEqual(coast_probe.compare(source, ref),
                         [(100, 8, [], []), (6000, 8, layers, ["512-0"])])
        delta = json.loads((root / "ef-issue-hdr.json").read_text())
        baseline = json.loads((EVIDENCE / "coast-replay/hdr-delta.json").read_text())
        self.assertEqual(delta, {key: baseline for key in layers})
        pixel = json.loads((root / "ef-issue-rgba.json").read_text())
        self.assertEqual(pixel, json.loads((root / "ec-delta.json").read_text()))
        for i, row in enumerate(map(json.loads, source.read_text().splitlines())):
            self.assertEqual((row["key"], row["program"]), ("512-0", "grid-ef"))
            self.assertEqual(row["planes"]["hdr"][1], baseline["hashes"][i])
            self.assertEqual(row["rgba_sha256"]["512-0"], pixel["512-0"]["hashes"][i])
            cascade_views.work(row["shadow_work"], "coast", 24336, (100, 6000)[i], [3, 73011])
        wrong = root / "es-depth-pair-24336.jsonl"
        with self.assertRaisesRegex(ValueError, "布局"):
            coast_probe.compare(source, wrong)
        with self.assertRaisesRegex(ValueError, "配置不符"):
            coast_trace.verify_replay(wrong, root / "es-coast-long-24336.jsonl")

    def test_terrace_cpu_tail_replay(self):
        root = EVIDENCE / "coast-cascades"
        folder = root / "ef-depth-call-24336.jsonl"
        short = root / "ef-depth-pair-24336.jsonl"
        samples = coast_trace.analyze(folder, shadows=True)["grid-ef"]
        self.assertEqual(len(samples), 6000)
        self.assertEqual(coast_trace.verify_replay(short, folder), [3, 0, 0, 1, 1, 0])
        late = [t for u, t in samples if u*60 > 1000000]
        self.assertEqual(max(u for u, t in samples), 17441)
        self.assertTrue(all(t[frame_phases.COMMON.index("acquire")] == max(t[:len(frame_phases.COMMON)])
                            for t in late))
        line = json.loads(folder.read_text().splitlines()[-1])
        cascade_views.work(line["shadow_work"], "terraces", 24336, 6000, [12, 63795])
        with self.assertRaisesRegex(ValueError, "时间戳"):
            coast_trace.analyze(folder, device=True)

    def test_interleaved_shadow_geometry_and_complete_frames(self):
        folder = "interleaved-casters"
        root = EVIDENCE / folder
        versions = {}
        refs = {}
        platform = {f"{size}-3": [[719, 150, "B", 35, 34]] for size in (512, 1024, 4096)}
        failures = dict.fromkeys(("ij", "ik", "ik-terraces"), platform)
        failures["ik-coast"] = {"512-0": [[653, 167, "G", 142, 141]]}
        stats = {"ij": (16181, 25), "ik": (16138, 28), "ik-terraces": (16014, 18),
                 "ik-coast": (15218, 3)}

        def check(stem, scene, programs, frames=100):
            path = root / f"{stem}.jsonl"
            head, *rows = map(json.loads, path.read_text().splitlines())
            self.assertEqual(head["layout"], scene)
            self.assertEqual(list(head["binaries"]), programs)
            for name, digest in head["binaries"].items():
                self.assertEqual(versions.setdefault(name, digest), digest)
            for row in rows:
                if "round" not in row:
                    continue
                baseline = row["side"] == "grid-ix"
                calls = {"interleaved": [12, 12049 if baseline else 67795],
                         "terraces": [12, 63795 if baseline else 72339],
                         "coast": [3, 73011]}[scene]
                cascade_views.work(row["shadow_work"], scene, 24336, frames, calls)
            return self.check_shadow_windows(f"{folder}/{stem}", programs, head["binaries"],
                                             24336, 1 if frames == 6000 else 5, "coast",
                                             frames=frames, surface_all=len(programs) > 1)

        control = root.parent / "coast-cascades"
        for scene in ("coast", "terraces"):
            path = control / f"ec-{scene}-24336-views.jsonl"
            refs[scene] = list(map(json.loads, path.read_text().splitlines()))
        original = check("ix-before", "interleaved", ["grid-ix"])
        self.assertEqual(original[0], refs["terraces"][0]["rgba_sha256"])
        coast_trace.analyze(root / "ix-before.jsonl", device=True)
        for stem, scene in (("ij", "interleaved"), ("ik", "interleaved"),
                            ("ik-terraces", "terraces"), ("ik-coast", "coast")):
            version = stem[:2]
            names = ["grid-ix", f"grid-{version}"]
            pair, timed = stem + "-pair", stem + "-device"
            expected = check(pair, scene, names)
            self.assertEqual(check(timed, scene, names), expected)
            short = root / f"{pair}.jsonl"
            values = cascade_views.compare(short, root / f"{timed}.jsonl")
            views = [root / f"{v}-view.jsonl" for v in ("ix" + stem[2:], stem)]
            cascade_views.verify(short, views)
            reference = refs["coast" if scene == "coast" else "terraces"]
            self.assertEqual(expected[0], reference[0]["rgba_sha256"])
            if scene == "interleaved":
                self.assertEqual(expected, original)
                for name, path in zip(names, views, strict=True):
                    order = root / f"{name[-2:]}-order.jsonl"
                    for pose, proof, ref in zip(map(json.loads, path.read_text().splitlines()),
                                                map(json.loads, order.read_text().splitlines()),
                                                reference, strict=True):
                        self.assertEqual(proof["key"], ref["key"])
                        self.assertEqual(proof["program"], versions[name])
                        self.assertEqual(proof["source"], pose["planes"])
                        full = [[8113, 1], [8112, 1], [8112, 1]]
                        mid = [[760, 95], [760, 95], [752, 94]]
                        if name == "grid-ix":
                            self.assertEqual(proof["group_size"], 1024)
                            self.assertEqual(proof["layers"], [[[4096, 1]]*3, full, full, full])
                        else:
                            self.assertEqual(proof["group_size"], 8)
                            self.assertEqual(proof["layers"], [[[224, 28]]*3, mid, mid, full])
                        self.assertEqual(proof["restored"], ref["planes"])
                        for k in ("instances", "casters"):
                            self.assertNotEqual(proof["source"][k], proof["restored"][k])
                        for k in ("frame", "depth", "hdr"):
                            self.assertEqual(proof["source"][k], proof["restored"][k])
                        self.assertEqual(pose.get("layers"), ref.get("layers"))
                        self.assertEqual(pose["coverage"], ref["coverage"])
                for field in ("p99_us", "cascades_ns"):
                    a, b = (values[name][field] for name in names)
                    self.assertLess(median(b), median(a))
                self.assertEqual(check("ix-long", scene, names[:1], 6000), expected)
                self.assertEqual(coast_trace.verify_replay(short, root / "ix-long.jsonl"),
                                 [44, 63, 54, 64, 65, 71])
            else:
                for i in range(2, 5):
                    self.assertEqual(check(f"{stem}-repeat{i}", scene, names), expected)
                for pose, ref in zip(map(json.loads, views[1].read_text().splitlines()),
                                     reference, strict=True):
                    self.assertEqual(pose["planes"], ref["planes"])
            replay = check(stem + "-long", scene, names[1:], 6000)
            long = root / f"{stem}-long.jsonl"
            with self.assertRaisesRegex(ValueError, "长测回读与短测不一致"):
                coast_trace.verify_replay(short, long)
            delta = json.loads((root / f"{stem}-long-delta.json").read_text())
            changed = {k: [h, replay[0][k]] for k, h in expected[0].items() if h != replay[0][k]}
            self.assertEqual(changed, {k: v["hashes"] for k, v in delta.items()})
            self.assertEqual({k: v["pixels"] for k, v in delta.items()}, failures[stem])
            if scene == "coast":
                self.assertEqual(delta, json.loads((control / "ec-delta.json").read_text()))
            else:
                self.assertEqual(delta, json.loads((root / "ij-long-delta.json").read_text()))
            data = json.loads(long.read_text().splitlines()[-1])
            self.assertEqual((data["p99_us"], data["late"]), stats[stem])
        self.assertEqual(len(set(versions.values())), 3)

    def test_interleaving_restores_material_and_matrix_bytes(self):
        n = 24336
        cols, rows = window_shadows.GRIDS[n]
        permutation = [slot%rows*cols + slot//rows for slot in range(n)]
        self.assertEqual(sorted(permutation), list(range(n)))

        def sequence(order, strides):
            out = bytearray()
            for model in range(3):
                group = ([-1] if model == 0 else []) + [i for i in order if i%3 == model]
                for size in strides:
                    for i in group:
                        out.extend(struct.pack("<ii", i, size) * (size//8))
            return out

        for name, strides in [("instances", (16,80)), ("casters", (64,))]:
            raw = sequence(permutation, strides)
            self.assertEqual(cascade_views.row_major(raw, name, n), sequence(range(n), strides))
            with self.assertRaisesRegex(ValueError, "缺少"):
                cascade_views.row_major(raw[:-4], name, n)
        root = EVIDENCE / "interleaved-casters"
        pair = root / "ik-pair.jsonl"
        rows = list(map(json.loads, (root / "ik-long.jsonl").read_text().splitlines()))
        rows[-1]["shadow_work"][24][1] -= 8
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "wrong.jsonl"
            path.write_text("\n".join(map(json.dumps, rows)))
            with self.assertRaisesRegex(ValueError, "相同帧"):
                coast_trace.verify_replay(pair, path)

    def test_offline_caster_projections_and_non_contiguous_groups(self):
        # X 轴半径恰好接触右裁剪面仍保留。分离的中段和末段不能算进小组范围。
        def transform(x):
            return struct.pack("<16f", 1,0,0,0, 0,1,0,0, 0,0,1,0, x,0,0,1)
        frame = bytes(256) + transform(0)*4 + bytes(496)
        first = transform(1.5)*8 + transform(3)*8 + transform(0)*8 + transform(3)
        raw = first + transform(0)*24 + transform(5)*24
        result = caster_counts.predict(frame, raw, 72, 8)
        self.assertEqual(result, [[[16, 2], [24, 1], [0, 0]]]*4)
        self.assertEqual(caster_counts.predict(frame, raw, 72, 1024),
                         [[[25, 1], [24, 1], [0, 0]]]*4)
        # 第一组穿过右边界，第二组穿过近面，第三组在外。前三组共 10 个小组。
        counts = caster_counts.sweep(frame, raw, 72)
        self.assertEqual(counts["groups"], 40)
        self.assertEqual(counts["spans"]["32"], [12, 28])
        planes = caster_counts.projection_planes(struct.unpack("<16f", transform(0)))
        for x, state in ((0., 1), (.75, 0), (1.25, 0), (1.26, -1)):
            self.assertEqual(caster_counts.classify((8, [x, 0, .5], [.25]*3), planes), state)
        with self.assertRaisesRegex(ValueError, "不可逆|正交"):
            caster_counts.predict(bytes(1008), raw, 72, 8)
        with self.assertRaisesRegex(ValueError, "仿射"):
            caster_counts.predict(frame, transform(float("nan")) + raw[64:], 72, 8)

    def test_interleaved_probe_agrees_across_durations_and_programs(self):
        root = EVIDENCE / "interleaved-casters"
        short = root / "ij-pair.jsonl"
        programs = json.loads(short.read_text().splitlines()[0])["binaries"]
        layers = json.loads((root / "ix-issue.jsonl").read_text().splitlines()[0])["layers"]
        for version, culled in (("ix", 12049), ("ij", 67795)):
            probe = root / f"{version}-issue.jsonl"
            view = json.loads((root / f"{version}-view.jsonl").read_text().splitlines()[3])
            self.assertEqual(coast_probe.compare(probe, short), [(100, 8, [], []), (6000, 8, [], [])])
            for frames, line in zip((100, 6000), probe.read_text().splitlines(), strict=True):
                row = json.loads(line)
                self.assertEqual(row["key"], "1024-3")
                self.assertEqual(row["program"], f"grid-{version}")
                self.assertEqual(row["sha256"], programs[row["program"]])
                self.assertEqual(row["planes"], view["planes"])
                self.assertEqual(row["layers"], layers)
                cascade_views.work(row["shadow_work"], "interleaved", 24336, frames, [12, culled])

    def test_caster_span_counts_match_raw_sources(self):
        root = EVIDENCE / "interleaved-casters"
        records = list(map(json.loads, (root / "ik-sweep.jsonl").read_text().splitlines()))
        self.assertEqual(len(records), 12)
        totals = {
            "interleaved": (12172, "32", [6572, 6572, 6568, 6568]),
            "terraces": (12172, "256", [768]*4),
            "coast": (3043, "512", [112]*4),
        }
        for i, (layout, (groups, best, expected)) in enumerate(totals.items()):
            prefix = "ik" if layout == "interleaved" else f"ik-{layout}"
            views = (root / f"{prefix}-view.jsonl").read_text().splitlines()
            block = records[4*i:4*i+4]
            for row, view, value in zip(block, map(json.loads, views), expected, strict=True):
                self.assertEqual((row["program"], row["key"], row["layout"]),
                                 (view["sha256"], view["key"], layout))
                self.assertEqual(row["source"], {k: view["planes"][k] for k in ("frame", "casters")})
                self.assertEqual(row["groups"], groups)
                self.assertEqual(list(map(int, row["spans"])), list(caster_counts.SPANS))
                sizes = {k: sum(v) for k, v in row["spans"].items()}
                self.assertEqual(min(sizes, key=sizes.get), best)
                self.assertEqual(sizes[best], value)

    def test_interleaved_probe_after_eleven_normal_captures(self):
        root = EVIDENCE / "interleaved-casters"
        short = root / "ik-pair.jsonl"
        data = root / "ik-late.jsonl"
        binary = json.loads(short.read_text().splitlines()[0])["binaries"]["grid-ik"]
        rows = list(map(json.loads, data.read_text().splitlines()))
        for frames, row in zip((100, 6000), rows, strict=True):
            self.assertEqual((row["program"], row["sha256"], row["key"]), ("grid-ik", binary, "512-3"))
            self.assertNotIn("layers", row)
            cascade_views.work(row["shadow_work"], "interleaved", 24336, frames, [12, 67795])
        self.assertEqual(coast_probe.compare(data, short), [(100, 8, [], []), (6000, 8, [], [])])
        normal = json.loads((root / "ik-view.jsonl").read_text().splitlines()[3])
        delta = json.loads((root / "ik-long-delta.json").read_text())
        for row in rows:
            for key in ("instances", "casters"):
                self.assertEqual(row["planes"][key], normal["planes"][key])
            for key, failure in delta.items():
                self.assertEqual(row["rgba_sha256"][key], failure["hashes"][0])

    def check_caster_spans(self, name, scene, programs, frames=100):
        root = EVIDENCE / "caster-spans"
        controls = EVIDENCE / "interleaved-casters"
        versions = {}
        for folder, stem in ((controls, "ik"), (root, "il-terraces"), (root, "im-terraces")):
            header = json.loads((folder / f"{stem}-pair.jsonl").read_text().splitlines()[0])
            for side, sha in header["binaries"].items():
                self.assertEqual(versions.setdefault(side, sha), sha)
        self.assertEqual(len(set(versions.values())), 4)
        binary = {side: versions[side] for side in programs}
        path = root / f"{name}.jsonl"
        head, *data = map(json.loads, path.read_text().splitlines())
        self.assertEqual(head["layout"], scene)
        self.assertEqual(list(head["binaries"]), programs)
        images = self.check_shadow_windows(f"caster-spans/{name}", programs, binary, 24336,
                                           5 if frames == 100 else 1, "coast", frames=frames,
                                           surface_all=len(programs) > 1)
        for r in data:
            if "round" not in r:
                continue
            coarse = r["side"] == "grid-ix"
            calls = {"terraces": [12, 63795 if coarse else 72339],
                     "interleaved": [12, 12049 if coarse else 67795],
                     "coast": [3, 73011]}[scene]
            cascade_views.work(r["shadow_work"], scene, 24336, frames, calls)
        return images

    def test_caster_span_measurements_and_views(self):
        root = EVIDENCE / "caster-spans"
        controls = EVIDENCE / "interleaved-casters"
        for scene in ("terraces", "interleaved", "coast"):
            base = "ik" if scene == "interleaved" else f"ik-{scene}"
            view = controls / f"{base}-view.jsonl"
            reference = json.loads(view.read_text().splitlines()[0])
            pre = f"il-{scene}-before"
            old = self.check_caster_spans(pre, scene, ["grid-ik"])
            self.assertEqual(old[0], reference["rgba_sha256"])
            coast_trace.analyze(root / f"{pre}.jsonl", device=True)
            for tag in ("il", "im"):
                stem = tag + "-" + scene
                names = ["grid-ik", "grid-" + tag]
                for suffix in ("pair", "device"):
                    self.assertEqual(self.check_caster_spans(f"{stem}-{suffix}", scene, names), old)
                pair = root / f"{stem}-pair.jsonl"
                values = cascade_views.compare(pair, root / f"{stem}-device.jsonl")
                before, after = (values[name]["targets_ns"] for name in names)
                self.assertTrue(all(x > 0 for x in before + after))
                if tag == "il" and scene == "interleaved":
                    self.assertTrue(all(b > a for a, b in zip(before, after, strict=True)))
                else:
                    self.assertTrue(all(b < a for a, b in zip(before, after, strict=True)))
                if tag == "im":
                    cascade_views.verify(pair, [view, root / f"{stem}-view.jsonl"])
                    if scene == "interleaved":
                        tail = values["grid-im"]["tail"]
                        self.assertEqual(tail["phases"], {"shadows": 23, "acquire": 2})
                        self.assertEqual(tail["shadow"], {"bounds": 25})
                        self.assertGreater(tail["slow"]["bounds"], 3*tail["total"]["bounds"])

    def test_final_hdr_requires_the_last_pose_and_an_unmodified_run(self):
        root = EVIDENCE / "caster-spans"
        source = root / "im-interleaved-final.jsonl"
        short = root / "im-interleaved-pair.jsonl"
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "invalid.jsonl"
            def altered(change):
                rows = list(map(json.loads, source.read_text().splitlines()))
                change(rows)
                path.write_text("\n".join(map(json.dumps, rows)))
                return coast_probe.compare(path, short)

            def foreign(rows):
                for row in rows:
                    row["program"] = "foreign"

            for change in (lambda rows: rows[-1].pop("final_hdr"),
                           lambda rows: rows[0].update(final_hdr=["512-3", 7372800, "a"*64]),
                           lambda rows: rows[0].update(final_hdr=["4096-3", 42, "a"*64]),
                           lambda rows: rows[0].update(final_hdr=["4096-3", 7372800, "z"*64]),
                           foreign):
                with self.assertRaisesRegex(ValueError, "尾帧"):
                    altered(change)
            # 即使最终 8 位图未变，单独改变线性读回也必须报告。
            def different_hdr(rows):
                rows[1]["rgba_sha256"] = rows[0]["rgba_sha256"]
                rows[1]["final_hdr"][2] = "a"*64

            self.assertEqual(altered(different_hdr)[1][2:], (["final_hdr"], []))
            for key, layers in (("1024-3", False), (None, True)):
                with self.assertRaisesRegex(ValueError, "不能与"):
                    coast_probe.capture(path, None, None, 24336, [], key, layers, final_hdr=True)

    def test_caster_spans_long_run_image_and_frame_gates(self):
        root = EVIDENCE / "caster-spans"
        stats = {"terraces": (15346, 8, 0), "interleaved": (16231, 24, 5), "coast": (15042, 1, 0)}
        for scene, expected in stats.items():
            stem = "im-" + scene
            pair = root / f"{stem}-pair.jsonl"
            long = root / f"{stem}-long.jsonl"
            self.check_caster_spans(stem + "-long", scene, ["grid-im"], 6000)
            _, runs = surface_report.load_batch(long)
            row, = runs["grid-im"]
            blocks = surface_report.long_stats(row["frame_us"])
            self.assertEqual((row["p99_us"], row["late"], blocks["over_p99_blocks"]), expected)
            self.assertEqual(sum(coast_trace.verify_replay(pair, long)), row["late"])

    def test_final_hdr_reads_the_resident_last_pose_after_present(self):
        root = EVIDENCE / "caster-spans"
        source = root / "im-interleaved-final.jsonl"
        short = root / "im-interleaved-pair.jsonl"
        one, two = map(json.loads, source.read_text().splitlines())
        digest = json.loads(short.read_text().splitlines()[0])["binaries"]["grid-im"]
        for row, frames in ((one, 100), (two, 6000)):
            self.assertEqual((row["program"], row["sha256"]), ("grid-im", digest))
            self.assertNotIn("layers", row)
            self.assertNotIn("planes", row)
            self.assertEqual(row["final_hdr"][:2], ["4096-3", 1280*720*8])
            cascade_views.work(row["shadow_work"], "interleaved", 24336, frames, [12, 67795])
        self.assertEqual(coast_probe.compare(source, short), [(100, 8, [], []), (6000, 8, [], [])])

    def test_twenty_pairs_of_caster_spans_keep_all_repeat_batches(self):
        root = EVIDENCE / "caster-spans"
        for scene, label, change in (("terraces", "ix", 0.647),
                                     ("terraces", "repeat", -6.085),
                                     ("interleaved", "repeat", 2.396),
                                     ("coast", "repeat", -3.079)):
            stem = f"im-{scene}"
            reference = json.loads((root / f"{stem}-view.jsonl").read_text().splitlines()[0])
            side = "grid-ix" if label == "ix" else "grid-ik"
            delta = []
            for i in range(1, 5):
                name = stem + ("-pair" if i == 1 and label == "repeat" else f"-{label}{i}")
                images = self.check_caster_spans(name, scene, [side, "grid-im"])
                self.assertEqual(images[0], reference["rgba_sha256"])
                header, groups = surface_report.load_batch(root / f"{name}.jsonl")
                if i == 1:
                    meta = header
                self.assertEqual(meta, header)
                delta.extend((a["p99_us"], b["p99_us"])
                             for a, b in zip(groups[side], groups["grid-im"], strict=True))
            self.assertEqual(len(delta), 20)
            self.assertEqual(round(surface_report.compare(delta)[0], 3), change)

    def test_interleaved_caster_spans_balance_process_order(self):
        root = EVIDENCE / "caster-spans"
        reference = json.loads((root / "im-interleaved-view.jsonl").read_text().splitlines()[0])
        paths = []
        names = ["grid-ik", "grid-im"]
        for mode, order in (("repeat", names), ("reverse", names[::-1])):
            for i in range(1, 5):
                suffix = "pair" if mode == "repeat" and i == 1 else f"{mode}{i}"
                stem = f"im-interleaved-{suffix}"
                images = self.check_caster_spans(stem, "interleaved", order)
                self.assertEqual(images[0], reference["rgba_sha256"])
                paths.append(root / f"{stem}.jsonl")
        with self.assertRaisesRegex(ValueError, "不一致"):
            surface_report.merge_batches(*paths)
        with self.assertRaisesRegex(ValueError, "轮数不相等"):
            surface_report.merge_batches(*paths[:-1], balanced=True)
        with self.assertRaisesRegex(ValueError, "重复"):
            surface_report.merge_batches(paths[0], paths[0], paths[-1], balanced=True)
        for batch, balanced, expected in ((paths[4:], False, -1.244), (paths, True, 1.173)):
            rows = surface_report.merge_batches(*batch, balanced=balanced)
            a, b = [rows[side] for side in names]
            self.assertEqual(len(a), len(batch)*5)
            pairs = [(x["p99_us"], y["p99_us"]) for x, y in zip(a, b, strict=True)]
            self.assertEqual(round(surface_report.compare(pairs)[0], 3), expected)

    def test_interleaved_packing_includes_remainder_and_wall(self):
        # 32,768 个动态实例轮流用三个模型，第一组另有一面接影墙。
        sizes = [n for tail in (684, 683, 682) for n in [1024]*10 + [tail]]
        tasks = [[0, n, 3*i, 3*i+1, 3*i+2] for i, n in enumerate(sizes)]
        row = dict(previous_bytes=0, requested_bytes=32769*96, resized_ns=0,
                   dispatch_ns=0, joined_ns=100, tasks=tasks)
        self.assertEqual(rigid_packing.phases(row, 100, 32768, 8)[-1], 1)
        tasks[10][1] -= 1
        tasks[21][1] += 1
        with self.assertRaisesRegex(ValueError, "模型尾段"):
            rigid_packing.phases(row, 100, 32768, 8)

    def test_rigid_packing_checks_work_and_interval_nesting(self):
        tasks = [[0, 1024, 30, 43, 45], [0, 1, 46, 47, 48],
                 [1, 1024, 29, 42, 43], [0, 1024, 50, 68, 70]]
        record = dict(previous_bytes=0, requested_bytes=3073 * 96, resized_ns=10,
                      dispatch_ns=20, joined_ns=76, tasks=tasks)
        self.assertEqual(rigid_packing.phases(record, 88, 3072, 8),
                         (10, 10, 9, 41, 6, 45, 6, 2))
        # 两个工作线程的开始相差 1，任务间隔 1 + 2，第二个线程提前 27 结束。
        self.assertEqual(rigid_packing.task_coverage(tasks[::-1], 2), (1, 45, 6, 3, 27))
        self.assertEqual(rigid_packing.task_coverage(tasks, 8), (247, 45, 6, 3, 27))
        for broken in (dict(joined_ns=90), dict(previous_bytes=24), dict(tasks=tasks[:-1]),
                       dict(resized_ns=21), dict(requested_bytes=3072 * 96)):
            with self.assertRaises(ValueError):
                rigid_packing.phases({**record, **broken}, 88, 3072, 8)
        for bad in ([0, 1, 44, 45, 46], [8, 1, 46, 47, 48], [0, 1, 46, 49, 48],
                    [0, 2, 46, 47, 48], [1, 1, 19, 20, 21]):
            with self.assertRaises(ValueError):
                rigid_packing.phases(dict(record, tasks=[tasks[0], bad, *tasks[2:]]), 88, 3072, 8)

    def test_shadow_region_threshold_and_signed_motion(self):
        from PIL import Image
        ref = Image.new("RGB", (3, 1), "white")
        off = Image.frombytes("RGB", (3, 1), bytes([255, 247, 255, 248, 255, 255, 255, 255, 255]))
        region = shadow_regions.mask(ref, off)
        self.assertEqual(region.tobytes(), bytes([255, 0, 0]))
        black = Image.new("RGB", (3, 1))
        previous, state = shadow_regions.measure(black, ref, region, None)
        self.assertEqual(previous["shadow"]["rgb"][255], 3)
        self.assertEqual(previous["rest"]["rgb"][255], 6)
        moved = Image.frombytes("L", (3, 1), bytes([0, 255, 0]))
        now, _ = shadow_regions.measure(ref, black, moved, state)
        self.assertEqual(now["shadow"]["channels"], 6)
        self.assertEqual(now["shadow"]["change"], 510 * 6)
        self.assertEqual(now["rest"]["change"], 510 * 3)

    def test_caster_endpoints_trace_matches_worker_coverage(self):
        self.check_interleaved_trace("caster-endpoints", "transform-depth", "ko", "kp", "kq")

    def test_index_width_trace_matches_worker_coverage(self):
        self.check_interleaved_trace("index-sky", "caster-endpoints", "kq", "kr", "kt")

    def check_interleaved_trace(self, prefix, prior, old, baseline, new):
        root = EVIDENCE / prefix
        control = EVIDENCE / prior / f"{old}-interleaved-32768-long.jsonl"
        header, capture, _ = map(json.loads, control.read_text().splitlines())
        before = f"grid-{old}"
        for stem, names in [(f"{baseline}-32768", [before]), (f"{new}-32768", [before, f"grid-{new}"])]:
            path = root / f"{stem}.jsonl"
            meta, *rows = map(json.loads, path.read_text().splitlines())
            self.assertEqual(meta["layout"], "interleaved")
            self.assertEqual(meta["binaries"][before], header["binaries"][before])
            self.assertIn(capture, rows)
            self.check_shadow_windows(f"{prefix}/{stem}", names, meta["binaries"],
                                      32768, 5, "coast", surface_all=len(names) == 2)
            phases = coast_trace.analyze(path, device=True)
            for name in names:
                self.assertEqual(len(phases[name]), 500)
            for _, _, frames, records, parts in rigid_packing.samples(path):
                self.assertEqual(len(frames), 100)
                for _, record, row in zip(frames, records, parts, strict=True):
                    lanes = rigid_packing.task_coverage(record["tasks"], 8)
                    self.assertEqual(sum(lanes), row[3] * 8)
                    self.assertEqual(lanes[1:3], row[5:7])
                    self.assertGreaterEqual(min(lanes), 0)

    def test_interleaved_material_replay_and_srgb_codes(self):
        from bisect import bisect_right
        root = EVIDENCE / "caster-endpoints"
        short = EVIDENCE / "transform-depth" / "ko-interleaved-24336.jsonl"
        trace = root / "kp-layers.jsonl"
        keys = ["1024-3", "4096-3", "512-3"]
        self.assertEqual(coast_probe.compare(trace, short), [
            (100, 8, [], []), (6000, 8, ["hdr", "restored", "lit-vs-game"], keys),
            (6000, 8, [], [])])
        a, b, _ = map(json.loads, trace.read_text().splitlines())
        self.assertEqual(b["layers"]["restored"], b["planes"]["hdr"][1])
        self.assertEqual(a["layers"]["lit"], b["layers"]["lit"])
        diff = json.loads((root / "kp-hdr-delta.json").read_text())
        self.assertEqual(diff["hashes"], [r["planes"]["hdr"][1] for r in (a, b)])
        self.assertEqual(len(diff["pixels"]), 28)
        for _, _, _, pair, values in diff["pixels"]:
            self.assertEqual(abs(pair[0] - pair[1]), 1)
            self.assertEqual([struct.unpack("<e", struct.pack("<H", v))[0] for v in pair], values)
        display = json.loads((root / "kp-rgba-delta.json").read_text())
        self.assertEqual([d["key"] for d in display], keys)
        for d in display:
            self.assertEqual(d["hashes"], [r["rgba_sha256"][d["key"]] for r in (a, b)])
            self.assertEqual(d["pixels"], [[719, 150, "B", 35, 34]])

        # 仅核对这台设备的实测映射。不同适配器不必在同一个半精度值跳到下一档。
        samples = list(map(json.loads, (root / "kq-srgb.jsonl").read_text().splitlines()))
        self.assertEqual([r["format"] for r in samples], ["Rgba8UnormSrgb", "Bgra8UnormSrgb"])
        self.assertEqual(samples[0]["thresholds"], samples[1]["thresholds"])
        for sample in samples:
            self.assertIn(sample["gpu"], a["device"])
            self.assertIn(sample["backend"], a["device"])
            self.assertEqual(sample["count"], 256 * 61)
            starts = sample["thresholds"]
            self.assertEqual(starts, sorted(set(starts)))
            self.assertEqual((len(starts), starts[0]), (256, 0))
            self.assertLessEqual(starts[-1], 0x3c00)
            deviations = []
            for bits in range(0x3c01):
                v, = struct.unpack("<e", struct.pack("<H", bits))
                reference = 12.92 * v if v <= 0.0031308 else 1.055 * v**(1/2.4) - 0.055
                deviations.append(bisect_right(starts, bits) - 1 - round(255 * reference))
            self.assertEqual({d: deviations.count(d) for d in set(deviations)},
                             {-1: 141, 0: 14421, 1: 799})
            changes = []
            for x, y, channel, pair, _ in diff["pixels"]:
                self.assertLess(max(pair), sample["count"])
                lhs, rhs = [bisect_right(starts, bits) - 1 for bits in pair]
                if lhs != rhs:
                    changes.append([x, y, channel, lhs, rhs])
            self.assertEqual(changes, display[0]["pixels"])

    def test_caster_endpoints_windows_keep_draws_and_motion(self):
        prefix = "caster-endpoints"
        root = EVIDENCE / prefix
        programs, images = self.check_draw_windows(prefix, "transform-depth", "ko", "kq")
        repeat = self.check_dynamic(f"{prefix}/kq-175-repeat", list(programs), 8, 175000,
                                    images, short_frames=600, static_frames=600)
        self.assertEqual(repeat["binaries"], programs)
        tail = root / "kq-terraces-tail.jsonl"
        self.check_shadow_windows(f"{prefix}/kq-terraces-tail", ["grid-kq"],
                                  {"grid-kq": programs["grid-kq"]}, 24336, 1, "coast", frames=6000)
        self.assertEqual(len(coast_trace.analyze(tail, shadows=True)["grid-kq"]), 6000)
        coast_trace.verify_replay(root / "kq-terraces-24336.jsonl", tail)

    def test_index_width_windows_keep_draws_and_motion(self):
        self.check_draw_windows("index-sky", "caster-endpoints", "kq", "kt")

    def check_draw_windows(self, prefix, prior, old, new):
        root = EVIDENCE / prefix
        candidate = f"grid-{new}"
        programs = json.loads((root / f"{new}-32768.jsonl").read_text().splitlines()[0])["binaries"]
        self.assertEqual(list(programs), [f"grid-{old}", candidate])
        images = {}
        for n in (100000, 175000, 200000):
            checked = self.check_dynamic(f"{prefix}/{new}-grid-{n}", list(programs),
                                         1 if n == 100000 else 8, n, images)
            self.assertEqual((checked["binaries"], checked["default_threads"]), (programs, n == 100000))
            ref = EVIDENCE / prior / f"{old}-grid-{n}.jsonl"
            for row in map(json.loads, ref.read_text().splitlines()[1:]):
                if "case" in row:
                    self.assertEqual(images[row["case"]], row["png_sha256"])
        for layout, n in [("interleaved", 32768), ("interleaved", 24336),
                          ("coast", 24336), ("terraces", 24336)]:
            stem = f"{new}-{layout}-{n}"
            pair, replay = root / f"{stem}.jsonl", root / f"{stem}-long.jsonl"
            meta, *rows = map(json.loads, pair.read_text().splitlines())
            self.assertEqual(meta["layout"], layout)
            self.check_shadow_windows(f"{prefix}/{stem}", list(programs), programs,
                                      n, 5, "coast", surface_all=True)
            work = [r["shadow_work"] for r in rows if "round" in r]
            self.assertEqual(len(work), 10)
            for steps in work:
                window_shadows.check_cascades(layout, steps, n, 100)
                self.assertEqual(steps, work[0])
            self.check_shadow_windows(f"{prefix}/{stem}-long", [candidate],
                                      {candidate: programs[candidate]}, n, 1, "coast", frames=6000)
            if stem in ("la-interleaved-32768", "la-terraces-24336", "lf-interleaved-24336"):
                # 归档长测原始偏差。重放仍须在通过设备和投射量校验后拒绝这些图。
                diffs = {r["stem"]: r["changes"] for r in map(
                    json.loads, (root / f"{new}-delta.jsonl").read_text().splitlines())}
                changes = diffs[f"{layout}-{n}"]
                with self.assertRaisesRegex(ValueError, f"{len(changes)} 张长测回读与短测不一致"):
                    coast_trace.verify_replay(pair, replay)
                short = next(r["rgba_sha256"] for r in rows if r["side"] == candidate and "errors" in r)
                _, long, _ = map(json.loads, replay.read_text().splitlines())
                images_long = long["rgba_sha256"]
                self.assertEqual(set(changes), {k for k in short if short[k] != images_long[k]})
                for key, diff in changes.items():
                    self.assertEqual(diff["hashes"], [short[key], images_long[key]])
                if n == 24336:
                    previous = json.loads((EVIDENCE / "index-sky/kt-rgba-delta.json").read_text())
                    self.assertEqual([dict(key=k, **v) for k, v in changes.items()], previous)
                else:
                    self.assertEqual(set(changes), {"512-0", "4096-0"})
                    for diff in changes.values():
                        self.assertEqual(diff["pixels"], [[1176, 455, "B", 39, 38], [974, 658, "B", 200, 201]])
            elif stem == "kt-interleaved-24336":
                # 归档这次失败，严格重放仍须报错。原版分层重放也复现过相同的两组整图摘要。
                with self.assertRaisesRegex(ValueError, "3 张长测回读与短测不一致"):
                    coast_trace.verify_replay(pair, replay)
                short = next(r for r in rows if r["side"] == candidate and "errors" in r)
                _, long, _ = map(json.loads, replay.read_text().splitlines())
                delta = json.loads((root / "kt-rgba-delta.json").read_text())
                original = json.loads((EVIDENCE / prior / "kp-rgba-delta.json").read_text())
                self.assertEqual(sorted(delta, key=lambda d: d["key"]), original)
                for diff in delta:
                    self.assertEqual(diff["hashes"], [r["rgba_sha256"][diff["key"]]
                                                      for r in (short, long)])
            else:
                coast_trace.verify_replay(pair, replay)
        return programs, images

    def test_sky_motion_follows_rotation_through_cell_changes(self):
        root = EVIDENCE / "index-sky"
        base = sky_motion.verify(root / "kr-sky.jsonl")
        partial = sky_motion.verify(root / "ks-sky.jsonl", base)
        final = sky_motion.verify(root / "kt-sky.jsonl", base)
        before, mid, after = [
            {key: values for key, *values in sky_motion.summarize(rows)}
            for _, rows in (base, partial, final)
        ]
        self.assertEqual(before["128-1"], [299, 4474676, 28001506, 8, 4880895])
        self.assertEqual(before["2-1"], [299, 940213, 1079608, 6, 1609572])
        self.assertEqual(mid["2-1"], [24, 25, 25, 1, 50])
        for key in sky_motion.KEYS[2:]:
            self.assertEqual(after[key], [0] * 5)
        for key in sky_motion.KEYS[:2]:
            self.assertLessEqual(after[key][3], 1)
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "broken.jsonl"
            header, rows = final
            rows[1]["views"]["128-1"][1] = rows[0]["views"]["0-1"][0]
            bad.write_text("\n".join(map(json.dumps, [header, *rows])), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "天空对照"):
                sky_motion.verify(bad, base)

    def test_mesh_index_buffer_sizes_and_draw_counts(self):
        root = EVIDENCE / "index-sky"
        a, b = (json.loads((root / f"{v}-index.jsonl").read_text()) for v in ("kr", "kt"))
        lhs, rhs = a.pop("meshes"), b.pop("meshes")
        self.assertEqual(a, b)
        self.assertEqual([r[2] for r in rhs], [None, 23, 133, 824, 65535, 65536, 65535, 66048])
        for old, new in zip(lhs, rhs, strict=True):
            self.assertEqual(old[:3], new[:3])
            vertices, count, top, size = new
            self.assertEqual(old[3], count * 4)
            if top is None:
                self.assertEqual((count, size), (0, 0))
            else:
                self.assertLess(top, vertices)
                self.assertEqual(size, ((count + 1) // 2 if top <= 65535 else count) * 4)

    def test_index_width_preserves_layers_and_shadow_depth(self):
        root = EVIDENCE / "index-sky"
        ref = root / "kt-32768.jsonl"
        programs = json.loads(ref.read_text().splitlines()[0])["binaries"]
        captures = []
        for stem, side in [("kr", "grid-kq"), ("kt", "grid-kt")]:
            path = root / f"{stem}-view.jsonl"
            self.assertEqual(coast_probe.compare(path, ref), [(100, 8, [], [])])
            row = json.loads(path.read_text())
            self.assertEqual(row.pop("program"), side)
            self.assertEqual(row.pop("sha256"), programs[side])
            self.assertEqual(row["key"], "1024-3")
            self.assertEqual(set(row["layers"]), set(coast_probe.LAYERS))
            self.assertEqual(row["planes"]["depth"][0], 4 * 1024 * 1024 * 4)
            captures.append(row)
        self.assertEqual(captures[0], captures[1])

    def test_sky_direction_preserves_edge_and_origin_controls(self):
        root = EVIDENCE / "index-sky"
        baseline = EVIDENCE / "transform-depth"
        for stem in ("origin", "edges"):
            before = baseline / f"ko-{stem}.jsonl"
            after = root / f"kt-{stem}.jsonl"
            self.assertEqual(list(map(json.loads, before.read_text().splitlines())),
                             list(map(json.loads, after.read_text().splitlines())))
        trial = root / "kt-mixed.jsonl"
        self.assertEqual(list(taa_mixed.verify(trial)), ["mixed-ko", "mixed-kt"])
        old, *controls = map(json.loads, (baseline / "ko-mixed.jsonl").read_text().splitlines())
        ref = next(row for row in controls if row["side"] == "mixed-ko")
        head, *rows = map(json.loads, trial.read_text().splitlines())
        self.assertEqual(head["binaries"]["mixed-ko"], old["binaries"]["mixed-ko"])
        for row in rows:
            for key in ("device", "shadow_draws", "hdr", "rgba"):
                self.assertEqual(row[key], ref[key])

    def test_device_intervals_and_same_process_neighbors(self):
        root = EVIDENCE / "index-sky"
        pair = coast_trace.neighbors(root / "kt-32768.jsonl")
        for side, late in [("grid-kq", 38), ("grid-kt", 44)]:
            samples = pair[side]
            self.assertEqual(len(samples), 500)
            self.assertEqual([i for i, r in enumerate(samples) if r[3] is None],
                             list(range(99, 500, 100)))
            self.assertTrue(all(0 < ns * 60 <= 10**9 for _, ns, _, _ in samples))
            following = [r[3] for r in samples if r[0] * 60 > 10**6]
            self.assertEqual(len(following), late)
            self.assertTrue(all(t * 60 <= 10**6 for t, _ in following))
            for i, (_, _, _, after) in enumerate(samples):
                if after is not None:
                    self.assertEqual(after, (samples[i+1][0], samples[i+1][2]))
        # 第 100 帧后的下一进程首帧不能拿上一进程的末帧当对照。
        data = list(map(json.loads, (root / "kt-32768.jsonl").read_text().splitlines()))
        for row in data:
            if "round" not in row:
                continue
            first = frame_phases.WARM * 6
            passes = row["gpu"]["passes"]
            stop = max(b for _, _, b in passes[first:first+6])
            start = max(b for _, _, b in passes[first-6:first])
            self.assertEqual(pair[row["side"]][100 * (row["round"] - 1)][1], stop - start)

    def test_repeated_interleaved_draws_with_and_without_probes(self):
        prefix = "index-sky"
        root = EVIDENCE / prefix
        reference = root / "kt-interleaved-32768.jsonl"
        header, *base = map(json.loads, reference.read_text().splitlines())
        shots = [row for row in base if "errors" in row]
        programs = header["binaries"]
        for stem in ("kt-recheck-start", "kt-recheck", "kt-recheck-end"):
            path = root / f"{stem}.jsonl"
            meta, *rows = map(json.loads, path.read_text().splitlines())
            self.assertEqual(meta["layout"], header["layout"])
            self.assertEqual([row for row in rows if "errors" in row], shots)
            self.check_shadow_windows(f"{prefix}/{stem}", list(programs), programs, 32768,
                                      5, "coast", surface_all=True)
            for row in rows:
                if "round" in row:
                    self.assertEqual(row["shadow_work"], next(
                        sample["shadow_work"] for sample in base if "round" in sample))
            if stem != "kt-recheck":
                for data in coast_trace.neighbors(path).values():
                    self.assertEqual(len(data), 500)
                self.assertEqual(len(list(rigid_packing.samples(path))), 10)
        self.check_shadow_windows(f"{prefix}/kt-recheck-long", ["grid-kt"],
                                  {"grid-kt": programs["grid-kt"]}, 32768, 1, "coast", frames=6000)
        coast_trace.verify_replay(root / "kt-recheck.jsonl", root / "kt-recheck-long.jsonl")

    def test_continuous_layout_second_series(self):
        prefix = "index-sky"
        root = EVIDENCE / prefix
        pair = root / "kt-confirm-coast.jsonl"
        header, *base = map(json.loads, (root / "kt-coast-24336.jsonl").read_text().splitlines())
        programs = header["binaries"]
        meta, *rows = map(json.loads, pair.read_text().splitlines())
        self.assertEqual(meta, header)
        self.assertEqual([r for r in rows if "errors" in r], [r for r in base if "errors" in r])
        self.check_shadow_windows(f"{prefix}/kt-confirm-coast", list(programs), programs, 24336,
                                  5, "coast", surface_all=True)
        self.check_shadow_windows(f"{prefix}/kt-confirm-coast-long", ["grid-kt"],
                                  {"grid-kt": programs["grid-kt"]}, 24336, 1, "coast", frames=6000)
        coast_trace.verify_replay(pair, root / "kt-confirm-coast-long.jsonl")

    def test_thread_clocks_on_interleaved_coast(self):
        prefix = "rigid-motion"
        root = EVIDENCE / prefix
        before, short, long_run = [root / f"ku-{s}.jsonl" for s in ("before", "thread", "thread-long")]
        reference = next(json.loads(line) for line in before.read_text().splitlines()
                         if "rgba_sha256" in line)["rgba_sha256"]
        for path, side, binary, frames in [
                (before, "grid-kt", "6145fc0184c430a3d327f4b5755fe69c6e302676574d699ac5410bb5defa3139", 100),
                (short, "grid-ku", "0d5ba9caf81b20f0f68749995dea68a130264cff2b93738b0c41216d33c413bd", 100),
                (long_run, "grid-ku", "0d5ba9caf81b20f0f68749995dea68a130264cff2b93738b0c41216d33c413bd", 6000)]:
            self.check_shadow_windows(f"{prefix}/{path.stem}", [side], {side: binary}, 32768,
                                      1 if frames == 6000 else 5, "coast", frames=frames)
            shots = next(json.loads(line) for line in path.read_text().splitlines()
                         if "rgba_sha256" in line)
            self.assertEqual(shots["rgba_sha256"], reference)
            if frames == 100:
                self.assertEqual(len(coast_trace.neighbors(path)[side]), 500)
        coast_trace.verify_replay(short, long_run)
        for path, count, late in ((short, 500, 37), (long_run, 6000, 459)):
            events = coast_trace.thread_samples(path)["grid-ku"]
            self.assertEqual(len(events), count)
            self.assertEqual(sum(us * 60 > 10**6 for _, _, us, _ in events), late)
            self.assertTrue(all(len(parts) == 5 for _, _, _, parts in events))
        with self.assertRaises(ValueError):
            coast_trace.thread_samples(before)
        data = list(map(json.loads, short.read_text().splitlines()))
        trial = next(r for r in data if "thread" in r)
        trial["thread"][3][0] = 0
        with tempfile.TemporaryDirectory() as folder:
            broken = Path(folder) / "thread.jsonl"
            broken.write_text("\n".join(map(json.dumps, data)), encoding="utf8")
            with self.assertRaises(ValueError):
                coast_trace.thread_samples(broken)

    def test_rigid_history_follows_motion_and_keeps_controls(self):
        root = EVIDENCE / "rigid-motion"
        old = rigid_motion.verify(root / "kv-bars.jsonl")
        self.assertEqual(sum(r["taa"][3] for r in old[1]), 15227352)
        result = rigid_motion.verify(root / "kw-bars.jsonl", old)
        self.assertEqual(sum(r["taa"][3] for r in result[1]), 0)
        self.assertEqual(sum(r["fresh"][1] != r["taa"][1] for r in result[1]), 90)
        self.assertEqual(result, rigid_motion.verify(root / "kw-release-bars.jsonl", old))
        records = [EVIDENCE / "index-sky/kt-edges.jsonl", root / "kw-edges.jsonl"]
        stats = {(name, band, mode): (exposed, *values)
                 for name, band, mode, exposed, *values in taa_edges.compare(records)}
        for mode in ("fresh", "taa"):
            self.assertEqual(stats["kt-edges", "still", mode], stats["kw-edges", "still", mode])
        self.assertEqual(stats["kt-edges", "moving", "fresh"], stats["kw-edges", "moving", "fresh"])
        before, after = (stats[p.stem, "moving", "taa"] for p in records)
        self.assertEqual((before[0], after[0]), (3339, 3339))
        for a, b in zip(before[1:], after[1:], strict=True):
            self.assertLess(b, a)

    def test_mixed_motion_pass_cost_and_work(self):
        root = EVIDENCE / "rigid-motion"
        control = EVIDENCE / "index-sky/kt-mixed.jsonl"
        old, *previous = map(json.loads, control.read_text().splitlines())
        reference = next(row for row in previous if row["side"] == "mixed-kt")
        trial = root / "kw-mixed.jsonl"
        self.assertEqual(list(taa_mixed.verify(trial)), ["mixed-kt", "mixed-kw"])
        meta, *rows = map(json.loads, trial.read_text().splitlines())
        self.assertEqual(meta["binaries"]["mixed-kt"], old["binaries"]["mixed-kt"])
        for row in rows:
            for key in ("device", "shadow_draws", "hdr"):
                self.assertEqual(row[key], reference[key])
            if row["side"] == "mixed-kt":
                self.assertEqual(row["rgba"], reference["rgba"])
            else:
                self.assertNotEqual(row["rgba"], reference["rgba"])
                self.assertEqual(len(row["motion_ns"]), 100)

    def test_moving_mesh_bounds_and_shadow_work(self):
        root = EVIDENCE / "rigid-motion"
        single = moving_panels.verify(root / "kw-panels.jsonl")
        pair = moving_panels.verify(root / "kx-panels.jsonl", single)
        data = dict(moving_panels.summary(pair))
        self.assertEqual(list(data), ["panels-kw", "panels-kx"])
        self.assertEqual(len(pair[1]), 10)
        self.assertLess(data["panels-kx"][0], data["panels-kw"][0])
        # 不允许用少绘制、少上传或换图冒充求盒加速。
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "tampered.jsonl"
            for field in ("images", "frames"):
                meta, *rows = map(json.loads, (root / "kx-panels.jsonl").read_text().splitlines())
                if field == "images":
                    rows[-1][field][0][0] = "00"*32
                else:
                    rows[-1][field][0][3] -= 1
                path.write_text("\n".join(map(json.dumps, [meta, *rows])), encoding="utf8")
                with self.assertRaises(ValueError):
                    moving_panels.verify(path, single)

    def test_motion_and_shading_after_bounds_cache(self):
        root = EVIDENCE / "rigid-motion"
        old = root / "kw-mixed.jsonl"
        new = root / "kx-mixed.jsonl"
        self.assertEqual(list(taa_mixed.verify(new)), ["mixed-kt", "mixed-kx"])
        first, *before = map(json.loads, old.read_text().splitlines())
        header, *after = map(json.loads, new.read_text().splitlines())
        self.assertEqual(first["binaries"]["mixed-kt"], header["binaries"]["mixed-kt"])
        for a, b in zip(before, after, strict=True):
            for k in ("device", "hdr", "rgba", "shadow_draws"):
                self.assertEqual(a[k], b[k])
            if b["side"] == "mixed-kx":
                self.assertEqual(len(b["motion_ns"]), 100)

    def test_cached_bounds_window_work_and_images(self):
        prefix = "rigid-motion"
        root = EVIDENCE / prefix
        programs, images = self.check_draw_windows(prefix, "index-sky", "kt", "kx")
        repeat = self.check_dynamic(f"{prefix}/kx-confirm-100000", list(programs), 1, 100000,
                                    images, short_frames=600, static_frames=600)
        self.assertEqual(repeat["binaries"], programs)
        self.assertTrue(repeat["default_threads"])
        for layout in ("terraces", "interleaved"):
            name = f"kx-confirm-{layout}"
            self.check_shadow_windows(f"{prefix}/{name}", list(programs), programs,
                                      24336, 5, "coast", surface_all=True)
            previous = root / f"kx-{layout}-24336.jsonl"
            fresh = root / f"{name}.jsonl"
            first, *old = map(json.loads, previous.read_text().splitlines())
            second, *new = map(json.loads, fresh.read_text().splitlines())
            self.assertEqual(first, second)
            for a, b in zip(old, new, strict=True):
                if "round" in a:
                    self.assertEqual(a["shadow_work"], b["shadow_work"])
                else:
                    self.assertEqual(a, b)
            coast_trace.verify_replay(fresh, root / f"kx-{layout}-24336-long.jsonl")
        self.assertEqual(programs["grid-kt"], "6145fc0184c430a3d327f4b5755fe69c6e302676574d699ac5410bb5defa3139")
        path = EVIDENCE / "rigid-motion/kx-32768.jsonl"
        for side, rows in coast_trace.neighbors(path).items():
            self.assertIn(side, programs)
            self.assertEqual(len(rows), 500)
        self.assertEqual(len(list(rigid_packing.samples(path))), 10)

    def test_task_clocks_keep_worker_order_and_validate_all_channels(self):
        # 槽序与任务起点顺序相反，两个线程的累计时钟不可直接比较。
        jobs = [[1, 8, 20, 23, 24], [0, 8, 12, 15, 16], [1, 8, 10, 13, 15]]
        clocks = [[[17, 1, 4], [22, 3, 4]], [[1, 0, 0], [9, 1, 0]], [[10, 0, 0], [17, 0, 4]]]
        prior = {}
        row = dict(tasks=jobs, clocks=clocks)
        self.assertEqual(rigid_packing.task_counters(row, prior), (13, 9, 20, 3, 4))
        self.assertEqual(prior, {1: [22, 3, 4], 0: [9, 1, 0]})
        with self.assertRaisesRegex(ValueError, "倒退"):
            rigid_packing.task_counters(row, prior)
        for bad in ([], clocks[1:], [*clocks[:2], [[1, 0, 0], [0, 0, 0]]],
                    [*clocks[:2], [[2, 1], [4, 5, 6]]]):
            with self.assertRaises(ValueError):
                rigid_packing.task_counters(dict(row, clocks=bad), {})

    def test_sphere_orders_have_same_work_and_rotating_images(self):
        path = EVIDENCE / "sphere-history/ky-tiles.jsonl"
        measured = tile_order.verify(path)
        self.assertEqual(list(measured), list(tile_order.ORDERS))
        for tile, costs, change, faster, same in tile_order.summarize(measured):
            self.assertEqual(same, 15)
            self.assertTrue(all(x > 0 for x in costs))
            if tile == (4, 4):
                self.assertEqual(faster, 5)
                self.assertLess(change, 0)
        with tempfile.TemporaryDirectory() as directory:
            broken = Path(directory) / "bad.jsonl"
            head, *rows = map(json.loads, path.read_text().splitlines())
            rows[1]["work"][1][1] += 1
            broken.write_text("\n".join(map(json.dumps, [head, *rows])), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "投影量"):
                tile_order.verify(broken)

    def test_moving_foreground_leaves_wall_and_edges_clean(self):
        root = EVIDENCE / "sphere-history"
        control = EVIDENCE / "rigid-motion/kw-edges.jsonl"
        candidate = root / "kz-edges.jsonl"
        data = {(key, band, mode): (n, absolute, temporal, exposed)
                for key, band, mode, n, absolute, temporal, exposed in taa_edges.compare([control, candidate])}
        for band, mode in (("moving", "fresh"), ("still", "taa"), ("still", "fresh")):
            self.assertEqual(data[control.stem, band, mode], data[candidate.stem, band, mode])
        old, new = (data[tag.stem, "moving", "taa"] for tag in (control, candidate))
        self.assertEqual((old[0], new[0], new[3]), (3339, 3339, 0))
        for a, b in zip(old[1:], new[1:], strict=True):
            self.assertLess(b, a)
        self.assertEqual(taa_exposure.verify(control, root / "ky-exposure.jsonl"),
                         [[225, 6, 3546], [3114, 419, 254403]])
        self.assertEqual(taa_exposure.verify(candidate, root / "kz-exposure.jsonl"),
                         [[225, 0, 0], [3114, 0, 0]])
        before, after = (json.loads((root / f"{tag}-wall.jsonl").read_text()) for tag in ("ky", "kz"))
        self.assertEqual(before["device"], after["device"])
        self.assertEqual(before["device"], taa_edges.read(control)[0]["device"])
        a, b = before["steps"], after["steps"]
        self.assertEqual(len(a), 33)
        self.assertEqual(a[0], [320, 0, 0, 0])
        self.assertEqual(sum(x[0] for x in a[1:]), 544)
        self.assertEqual((sum(x[1] for x in a), max(x[2] for x in a), sum(x[3] for x in a)), (253, 105, 8940))
        self.assertEqual(b, [[x[0], 0, 0, 0] for x in a])

    def test_worker_clock_capture_matches_caller_and_controls(self):
        prefix = "sphere-history"
        root = EVIDENCE / prefix
        baseline = EVIDENCE / "rigid-motion/kx-32768.jsonl"
        reference = next(json.loads(line) for line in baseline.read_text().splitlines()
                         if "rgba_sha256" in line)["rgba_sha256"]
        for tag, side, late in (("ky-before", "grid-kx", 31), ("ky-workers", "grid-ky", 27)):
            path = root / f"{tag}.jsonl"
            head, *rows = map(json.loads, path.read_text().splitlines())
            self.check_shadow_windows(f"{prefix}/{tag}", [side], head["binaries"], 32768, 5, "coast")
            self.assertEqual(next(r for r in rows if "rgba_sha256" in r)["rgba_sha256"], reference)
            self.assertEqual(len(coast_trace.neighbors(path)[side]), 500)
            main = coast_trace.thread_samples(path)[side]
            self.assertEqual(sum(us * 60 > 10**6 for _, _, us, _ in main), late)
            if tag == "ky-before":
                self.assertEqual(head["binaries"][side], json.loads(baseline.read_text().splitlines()[0])["binaries"][side])
                with self.assertRaisesRegex(ValueError, "不完整"):
                    rigid_packing.task_clocks(path)
                continue
            workers = rigid_packing.task_clocks(path)[side]
            self.assertEqual([r[:3] for r in workers], [r[:3] for r in main])
            self.assertTrue(all(0 < busiest <= span and cycles > 0
                                for _, _, _, (span, busiest, cycles, _, _) in workers))

    def test_sphere_history_mixed_and_release_controls(self):
        root = EVIDENCE / "sphere-history"
        earlier = EVIDENCE / "rigid-motion"
        record = root / "la-mixed.jsonl"
        self.assertEqual(list(taa_mixed.verify(record)), ["mixed-kx", "mixed-la"])
        head, *before = map(json.loads, (earlier / "kx-mixed.jsonl").read_text().splitlines())
        control = next(row for row in before if row["side"] == "mixed-kx")
        new, *after = map(json.loads, record.read_text().splitlines())
        self.assertEqual(head["binaries"]["mixed-kx"], new["binaries"]["mixed-kx"])
        for row in after:
            self.assertEqual(len(row["motion_ns"]), 100)
            for key in ("device", "hdr", "shadow_draws"):
                self.assertEqual(row[key], control[key])
            if row["side"] == "mixed-kx":
                self.assertEqual(row["rgba"], control["rgba"])
            else:
                self.assertNotEqual(row["rgba"], control["rgba"])
        bars = rigid_motion.verify(root / "la-release-bars.jsonl",
                                   rigid_motion.verify(earlier / "kw-release-bars.jsonl"))
        self.assertEqual(sum(r["taa"][3] for r in bars[1]), 0)
        # 角点的背景改善与前景退化必须同时保留，二者均不在内部条带中。
        self.assertEqual(rigid_motion.corner_errors(root / "la-corners.jsonl"),
                         {False: [94, 20676, 2354], True: [42, 1465, 5981]})
        for key in ("edges", "wall", "exposure"):
            self.assertEqual((root / f"la-{key}.jsonl").read_bytes(),
                             (root / f"kz-{key}.jsonl").read_bytes())

    def test_sphere_work_and_real_windows(self):
        prefix = "sphere-history"
        root = EVIDENCE / prefix
        programs, _ = self.check_draw_windows(prefix, "rigid-motion", "kx", "la")
        self.assertEqual(programs["grid-kx"], "1c2b50620720a5fe2c1b8df6d35f56f7952fdc071c71186497dcb16d719eaf37")
        path = root / "la-32768.jsonl"
        self.check_shadow_windows(f"{prefix}/la-32768", list(programs), programs, 32768, 5,
                                  "coast", surface_all=True)
        self.assertEqual(len(list(rigid_packing.samples(path))), 10)
        neighbors = coast_trace.neighbors(path)
        calls = coast_trace.thread_samples(path)
        for side in programs:
            self.assertEqual(len(neighbors[side]), 500)
            self.assertEqual([r[0] for r in neighbors[side]], [r[2] for r in calls[side]])
        for layout, count in (("interleaved", 32768), ("interleaved", 24336),
                              ("coast", 24336), ("terraces", 24336)):
            stem = f"{layout}-{count}.jsonl"
            previous = EVIDENCE / "rigid-motion" / f"kx-{stem}"
            current = root / f"la-{stem}"
            def images(file):
                return next(json.loads(line)["rgba_sha256"] for line in file.read_text().splitlines()
                            if "rgba_sha256" in line)
            self.assertEqual(images(previous), images(current))
            if count == 32768:
                self.assertEqual(images(current), images(path))

    def test_repeat_sphere_interleaved_and_terrace_images(self):
        prefix = "sphere-history"
        root = EVIDENCE / prefix
        for case in ("kx-interleaved-32768", "la-interleaved-32768",
                     "la-terraces-24336", "kx-terraces-24336"):
            version, layout, n = case.split("-")
            pair = root / f"la-{layout}-{n}.jsonl"
            head = json.loads(pair.read_text().splitlines()[0])
            label = f"grid-{version}"
            name = f"lb-{case}"
            self.check_shadow_windows(f"{prefix}/{name}", [label], {label: head["binaries"][label]},
                                      int(n), 1, "coast", frames=6000)
            replay = root / f"{name}.jsonl"
            if version == "la":
                coast_trace.verify_replay(pair, replay)
                continue
            # 原版也在相同坐标出现蓝色变化，32,768 档为不同阴影尺寸。
            prior = json.loads((root / f"{name}-delta.jsonl").read_text())
            observed = next(r["changes"] for r in map(json.loads, (root / "la-delta.jsonl").read_text().splitlines())
                            if r["stem"] == f"{layout}-{n}")
            if layout == "terraces":
                self.assertEqual(prior, observed)
            else:
                self.assertEqual(set(prior), {"1024-0"})
                self.assertEqual(prior["1024-0"]["pixels"], observed["512-0"]["pixels"])
            with self.assertRaisesRegex(ValueError, f"{len(prior)} 张长测回读与短测不一致"):
                coast_trace.verify_replay(pair, replay)
            short = next(row["rgba_sha256"] for row in map(json.loads, pair.read_text().splitlines())
                         if row.get("side") == label and "errors" in row)
            _, long, _ = map(json.loads, replay.read_text().splitlines())
            for key, diff in prior.items():
                self.assertEqual(diff["hashes"], [short[key], long["rgba_sha256"][key]])

    def test_cascade_slots_account_for_holes_and_validate_clocks(self):
        rows = [
            [33, 0, 0, 5, 8, 8, 8],
            [10, 4, 92, 9, 15, 25, 30],
            [20, 5, 52, 32, 43, 46, 50],
            [0, 0, 0, 53, 62, 62, 62],
        ]
        self.assertEqual(rigid_packing.cascade_cost(rows, 33, 70, 63), (11, 29, 13, 9, 8, 144))
        for bad, outer, hidden in [(rows[:-1], 70, 63), (rows, 61, 63), (rows, 70, 62)]:
            with self.assertRaises(ValueError):
                rigid_packing.cascade_cost(bad, 33, outer, hidden)
        for column, invalid in [(1, 3), (2, 88), (3, 7), (5, 14), (6, 33)]:
            bad = [list(r) for r in rows]
            bad[1][column] = invalid
            with self.assertRaises(ValueError):
                rigid_packing.cascade_cost(bad, 33, 70, 63)

    def test_compact_shadow_run_requires_prior_upload_to_the_same_layer(self):
        cold = [[10, 4, 92, 0, 1, 2, 3], [20, 5, 52, 3, 4, 5, 6],
                [0, 0, 0, 6, 7, 7, 7], [0, 0, 0, 7, 8, 8, 8]]
        hit = [[10, 4, 0, 0, 1, 1, 1], [20, 5, 0, 1, 2, 2, 2],
               [0, 0, 0, 2, 3, 3, 3], [0, 0, 0, 3, 4, 4, 4]]
        resident = [None]*4

        def cost(rows, hidden=30):
            return rigid_packing.cascade_cost(rows, 33, 8, hidden, resident=resident)

        with self.assertRaisesRegex(ValueError, "同层"):
            cost(hit)
        self.assertEqual(cost(cold)[-1], 144)
        self.assertEqual(cost(hit)[-1], 0)
        for col, value, hidden in ((0, 11, 31), (1, 6, 30), (6, 2, 30)):
            broken = [r.copy() for r in hit]
            broken[0][col] = value
            with self.assertRaisesRegex(ValueError, "同层"):
                cost(broken, hidden)
        swapped = [r.copy() for r in hit]
        swapped[0][:2], swapped[1][:2] = hit[1][:2], hit[0][:2]
        with self.assertRaisesRegex(ValueError, "同层"):
            cost(swapped)
        self.assertEqual(cost(cold)[-1], 144)

    def test_cascade_pruning_cost_and_draws(self):
        prefix = "cascade-morph"
        root = EVIDENCE / prefix
        initial = root / "lc-before.jsonl"
        old = json.loads(initial.read_text().splitlines()[0])["binaries"]
        self.assertEqual(list(old), ["grid-lc"])
        base = rigid_packing.cascade_samples(initial)["grid-lc"]
        self.assertEqual((len(base), sum(us*60 > 10**6 for us, _ in base)), (500, 41))
        profile = root / "le-index.jsonl"
        programs = json.loads(profile.read_text().splitlines()[0])["binaries"]
        self.assertEqual(list(programs), ["grid-lc", "grid-le"])
        self.assertEqual(programs["grid-lc"], old["grid-lc"])
        self.check_shadow_windows(f"{prefix}/le-index", list(programs), programs, 32768, 5,
                                  "coast", surface_all=True)
        data = rigid_packing.cascade_samples(profile)
        self.assertEqual(list(data), list(programs))
        for side, rows in data.items():
            self.assertEqual(len(rows), 500)
            self.assertEqual(sum(us*60 > 10**6 for us, _ in rows), 29)
        left, right = data.values()
        for start in range(0, 500, 100):
            def med(rows, cost):
                return median(cost(values) for _, values in rows[start:start+100])
            for col in (lambda x: x[1], lambda x: sum(x[:5])):
                self.assertLess(med(right, col), med(left, col))
        with tempfile.TemporaryDirectory() as tmp:
            # 只增加一段，仍满足每级字节计数和时钟顺序，必须由逐帧工作量校验发现。
            path = Path(tmp) / "bad.jsonl"
            rows = list(map(json.loads, profile.read_text().splitlines()))
            records = next(row["packing"] for row in rows if "round" in row)
            counts = next(part for frame in records for part in frame["cascades"] if part[1])
            counts[1] += 1
            path.write_text("\n".join(map(json.dumps, rows)), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "区间数"):
                rigid_packing.cascade_samples(path)

    def test_repeat_full_coast_layers(self):
        root = EVIDENCE / "cascade-morph"
        ref = EVIDENCE / "sphere-history/la-interleaved-32768.jsonl"
        source = root / "lc-layers.jsonl"
        data = list(map(json.loads, source.read_text().splitlines()))
        self.assertTrue(all(r["key"] == "512-0" and r["program"] == "grid-la" and "layers" in r for r in data))
        self.assertEqual(coast_probe.compare(source, ref),
                         [(100, 8, [], []), (6000, 8, [], []), (6000, 8, [], [])])

    def test_morph_motion_has_rigid_history_for_each_vertex(self):
        root = EVIDENCE / "cascade-morph"
        original = morph_motion.verify(root / "lc-morph.jsonl")
        fixed = morph_motion.verify(root / "ld-morph.jsonl", original)
        self.assertEqual(morph_motion.verify(root / "lf-morph.jsonl", original), fixed)
        for (_, rows), expected in [(original, (95, 15227352, 14971152, 42099152, 222)),
                                    (fixed, (0, 0, 0, 0, 0))]:
            self.assertEqual((sum(r["full"] > 0 for r in rows),
                              sum(r["bands"][0] for r in rows), sum(r["bands"][1] for r in rows),
                              sum(r["full"] for r in rows), max(r["peak"] for r in rows)), expected)
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.jsonl"
            header, rows = fixed
            rows[3]["images"][3] = rows[2]["images"][0]
            path.write_text("\n".join(map(json.dumps, [header, *rows])), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "误差"):
                morph_motion.verify(path, original)

    def test_motion_rim_uses_coverage_and_same_reference(self):
        root = EVIDENCE / "cascade-morph"
        controls = EVIDENCE / "sphere-history"
        rim = motion_silhouette.verify(root / "lc-rim.jsonl")
        self.assertEqual(rim, motion_silhouette.verify(root / "lf-rim.jsonl", rim))
        values = {(mode, group): scores for mode, group, *scores in motion_silhouette.summarize(rim)}
        self.assertEqual(values["taa", "background"], [0]*4)
        self.assertEqual(values["taa", "corners"], values["taa", "all"])
        self.assertGreater(values["taa", "partial"][0], values["fresh", "partial"][0])
        self.assertLess(values["taa", "partial"][1], values["fresh", "partial"][1])
        self.assertEqual(values["taa", "partial"][3], 174.75)
        for suffix in ("release-bars", "edges", "wall", "exposure"):
            self.assertEqual((root / f"lf-{suffix}.jsonl").read_bytes(),
                             (controls / f"la-{suffix}.jsonl").read_bytes())
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.jsonl"
            rim[3]["sums"][0] = 1
            path.write_text("\n".join(map(json.dumps, rim)), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "覆盖"):
                motion_silhouette.verify(path)

    def test_cascade_morph_real_window_work(self):
        prefix = "cascade-morph"
        root = EVIDENCE / prefix
        prior = EVIDENCE / "sphere-history"
        programs, _ = self.check_draw_windows(prefix, "sphere-history", "la", "lf")
        stages = root / "lf-32768.jsonl"
        self.check_shadow_windows(f"{prefix}/lf-32768", list(programs), programs,
                                  32768, 5, "coast", surface_all=True)
        self.assertEqual(len(list(rigid_packing.samples(stages))), 10)
        self.assertEqual(len(coast_trace.thread_samples(stages)["grid-lf"]), 500)
        refs = json.loads((prior / "la-32768.jsonl").read_text().splitlines()[0])
        self.assertEqual(programs["grid-la"], refs["binaries"]["grid-la"])
        # 正式记录不带分段探针。用短测所有帧逐项核对投射数和静态回读。
        def read(path):
            _, *rows = map(json.loads, path.read_text().splitlines())
            return next(r["rgba_sha256"] for r in rows if "rgba_sha256" in r), [
                r["shadow_work"] for r in rows if "shadow_work" in r]
        for layout, count in (("interleaved", 32768), ("interleaved", 24336),
                              ("coast", 24336), ("terraces", 24336)):
            suffix = f"{layout}-{count}.jsonl"
            self.assertEqual(read(root / f"lf-{suffix}"), read(prior / f"la-{suffix}"))
            if count == 32768:
                self.assertEqual(read(stages), read(root / f"lf-{suffix}"))
                self.assertEqual(read(stages), read(root / "le-index.jsonl"))

    def test_morph_preserves_mixed_rigid_image(self):
        path = EVIDENCE / "cascade-morph/lf-mixed.jsonl"
        previous = EVIDENCE / "sphere-history/la-mixed.jsonl"
        self.assertEqual(list(taa_mixed.verify(path)), ["mixed-la", "mixed-lf"])
        header, *rows = map(json.loads, path.read_text().splitlines())
        old, *controls = map(json.loads, previous.read_text().splitlines())
        self.assertEqual(header["binaries"]["mixed-la"], old["binaries"]["mixed-la"])
        ref = next(r for r in controls if r["side"] == "mixed-la")
        for row in rows:
            self.assertEqual(len(row["motion_ns"]), 100)
            for key in ("device", "hdr", "rgba", "shadow_draws"):
                self.assertEqual(row[key], ref[key])

    def test_independent_shape_keeps_stationary_regions(self):
        root = EVIDENCE / "cascade-morph"
        first, debug, release = map(json.loads, (root / "lf-offset.jsonl").read_text().splitlines())
        self.assertEqual([r["version"] for r in [first, debug, release]],
                         ["le-offset", "lf-two", "lf-offset-release"])
        for row in (first, debug, release):
            self.assertEqual(len(row["regions"]), 34)
            self.assertTrue(all(len(group) == 4 and min(group) >= 0 for group in row["regions"]))
            self.assertEqual(row["full"], list(map(sum, row["regions"])))
        self.assertEqual(first["full"][:4], [0]*4)
        self.assertEqual(first["regions"][4], [0, 0, 265, 0])
        self.assertEqual(debug["full"], [0]*34)
        self.assertEqual(release["regions"], debug["regions"])

    def test_repeat_interleaved_morph_windows(self):
        prefix = "cascade-morph"
        root = EVIDENCE / prefix
        pair = root / "lf-interleaved-24336.jsonl"
        programs = json.loads(pair.read_text().splitlines()[0])["binaries"]
        for version in ("la", "lf"):
            label = f"grid-{version}"
            name = f"lg-{version}-interleaved-24336"
            self.check_shadow_windows(f"{prefix}/{name}", [label], {label: programs[label]},
                                      24336, 1, "coast", frames=6000)
            coast_trace.verify_replay(pair, root / f"{name}.jsonl")

    def test_skin_history_and_combined_motion(self):
        root = EVIDENCE / "skin-history"
        rigid = morph_motion.verify(EVIDENCE / "cascade-morph/lf-morph.jsonl")
        for drive in ("skin", "combined"):
            _, before = morph_motion.verify(root / f"lh-{drive}.jsonl", rigid)
            self.assertEqual(sum(bool(r["full"]) for r in before), 95)
            self.assertEqual(sum(r["full"] for r in before), 42099152)
            for tag in ("lj", "lk"):
                after = morph_motion.verify(root / f"{tag}-{drive}.jsonl", rigid)
                self.assertEqual(after, rigid)
        self.assertEqual(morph_motion.verify(root / "lk-morph.jsonl"), rigid)

    def test_actor_motion_cost(self):
        root = EVIDENCE / "skin-history"
        base = root / "li-base.jsonl"
        pair = root / "lk-pair.jsonl"
        self.assertEqual(len(actor_motion.verify(base)), 2)
        results = actor_motion.verify(pair)
        for drive in ("morph", "skin"):
            for side in ("shape-li", "shape-lk"):
                values = results[drive, side]
                self.assertEqual(len(values), 5)
                self.assertTrue(all((r[6] > 0) == (drive == "morph" or side == "shape-lk")
                                    for r in values))
        header, *rows = map(json.loads, pair.read_text().splitlines())
        old, *before = map(json.loads, base.read_text().splitlines())
        self.assertEqual(header["binaries"]["shape-li"], old["binaries"]["shape-li"])
        for row in rows:
            control = next(v for v in before if v["kind"] == row["kind"])
            for key in ("device", "hdr", "work"):
                self.assertEqual(row[key], control[key])
            self.assertEqual(row["rgba"] == control["rgba"],
                             row["kind"] == "morph" or row["side"] == "shape-li")

    def test_skin_preserves_mixed_rigid_image(self):
        path = EVIDENCE / "skin-history/lk-mixed.jsonl"
        previous = EVIDENCE / "cascade-morph/lf-mixed.jsonl"
        self.assertEqual(list(taa_mixed.verify(path)), ["mixed-lf", "mixed-lk"])
        header, *rows = map(json.loads, path.read_text().splitlines())
        old, *controls = map(json.loads, previous.read_text().splitlines())
        self.assertEqual(header["binaries"]["mixed-lf"], old["binaries"]["mixed-lf"])
        ref = next(r for r in controls if r["side"] == "mixed-lf")
        for row in rows:
            self.assertEqual(len(row["motion_ns"]), 100)
            for key in ("device", "hdr", "rgba", "shadow_draws"):
                self.assertEqual(row[key], ref[key])

    def test_shadow_reuse_keeps_deformed_positions_and_normals(self):
        root = EVIDENCE / "skin-history"
        self.check_actor_pair(root, "lk", "ll")

    def test_cached_joint_requirements_preserve_actor_motion(self):
        self.check_actor_pair(EVIDENCE / "skin-history", "ll", "lm")

    def check_actor_pair(self, root, before, after):
        pair = root / f"{after}-pair.jsonl"
        results = actor_motion.verify(pair)
        self.assertEqual(len(results), 4)
        for values in results.values():
            self.assertEqual(len(values), 5)
            self.assertTrue(all(r[6] > 0 for r in values))
        header, *rows = map(json.loads, pair.read_text().splitlines())
        old, *controls = map(json.loads, (root / f"{before}-pair.jsonl").read_text().splitlines())
        self.assertEqual(list(header["binaries"]), [f"shape-{before}", f"shape-{after}"])
        self.assertEqual(header["binaries"][f"shape-{before}"], old["binaries"][f"shape-{before}"])
        for row in rows:
            ref = next(r for r in controls if r["kind"] == row["kind"] and r["side"] == f"shape-{before}")
            for key in ("device", "hdr", "rgba", "work"):
                self.assertEqual(row[key], ref[key])
            self.assertEqual([v[-1] for v in row["rows"]], [v[-1] for v in ref["rows"]])
        control = morph_motion.verify(root / "lk-morph.jsonl")
        for drive in ("skin", "combined", "morph"):
            self.assertEqual(morph_motion.verify(root / f"{after}-{drive}.jsonl"), control)

    def test_actor_motion_final_comparison_matches_original_binaries(self):
        root = EVIDENCE / "skin-history"
        path = root / "ln-pair.jsonl"
        self.assertEqual(len(actor_motion.verify(path)), 4)
        head, *rows = map(json.loads, path.read_text().splitlines())
        self.assertEqual(list(head["binaries"]), ["shape-lm", "shape-li"])
        for name, source in (("shape-li", "li-base"), ("shape-lm", "lm-pair")):
            old, *controls = map(json.loads, (root / f"{source}.jsonl").read_text().splitlines())
            self.assertEqual(head["binaries"][name], old["binaries"][name])
            for row in (v for v in rows if v["side"] == name):
                ref = next(r for r in controls if r["kind"] == row["kind"] and r["side"] == name)
                for key in ("device", "hdr", "rgba", "work"):
                    self.assertEqual(row[key], ref[key])
                self.assertEqual(len(row["passes"].get("xgc-rigid-motion-pass", [])),
                                 0 if name == "shape-li" and row["skin"] else 100)

    def test_actor_motion_rejects_skipped_casters_and_missing_timestamps(self):
        src = (EVIDENCE / "skin-history/li-base.jsonl").read_text().splitlines()
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.jsonl"
            for field in ("draws", "clocks"):
                data = json.loads(src[1])
                if field == "draws":
                    data["rows"][0][3] -= 1
                else:
                    data["passes"]["xgc-shadow-pass"].pop()
                path.write_text("\n".join([src[0], json.dumps(data), src[2]]), encoding="utf8")
                with self.assertRaises(ValueError):
                    actor_motion.verify(path)

    def test_packed_vertices_match_the_original_window_and_offscreen(self):
        root = EVIDENCE / "patrol"
        for before, name, n in (("lo-window", "lp-16", 16), ("lo-64", "lp-64", 64)):
            old = root / f"{before}.jsonl"
            new = root / f"{name}.jsonl"
            self.assertEqual(len(patrol_window.verify(old)), 3)
            self.assertEqual(len(patrol_window.verify(new)), 6)
            base, *controls = map(json.loads, old.read_text().splitlines())
            head, *rows = map(json.loads, new.read_text().splitlines())
            self.assertEqual(head["actors"], n)
            self.assertEqual(head["models"], base["models"])
            self.assertEqual(head["binaries"]["grid-lo"], base["binaries"]["grid-lo"])
            self.assertEqual(set(head["binaries"]), {"grid-lo", "grid-lp"})
            self.assertEqual(len(rows), 30)
            for row in rows:
                ref = next(r for r in controls if r["kind"] == row["kind"])
                for key in ("work", "config", "device", "hdr", "rgba", "casters", "captures"):
                    self.assertEqual(row[key], ref[key])
        src = root / "lo-before.jsonl"
        self.assertEqual(len(actor_motion.verify(src)), 2)
        base, *controls = map(json.loads, src.read_text().splitlines())
        binaries = {}
        for name, trace in (("lp-trace", True), ("lp-total", False)):
            path = root / f"{name}.jsonl"
            values = actor_motion.verify(path)
            head, *rows = map(json.loads, path.read_text().splitlines())
            self.assertEqual(head.get("trace", False), trace)
            self.assertEqual(head["binaries"]["shape-lo"], base["binaries"]["shape-lo"])
            self.assertEqual(binaries.setdefault("shape-lp", head["binaries"]["shape-lp"]),
                             head["binaries"]["shape-lp"])
            for row in rows:
                ref = next(r for r in controls if r["kind"] == row["kind"])
                for key in ("work", "device", "hdr", "rgba"):
                    self.assertEqual(row[key], ref[key])
            old = values["morph", "shape-lo"]
            new = values["morph", "shape-lp"]
            self.assertEqual(len(new), 5)
            for a, b in zip(old, new, strict=True):
                self.assertLess(b[3], a[3])
                if trace:
                    self.assertLess(b[12] + b[14], a[12] + a[14])
                else:
                    self.assertLessEqual(b[4] * 60, 10**9)

    def test_patrol_rejects_incomplete_shadows_and_repeated_frames(self):
        src = (EVIDENCE / "patrol/lo-window.jsonl").read_text().splitlines()
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "broken.jsonl"
            for field in ("casters", "rgba", "hdr", "samples"):
                row = json.loads(src[1])
                if field == "casters":
                    row[field] -= 1
                else:
                    row[field].pop()
                    if field != "samples":
                        row[field].append(row[field][0])
                path.write_text("\n".join([src[0], json.dumps(row), *src[2:]]), encoding="utf8")
                with self.assertRaises(ValueError):
                    patrol_window.verify(path)

    def test_patrol_cpu_normals_match_identical_geometry(self):
        root = EVIDENCE / "patrol"

        def read(tag):
            path = root / f"{tag}-neutral.jsonl"
            self.assertEqual(len(patrol_window.verify(path)), 3)
            head, *rows = map(json.loads, path.read_text().splitlines())
            self.assertTrue(head["neutral"])
            self.assertEqual(head["actors"], 16)
            return head, rows

        old, refs = read("lp")
        new, rows = read("lq")
        self.assertEqual(old["models"], new["models"])
        for field in ("hdr", "rgba", "work", "device", "captures"):
            self.assertEqual(refs[0][field], rows[0][field])
        for ref, row in zip(refs[1:], rows[1:], strict=True):
            for a, b in zip(ref["error"], row["error"], strict=True):
                self.assertGreater(a[0], 90000)
                self.assertLess(b[1] * 100, a[1])
                self.assertLessEqual(b[0], 128)
                self.assertLessEqual(b[2], 24)
        for n in (16, 64):
            path = root / f"lq-{n}.jsonl"
            results = patrol_window.verify(path)
            head, *frames = map(json.loads, path.read_text().splitlines())
            self.assertEqual(head["actors"], n)
            self.assertTrue(head["shading"])
            self.assertFalse(head.get("neutral"))
            self.assertEqual(head["binaries"], {**old["binaries"], **new["binaries"]})
            prior, *baseline = map(json.loads, (root / f"lp-{n}.jsonl").read_text().splitlines())
            self.assertEqual(head["models"], prior["models"])
            self.assertNotEqual(head["models"], old["models"])
            for frame in frames:
                ref = next(v for v in baseline if v["kind"] == frame["kind"])
                for field in ("hdr", "rgba"):
                    if frame["side"] == "grid-lp" or frame["kind"] == "skin":
                        self.assertEqual(frame[field], ref[field])
                    else:
                        self.assertNotEqual(frame[field], ref[field])
            for kind in patrol_window.KINDS:
                after = results["grid-lq", kind]
                self.assertEqual(len(after), 5)
                self.assertTrue(all(r[2]*60 <= 1000 for r in after))

    def test_patrol_final_program_and_motion(self):
        root = EVIDENCE / "patrol"
        long = root / "lq-long.jsonl"
        header = json.loads(long.read_text().splitlines()[0])
        pair = json.loads((root / "lq-64.jsonl").read_text().splitlines()[0])
        self.assertEqual(header["binaries"]["grid-lq"], pair["binaries"]["grid-lq"])
        self.assertEqual(header["models"], pair["models"])
        self.assertEqual((header["actors"], header["frames"]), (64, 600))
        self.assertEqual(len(patrol_window.verify(long)), 3)
        path = root / "lq-total.jsonl"
        self.assertEqual(len(actor_motion.verify(path)), 4)
        head, *rows = map(json.loads, path.read_text().splitlines())
        orig, *controls = map(json.loads, (root / "lo-before.jsonl").read_text().splitlines())
        self.assertEqual(head["binaries"]["shape-lo"], orig["binaries"]["shape-lo"])
        for row in rows:
            ref = next(r for r in controls if r["kind"] == row["kind"])
            for key in ("work", "device", "hdr", "rgba"):
                self.assertEqual(row[key], ref[key])
        control = morph_motion.verify(EVIDENCE / "skin-history/lk-morph.jsonl")
        for group in ("skin", "morph", "combined"):
            self.assertEqual(control, morph_motion.verify(root / f"lq-{group}.jsonl"))

    def test_patrol_shading_mode_cannot_hide_gpu_changes_or_fabricated_errors(self):
        root = EVIDENCE / "patrol"
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.jsonl"
            for mode in ("neutral", "skin", "shading"):
                src = "lq-neutral" if mode == "neutral" else "lq-64"
                head, *rows = map(json.loads, (root / f"{src}.jsonl").read_text().splitlines())
                if mode == "neutral":
                    rows[2]["error"][0] = [0, 0, 0]
                elif mode == "skin":
                    for row in rows:
                        if row["side"] == "grid-lq" and row["kind"] == "skin":
                            row["hdr"][0] = "ff" * 32
                else:
                    del head["shading"]
                path.write_text("\n".join(map(json.dumps, [head, *rows])), encoding="utf8")
                with self.assertRaises(ValueError):
                    patrol_window.verify(path)

    def test_actor_reverse_order_keeps_slow_frames_and_identical_geometry(self):
        root = EVIDENCE / "patrol"
        source = root / "lq-total.jsonl"
        reverse = root / "lr-total.jsonl"
        original, *controls = map(json.loads, source.read_text().splitlines())
        head, *rows = map(json.loads, reverse.read_text().splitlines())
        self.assertEqual(head["binaries"], original["binaries"])
        self.assertEqual(list(head["binaries"]), list(reversed(original["binaries"])))
        for row in rows:
            ref = next(r for r in controls if r["kind"] == row["kind"])
            for key in ("work", "device", "hdr", "rgba"):
                self.assertEqual(row[key], ref[key])
        for path, slow in ((source, [4]), (reverse, [3])):
            result = actor_motion.verify(path)
            self.assertTrue(all(r[4]*60 <= 10**9 for r in result["morph", "shape-lq"]))
            misses = [i for i, row in enumerate(result["skin", "shape-lq"], 1)
                      if row[4]*60 > 10**9]
            self.assertEqual(misses, slow)

    def test_pose_clocks_confirm_the_work_saved_in_shadow_bounds(self):
        root = EVIDENCE / "pose-bounds"
        self.assertEqual(len(actor_motion.timing_profile(root / "ls-before.jsonl")), 2)
        traces = actor_motion.timing_profile(root / "lt-trace.jsonl")
        for kind, step in (("skin", "inputs"), ("skin", "merge"), ("morph", "merge")):
            before = traces[kind, "shape-ls"]
            after = traces[kind, "shape-lt"]
            self.assertEqual((len(before), len(after)), (5, 5))
            for x, y in zip(before, after, strict=True):
                self.assertEqual(tuple(y), actor_motion.PHASES)
                for index in (0, 1):
                    self.assertLess(y[step][index], x[step][index])
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.jsonl"
            for mode in ("missing", "reversed", "offset"):
                rows = list(map(json.loads, (root / "ls-before.jsonl").read_text().splitlines()))
                parts = rows[1]["detail"][0][0]
                if mode == "missing":
                    del parts["clock"]
                elif mode == "reversed":
                    parts["clock"][4][0] = parts["clock"][3][0] - 1
                else:
                    parts["inputs_ns"] = rows[1]["rows"][0][2]
                path.write_text("\n".join(map(json.dumps, rows)), encoding="utf8")
                with self.assertRaises(ValueError):
                    actor_motion.verify(path)
        with self.assertRaises(ValueError):
            actor_motion.timing_profile(root / "lt-total.jsonl")

    def test_lift_shadow_requires_identical_geometry_and_reference(self):
        root = EVIDENCE / "pose-bounds"
        baseline = root / "lured-lift.jsonl"
        for tag in ("lu", "lv"):
            candidate = root / f"{tag}-lift.jsonl"
            scores = lift_shadow.compare(baseline, candidate)
            self.assertEqual(scores, [(23, 4576, 2496500), (0, 0, 0)])
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.jsonl"
            for field in ("off", "clipoff", "reference", "error"):
                rows = list(map(json.loads, candidate.read_text().splitlines()))
                if field == "error":
                    rows[1][field] = [1, 1, 1]
                else:
                    rows[1]["hashes"][field] = "ff"*32
                path.write_text("\n".join(map(json.dumps, rows)), encoding="utf8")
                with self.assertRaises(ValueError):
                    lift_shadow.compare(baseline, path)

    def test_pose_bounds_keep_actor_history_when_order_is_reversed(self):
        root = EVIDENCE / "pose-bounds"
        hashes, images = {}, {}
        for tag, order in (("ls-before", ["ls"]), ("lt-trace", ["ls", "lt"]),
                           ("lt-total", ["lt", "ls"]), ("lv-total", ["ls", "lv"]),
                           ("lv-reverse", ["lv", "ls"])):
            path = root / f"{tag}.jsonl"
            results = actor_motion.verify(path)
            head, *rows = map(json.loads, path.read_text().splitlines())
            self.assertEqual(list(head["binaries"]), [f"shape-{v}" for v in order])
            for side, value in head["binaries"].items():
                self.assertEqual(hashes.setdefault(side, value), value)
            for row in rows:
                image = [row[k] for k in ("work", "device", "hdr", "rgba")]
                self.assertEqual(images.setdefault(row["kind"], image), image)
            if tag.startswith("lv-"):
                self.assertNotIn("trace", head)
                for kind in ("skin", "morph"):
                    trials = results[kind, "shape-lv"]
                    self.assertEqual(len(trials), 5)
                    self.assertTrue(all(r[4]*60 <= 10**9 for r in trials))
        self.assertEqual(len(set(hashes.values())), 3)
        lift, _ = lift_shadow.verify(root / "lv-lift.jsonl")
        self.assertEqual(hashes["shape-lv"], lift["sha256"])
        control = morph_motion.verify(EVIDENCE / "skin-history/lk-morph.jsonl")
        for group in ("skin", "morph", "combined"):
            self.assertEqual(control, morph_motion.verify(root / f"lv-{group}.jsonl"))

    def test_pose_bounds_patrol_uses_unchanged_outfits_and_lighting(self):
        root = EVIDENCE / "pose-bounds"
        final = None
        for n, suffix in ((64, "64"), (16, "16"), (64, "long")):
            path = root / f"lv-{suffix}.jsonl"
            results = patrol_window.verify(path)
            head, *rows = map(json.loads, path.read_text().splitlines())
            old = EVIDENCE / f"patrol/lq-{suffix}.jsonl"
            reference, *shots = map(json.loads, old.read_text().splitlines())
            self.assertEqual((head["actors"], head["models"]), (n, reference["models"]))
            self.assertEqual(head["frames"], 600 if suffix == "long" else 100)
            self.assertFalse(head.get("shading") or head.get("neutral"))
            if suffix != "long":
                self.assertEqual(head["binaries"]["grid-lq"], reference["binaries"]["grid-lq"])
            final = final or head["binaries"]["grid-lv"]
            self.assertEqual(final, head["binaries"]["grid-lv"])
            for row in rows:
                prior = next(r for r in shots if r["kind"] == row["kind"] and r["side"] == "grid-lq")
                for k in ("work", "captures", "hdr", "rgba", "device"):
                    self.assertEqual(row[k], prior[k])
            for kind in patrol_window.KINDS:
                trials = results["grid-lv", kind]
                self.assertEqual(len(trials), 1 if suffix == "long" else 5)
                self.assertTrue(all(r[0] >= 60 and r[2]*60 <= 1000 for r in trials))

    def test_pose_bounds_preserve_independent_moving_objects(self):
        root = EVIDENCE / "pose-bounds"
        pair = json.loads((root / "lv-64.jsonl").read_text().splitlines()[0])
        sizes = (100000, 175000, 200000)
        images = {}
        for n in sizes:
            case = f"lv-grid-{n}"
            h = self.check_dynamic(f"pose-bounds/{case}", ["grid-lf", "grid-lv"],
                                   1 if n == 100000 else 8, n, images)
            self.assertEqual(h["default_threads"], n == 100000)
            self.assertEqual(h["binaries"]["grid-lv"], pair["binaries"]["grid-lv"])
            prior = EVIDENCE / f"cascade-morph/lf-grid-{n}.jsonl"
            old, *rows = map(json.loads, prior.read_text().splitlines())
            self.assertEqual(h["binaries"]["grid-lf"], old["binaries"]["grid-lf"])
            for row in rows:
                if "case" in row:
                    self.assertEqual(row["png_sha256"], images[row["case"]])

    def test_pose_bounds_preserve_interleaved_shadow_work(self):
        root = EVIDENCE / "pose-bounds"
        programs = json.loads((root / "lv-grid-175000.jsonl").read_text().splitlines()[0])["binaries"]
        for n in (24336, 32768):
            name = f"lv-interleaved-{n}"
            pair, replay = root / f"{name}.jsonl", root / f"{name}-long.jsonl"
            head, *rows = map(json.loads, pair.read_text().splitlines())
            self.assertEqual(head["layout"], "interleaved")
            self.check_shadow_windows(f"pose-bounds/{name}", list(programs), programs,
                                      n, 5, "coast", surface_all=True)
            work = [r["shadow_work"] for r in rows if "round" in r]
            self.assertEqual(len(work), 10)
            for steps in work:
                window_shadows.check_cascades(head["layout"], steps, n, 100)
                self.assertEqual(steps, work[0])
            self.check_shadow_windows(f"pose-bounds/{name}-long", ["grid-lv"],
                                      {"grid-lv": programs["grid-lv"]}, n, 1, "coast", frames=6000)
            # 失败样本仍由严格复核器拒绝，逐条核对两个程序、相位、通道和像素。
            diffs = {r["stem"]: r["changes"] for r in map(
                json.loads, (root / "lv-delta.jsonl").read_text().splitlines())}
            changes = diffs[f"interleaved-{n}"]
            expected = ({"512-3", "1024-3"} if n == 24336 else {"512-0", "1024-0", "4096-0"})
            self.assertEqual(set(changes), expected)
            with self.assertRaisesRegex(ValueError, f"{len(expected)} 张长测回读与短测不一致"):
                coast_trace.verify_replay(pair, replay)
            short = next(row["rgba_sha256"] for row in rows if row["side"] == "grid-lv" and "errors" in row)
            _, long, trial = map(json.loads, replay.read_text().splitlines())
            shots = long["rgba_sha256"]
            self.assertEqual({key for key in short if short[key] != shots[key]}, expected)
            for key, delta in changes.items():
                self.assertEqual(delta["hashes"], [short[key], shots[key]])
                self.assertEqual(delta["pixels"], [[719, 150, "B", 35, 34]] if n == 24336 else
                                 [[1176, 455, "B", 39, 38], [974, 658, "B", 200, 201]])
            self.assertEqual(trial["late"], 2)
            if n == 32768:
                self.assertEqual((trial["frame_us"][255], trial["update_us"][255]), (65303, 880))

    def test_interleaved_diagnostics_keep_thread_and_gpu_records(self):
        root = EVIDENCE / "pose-bounds"
        for label, count in (("thread", 6000), ("device", 500)):
            path = root / f"lv-32768-{label}.jsonl"
            samples = coast_trace.thread_samples(path)["grid-lv"]
            self.assertEqual(len(samples), count)
            gpu = label == "device"
            frames = coast_trace.analyze(path, shadows=True, device=gpu)["grid-lv"]
            self.assertEqual([s[2] for s in samples], [s[0] for s in frames])
            source = root / ("lv-interleaved-32768.jsonl" if gpu else "lv-interleaved-32768-long.jsonl")
            head, *rows = map(json.loads, path.read_text().splitlines())
            baseline, *ref = map(json.loads, source.read_text().splitlines())
            self.assertEqual(head["binaries"], baseline["binaries"])
            self.assertEqual(list(head["binaries"]), list(reversed(baseline["binaries"])))
            self.assertEqual(head["surface_sha256"], baseline["surface_sha256"])
            self.assertEqual(head["layout"], "interleaved")
            self.assertEqual(sum(us*60 > 10**6 for us, _ in frames), 11 if gpu else 480)
            if gpu:
                self.assertTrue(all(phases[-4]*60 <= 10**9 for _, phases in frames))
            else:
                # 诊断长测与正式短测逐帧相同，正式长测的三处摘要差异仍须单独拒绝。
                _, *ref = map(json.loads, (root / "lv-interleaved-32768.jsonl").read_text().splitlines())
            for row in rows:
                if "rgba_sha256" in row:
                    other = next(r for r in ref if r["side"] == row["side"] and "rgba_sha256" in r)
                    self.assertEqual(row["rgba_sha256"], other["rgba_sha256"])

    def test_coast_masks_preserve_model_slots_at_every_span(self):
        root = EVIDENCE / "cascade-spans"
        src = root / "mb-spans.jsonl"
        ref = EVIDENCE / "rigid-extents" / "lx-layers.jsonl"
        stats = cascade_spans.verify(src, ref)
        totals = {size: list(map(sum, zip(*layers))) for size, layers in stats.items()}
        self.assertEqual(totals[256], [516, 3414, 3788, 20082, 4943, 9792])
        self.assertLess(totals[1024][3], totals[256][3])
        self.assertLess(totals[1024][4], totals[256][4])
        header, *layers = map(json.loads, src.read_text().splitlines())
        self.assertEqual([row["hidden"] for row in layers], [32097, 30497, 30497, 880])
        # 即使总数没变，改一个保留槽号也必须失败。
        layer = next(row for row in layers if row["runs"])
        layer["runs"][0][0] += 1
        layer["runs"][0][1] += 1
        with self.assertRaisesRegex(ValueError, "绘制区间"):
            cascade_spans.replay(layer, 1024)

    def test_cascade_timing_compares_same_pose(self):
        root = EVIDENCE / "cascade-spans"
        old = EVIDENCE / "rigid-extents" / "lx-task.jsonl"
        control = json.loads(old.read_text().splitlines()[0])
        pair = json.loads((root/"mb-task.jsonl").read_text().splitlines()[0])
        for name in ["ma-before", "mb-task", "me-task", "mb-terraces-task",
                     "mb-interleaved-task", "mb-coast-task"]:
            source = root/f"{name}.jsonl"
            head, *rows = map(json.loads, source.read_text().splitlines())
            self.assertEqual(head["binaries"]["grid-lx"], control["binaries"]["grid-lx"])
            if name == "ma-before":
                self.assertEqual(list(head["binaries"]), ["grid-lx"])
            else:
                self.assertEqual(head["binaries"], pair["binaries"])
            self.assertEqual(head["surface_sha256"], control["surface_sha256"])
            data = coast_trace.analyze(source, device=True)
            samples = rigid_packing.cascade_samples(source)
            paired = rigid_packing.matched_cascades(source)
            rounds = rigid_packing.cascade_rounds(source)
            for side, frames in samples.items():
                self.assertEqual(len(frames), 500)
                self.assertEqual([row[1] for row in rounds[side]],
                                 [median(p[1] for _, p in frames[i:i+100]) for i in range(0, 500, 100)])
                self.assertEqual([us for us, _ in frames], [us for us, _ in data[side]])
                late = [i for i, (us, _) in enumerate(frames) if us*60 > 10**6]
                expected = [i for i in late if any(j not in late for j in range(i % 100, 500, 100))]
                self.assertEqual([(r-1)*100+k for r, k, _, _ in paired[side]], expected)
                for trial, pose, slow, matched in paired[side]:
                    i = (trial-1)*100+pose
                    self.assertIn(i, late)
                    self.assertEqual(slow, frames[i][1])
                    refs = [frames[j][1] for j in range(pose, 500, 100) if j not in late]
                    self.assertEqual(matched, list(map(median, zip(*refs))))
                    self.assertEqual(slow[5], matched[5])
            images = [r["rgba_sha256"] for r in rows if "rgba_sha256" in r]
            self.assertEqual(len(images), len(data))
            self.assertEqual(images, [images[0]]*len(images))

    def test_cascade_matching_rejects_wrong_image_and_round(self):
        path = EVIDENCE / "cascade-spans/mb-task.jsonl"
        data = list(map(json.loads, path.read_text().splitlines()))
        with tempfile.TemporaryDirectory() as tmp:
            copy = Path(tmp) / "mixed.jsonl"
            shots = next(row["rgba_sha256"] for row in data if "rgba_sha256" in row)
            saved = shots.pop("1024-0")
            copy.write_text("\n".join(map(json.dumps, data)), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "十六张回读"):
                rigid_packing.matched_cascades(copy)
            shots["1024-0"] = saved
            next(row for row in data if "round" in row)["round"] = 2
            copy.write_text("\n".join(map(json.dumps, data)), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "采样顺序"):
                rigid_packing.matched_cascades(copy)

    def test_cascade_same_pose_checks_thread_and_gpu(self):
        path = EVIDENCE / "cascade-spans/mb-task.jsonl"
        data = coast_trace.analyze(path, device=True)
        clocks = coast_trace.thread_samples(path)
        matches = rigid_packing.matched_cascades(path, device=True)
        for side, rows in matches.items():
            self.assertTrue(rows)
            for trial, k, slow, ref in rows:
                i = (trial-1)*100 + k
                wall, phases = data[side][i]
                self.assertEqual(slow[6:], (wall*1000, *clocks[side][i][3][3][:2], *phases[-4:-2]))
                on_time = [t for t, _ in data[side][k::100] if t*60 <= 10**6]
                self.assertEqual(ref[6], median(on_time)*1000)
        # 全部轮次在同一相位超期时，不能从相邻相位补对照。
        frames = [(17000 if i % 100 == 1 else 12000, [i]) for i in range(500)]
        self.assertEqual(list(rigid_packing.same_pose(frames)), [])
        frames[201] = (14000, [42])
        self.assertEqual(list(rigid_packing.same_pose(frames)),
                         [(n, 1, [(n-1)*100+1], [42]) for n in (1, 2, 4, 5)])

    def test_off_center_endpoints_same_packing(self):
        root = EVIDENCE / "cascade-spans"
        ref = EVIDENCE / "rigid-extents" / "lx-cpu.jsonl"
        previous, *before = map(json.loads, ref.read_text().splitlines())
        programs = dict(previous["binaries"])
        for name, baseline, first in [("mc", "lx", False), ("md", "lx", True),
                                      ("mf", "lw", False), ("mg", "lw", True),
                                      ("mh", "lx", True), ("mi", "lx", False)]:
            path = root/f"{name}-cpu.jsonl"
            results = rigid_extents.verify(path)
            self.assertEqual(len(results), 8)
            head, *rows = map(json.loads, path.read_text().splitlines())
            names = [f"shape-{baseline}", "shape-mc"]
            self.assertEqual(list(head["binaries"]), names[::-1] if first else names)
            for side, value in head["binaries"].items():
                self.assertEqual(programs.setdefault(side, value), value)
            for a, b in zip(before[:4], rows[:4], strict=True):
                for key in ("offset", "threads", *rigid_extents.SIZES):
                    self.assertEqual(a[key], b[key])

    def test_cascade_span_product_control(self):
        root = EVIDENCE / "cascade-spans"
        pair = json.loads((root/"mb-task.jsonl").read_text().splitlines()[0])
        products = None
        for name in ["mf-task", "mg-task"]:
            path = root/f"{name}.jsonl"
            head, *rows = map(json.loads, path.read_text().splitlines())
            sides = list(head["binaries"])
            self.assertEqual(sides if name == "mf-task" else sides[::-1], ["grid-mb", "grid-mc"])
            self.assertEqual(head["binaries"]["grid-mb"], pair["binaries"]["grid-mb"])
            self.assertEqual(head["surface_sha256"], pair["surface_sha256"])
            if products is not None:
                self.assertEqual(products, head["binaries"])
            products = head["binaries"]
            sampled = rigid_packing.task_clocks(path)
            matched = rigid_packing.matched_cascades(path, device=True)
            self.assertEqual(list(matched), sides)
            self.assertEqual([len(sampled[side]) for side in sides], [500, 500])

    def test_cascade_geometry_in_motion(self):
        root = EVIDENCE / "cascade-spans"
        programs = json.loads((root/"mb-interleaved-32768.jsonl").read_text().splitlines()[0])["binaries"]
        self.assertEqual(list(programs), ["grid-lx", "grid-mc"])
        for tag, side in [("mb-task", "grid-lx"), ("mf-task", "grid-mc")]:
            diagnostic = json.loads((root/f"{tag}.jsonl").read_text().splitlines()[0])
            self.assertEqual(programs[side], diagnostic["binaries"][side])
        for layout, count in [("interleaved", 32768), ("interleaved", 24336),
                              ("terraces", 24336), ("coast", 24336)]:
            stem = f"mb-{layout}-{count}"
            short, long = root/f"{stem}.jsonl", root/f"{stem}-long.jsonl"
            head, *rows = map(json.loads, short.read_text().splitlines())
            self.assertEqual(head["layout"], layout)
            self.check_shadow_windows(f"cascade-spans/{stem}", list(programs), programs,
                                      count, 5, "coast", surface_all=True)
            work = [r["shadow_work"] for r in rows if "round" in r]
            self.assertEqual(len(work), 10)
            for steps in work:
                self.assertEqual(steps, work[0])
                window_shadows.check_cascades(layout, steps, count, 100)
            self.check_shadow_windows(f"cascade-spans/{stem}-long", ["grid-mc"],
                                      {"grid-mc": programs["grid-mc"]}, count, 1, "coast", frames=6000)
            if count == 32768:
                # 正式长测两张图与短测不符，重放检查必须继续拒绝该记录。
                with self.assertRaisesRegex(ValueError, "2 张.*4096-0.*512-0"):
                    coast_trace.verify_replay(short, long)
            else:
                coast_trace.verify_replay(short, long)

    def test_replay_rejects_the_cross_process_blue_deltas(self):
        root = EVIDENCE / "cascade-spans"
        files = [root/f"mb-interleaved-32768{suffix}.jsonl" for suffix in ("", "-long")]
        before, after = [shadow_regions.inputs(path)[1] for path in files]
        delta = json.loads((root/"mb-delta.jsonl").read_text())
        self.assertEqual(delta["stem"], "interleaved-32768")
        self.assertEqual(set(delta["changes"]), {"512-0", "4096-0"})
        for key, data in delta["changes"].items():
            self.assertEqual(data["hashes"], [r["rgba_sha256"][key] for r in (before, after)])
            self.assertEqual(data["pixels"], [[1176, 455, "B", 39, 38], [974, 658, "B", 200, 201]])
        stats = [shadow_regions.verify(f, json.loads((root/f"{f.stem}-regions.jsonl").read_text()))
                 for f in files]
        self.assertEqual(stats[0][512, "rest"], stats[1][512, "rest"])
        for size in (512, 1024):
            self.assertEqual(stats[0][size, "shadow"], stats[1][size, "shadow"])
        diffs = {k: [b-a for a, b in zip(v, after["errors"][k], strict=True)]
                 for k, v in before["errors"].items() if v != after["errors"][k]}
        self.assertEqual(diffs, {"1024-0": [2, 2], "1024-1": [0, 0, 2]})

    def test_terraces_and_interleaving_keep_surface_images(self):
        root = EVIDENCE / "cascade-spans"
        def shots(layout):
            path = root/f"mb-{layout}-24336.jsonl"
            header, *data = map(json.loads, path.read_text().splitlines())
            self.assertEqual(header["layout"], layout)
            self.assertEqual(header["bodies"], 24336)
            return (header["binaries"], header["surface_sha256"],
                    {row["side"]: row["rgba_sha256"] for row in data if "rgba_sha256" in row},
                    [row["shadow_work"] for row in data if "round" in row])
        column, row = shots("interleaved"), shots("terraces")
        self.assertEqual(column[:3], row[:3])
        self.assertNotEqual(column[3][0], row[3][0])
        for records in zip(column[3], row[3], strict=True):
            for (first, _), (second, _) in zip(*records, strict=True):
                self.assertEqual(first, second)

    def test_cascade_span_shadow_regions_and_motion(self):
        root = EVIDENCE / "cascade-spans"
        results = {}
        for key in ("interleaved-32768", "interleaved-24336", "terraces-24336", "coast-24336"):
            pair = root/f"mb-{key}.jsonl"
            regions = json.loads((root/f"mb-{key}-regions.jsonl").read_text())
            stats = shadow_regions.verify(pair, regions)
            results[key] = stats
            for name in shadow_regions.REGIONS:
                lo, high = (stats[size, name] for size in (512, 1024))
                self.assertEqual(lo["coverage"], high["coverage"])
                self.assertLess(high["mae"], lo["mae"])
                self.assertLess(high["motion"], lo["motion"])
        self.assertEqual(results["interleaved-24336"], results["terraces-24336"])

    def test_cascade_spans_preserve_independent_moving_objects(self):
        root = EVIDENCE / "cascade-spans"
        pair = json.loads((root / "mb-interleaved-32768.jsonl").read_text().splitlines()[0])
        sizes = (100000, 175000, 200000)
        images = {}
        for n in sizes:
            case = f"mb-grid-{n}"
            h = self.check_dynamic(f"cascade-spans/{case}", ["grid-lx", "grid-mc"],
                                   1 if n == 100000 else 8, n, images)
            self.assertEqual(h["default_threads"], n == 100000)
            self.assertEqual(h["binaries"]["grid-mc"], pair["binaries"]["grid-mc"])
            prior = EVIDENCE / f"rigid-extents/lx-grid-{n}.jsonl"
            old, *rows = map(json.loads, prior.read_text().splitlines())
            self.assertEqual(h["binaries"]["grid-lx"], old["binaries"]["grid-lx"])
            for row in rows:
                if "case" in row:
                    self.assertEqual(row["png_sha256"], images[row["case"]])

    def test_cascade_probe_after_separate_depth_readback(self):
        root = EVIDENCE / "cascade-spans"
        ref = root/"mb-interleaved-32768.jsonl"
        failure = json.loads((root/"mb-layer-4096-failure.jsonl").read_text())
        self.assertEqual((failure["key"], failure["frames"], failure["exit_code"]), ("4096-0", 100, 3221226505))
        self.assertIn("缓冲区规模", failure["first_error"][1])
        pair = root/"mj-interleaved-32768.jsonl"
        long = root/"mj-interleaved-32768-long.jsonl"
        old, before = shadow_regions.inputs(ref)
        current, after = shadow_regions.inputs(pair)
        programs = current["binaries"]
        self.assertEqual(programs["grid-mc"], old["binaries"]["grid-mc"])
        self.assertEqual(programs[failure["program"]], failure["sha256"])
        self.assertEqual(before["rgba_sha256"], after["rgba_sha256"])
        self.check_shadow_windows("cascade-spans/mj-interleaved-32768", ["grid-mc", "grid-mj"],
                                  programs, 32768, 5, "coast", surface_all=True)
        self.check_shadow_windows("cascade-spans/mj-interleaved-32768-long", ["grid-mj"],
                                  {"grid-mj": programs["grid-mj"]}, 32768, 1, "coast", frames=6000)
        coast_trace.verify_replay(pair, long)

        table = (EVIDENCE/"rigid-extents/lx-srgb.jsonl").read_text(encoding="utf8")
        tables = {hashlib.sha256(table.replace("\n", eol).encode()).hexdigest() for eol in ("\n", "\r\n")}
        original = None
        for stem, size in [("mb", 512), ("mj", 512), ("mj", 4096)]:
            path = root/f"{stem}-layer-{size}.jsonl"
            records = list(map(json.loads, path.read_text().splitlines()))
            key = f"{size}-0"
            baseline = stem == "mb"
            short = ref if baseline else pair
            replay = coast_probe.compare(path, short)
            expected = [(100, 8, [], [])]
            if baseline or size == 4096:
                expected.append((6000, 8, [], []))
            self.assertEqual(replay, expected)
            data = json.loads((root/f"{stem}-compare-{size}.jsonl").read_text())
            self.assertEqual(data["key"], key)
            hashes = [r["planes"]["hdr"][1] for r in records]
            if baseline:
                original = records[0]
            elif size == 512:
                # 单层复用与改动前的一次性读回逐层相同。
                for field in ("planes", "layers", "rgba_sha256", "shadow_work"):
                    self.assertEqual(original[field], records[0][field])
                hashes.insert(0, original["planes"]["hdr"][1])
            self.assertEqual(data["hdr"]["hashes"], hashes)
            self.assertEqual(data["hdr"]["pixels"], [])
            for r, sample in zip(records, data["results"], strict=True):
                self.assertEqual(r["key"], key)
                self.assertEqual(r["program"], "grid-mc" if baseline else "grid-mj")
                self.assertEqual(r["planes"]["depth"][0], 16 * size**2)
                self.assertEqual(set(r["layers"]), set(coast_probe.LAYERS))
                t = sample["transfer"]
                self.assertIn(t["transfer_sha256"], tables)
                self.assertEqual(t["hdr"], r["planes"]["hdr"][1])
                self.assertEqual(t["rgba"], r["rgba_sha256"][key])
                self.assertEqual(t["rebuilt"], t["rgba"])
                self.assertEqual(t["mismatches"], [0]*4)
                self.assertEqual([(p[0], p[1], p[-2]) for p in sample["pixels"]],
                                 [(1176, 455, 39), (974, 658, 200)])

    def test_rigid_extents_packing(self):
        root = EVIDENCE / "rigid-extents"
        prior = root / "lw-cpu.jsonl"
        pair = root / "lx-cpu.jsonl"
        self.assertEqual(len(rigid_extents.verify(prior)), 4)
        self.assertEqual(len(rigid_extents.verify(pair)), 8)
        reverse = root / "ly-cpu.jsonl"
        self.assertEqual(len(rigid_extents.verify(reverse)), 8)
        other, *c = map(json.loads, reverse.read_text().splitlines())
        before, *a = map(json.loads, prior.read_text().splitlines())
        after, *b = map(json.loads, pair.read_text().splitlines())
        self.assertEqual(list(after["binaries"]), ["shape-lw", "shape-lx"])
        self.assertEqual(before["binaries"]["shape-lw"], after["binaries"]["shape-lw"])
        self.assertEqual(other, after)
        self.assertEqual(list(other["binaries"]), ["shape-lx", "shape-lw"])
        for ref, case, reversed_case in zip(a, b[:4], c[:4], strict=True):
            for key in rigid_extents.SIZES:
                self.assertEqual(ref[key], case[key])
                self.assertEqual(ref[key], reversed_case[key])
        for row in a+b+c:
            self.assertTrue(all(cycles > 0 for _, cycles, _ in row["rows"]))
        with tempfile.TemporaryDirectory() as tmp:
            # 修改一轮尾组摘要，计时齐全也必须拒绝。
            bad = Path(tmp) / "bad.jsonl"
            b[-1]["bounds"] = "ab"*32
            bad.write_text("\n".join(map(json.dumps, [after, *b])), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "包围盒不一致"):
                rigid_extents.verify(bad)

    def test_rigid_extents_worker_counters(self):
        root = EVIDENCE / "rigid-extents"
        reference = EVIDENCE / "pose-bounds" / "lv-32768-device.jsonl"
        prior = json.loads(reference.read_text().splitlines()[0])
        all_shots = []
        for name, sides in [("lw-before", ["grid-lv"]), ("lx-task", ["grid-lv", "grid-lx"]),
                            ("ly-task", ["grid-lx", "grid-lv"])]:
            source = root / f"{name}.jsonl"
            head, *rows = map(json.loads, source.read_text().splitlines())
            self.assertEqual(list(head["binaries"]), sides)
            self.assertEqual(head["binaries"]["grid-lv"], prior["binaries"]["grid-lv"])
            self.assertEqual(head["surface_sha256"], prior["surface_sha256"])
            self.assertEqual((head["layout"], head["bodies"]), ("interleaved", 32768))
            phases = coast_trace.analyze(source, device=True)
            clocks = rigid_packing.task_clocks(source)
            self.assertEqual(list(phases), sides)
            steps = rigid_packing.cascade_samples(source)
            self.assertEqual(list(steps), sides)
            for side in sides:
                self.assertEqual([v[0] for v in steps[side]], [p[0] for p in phases[side]])
            self.assertEqual(list(clocks), sides)
            for side in sides:
                self.assertEqual(len(clocks[side]), 500)
                self.assertEqual([r[2] for r in clocks[side]], [r[0] for r in phases[side]])
                for _, _, _, (total, longest, cycles, kernel, user) in clocks[side]:
                    self.assertGreaterEqual(total, longest)
                    self.assertGreater(min(longest, cycles), 0)
                    self.assertGreaterEqual(min(kernel, user), 0)
            shots = [r["rgba_sha256"] for r in rows if "rgba_sha256" in r]
            self.assertEqual(len(shots), len(sides))
            all_shots.extend(shots)
        self.assertEqual(all_shots, [all_shots[0]]*5)

    def test_rigid_extents_preserve_interleaved_shadow_work(self):
        root = EVIDENCE / "rigid-extents"
        programs = json.loads((root / "lx-task.jsonl").read_text().splitlines()[0])["binaries"]
        for n in (24336, 32768):
            name = f"lx-interleaved-{n}"
            pair, replay = root / f"{name}.jsonl", root / f"{name}-long.jsonl"
            head, *rows = map(json.loads, pair.read_text().splitlines())
            self.assertEqual(head["layout"], "interleaved")
            self.check_shadow_windows(f"rigid-extents/{name}", list(programs), programs,
                                      n, 5, "coast", surface_all=True)
            work = [r["shadow_work"] for r in rows if "round" in r]
            self.assertEqual(len(work), 10)
            for steps in work:
                window_shadows.check_cascades(head["layout"], steps, n, 100)
                self.assertEqual(steps, work[0])
            self.check_shadow_windows(f"rigid-extents/{name}-long", ["grid-lx"],
                                      {"grid-lx": programs["grid-lx"]}, n, 1, "coast", frames=6000)
            late = coast_trace.verify_replay(pair, replay)
            self.assertEqual(sum(late), 2 if n == 24336 else 483)
            long_frame = json.loads(replay.read_text().splitlines()[-1])
            self.assertEqual(long_frame["p99_us"], 14911 if n == 24336 else 19265)
            self.assertEqual(long_frame["passed"], n == 24336)

    def test_rigid_extents_preserve_independent_moving_objects(self):
        root = EVIDENCE / "rigid-extents"
        pair = json.loads((root / "lx-task.jsonl").read_text().splitlines()[0])
        sizes = (100000, 175000, 200000)
        images = {}
        for n in sizes:
            case = f"lx-grid-{n}"
            h = self.check_dynamic(f"rigid-extents/{case}", ["grid-lv", "grid-lx"],
                                   1 if n == 100000 else 8, n, images)
            self.assertEqual(h["default_threads"], n == 100000)
            self.assertEqual(h["binaries"]["grid-lx"], pair["binaries"]["grid-lx"])
            prior = EVIDENCE / f"pose-bounds/lv-grid-{n}.jsonl"
            old, *rows = map(json.loads, prior.read_text().splitlines())
            self.assertEqual(h["binaries"]["grid-lv"], old["binaries"]["grid-lv"])
            for row in rows:
                if "case" in row:
                    self.assertEqual(row["png_sha256"], images[row["case"]])

    def test_coast_32768_transfer(self):
        root = EVIDENCE / "rigid-extents"
        probe = root / "lx-layers.jsonl"
        ref = root / "lx-interleaved-32768.jsonl"
        tested = coast_probe.compare(probe, ref)
        a, b = map(json.loads, probe.read_text().splitlines())
        self.assertEqual([r["plan"] for r in (a, b)], [window_shadows.plan(32768, n) for n in (100, 6000)])
        self.assertEqual(tested, [(100, 8, [], []), (6000, 8, [], [])])
        for tag in coast_probe.PLANES:
            self.assertEqual(a["planes"][tag], b["planes"][tag])
        path = root / "lx-srgb.jsonl"
        table = path.read_text(encoding="utf8")
        hashes = {hashlib.sha256(table.replace("\n", eol).encode()).hexdigest() for eol in ("\n", "\r\n")}
        tables = list(map(json.loads, table.splitlines()))
        self.assertEqual(tables, list(map(json.loads, (EVIDENCE/"caster-endpoints"/"kq-srgb.jsonl")
                                         .read_text().splitlines())))
        data = list(map(json.loads, (root/"lx-display.jsonl").read_text().splitlines()))
        for row, capture in zip(data, [a, b], strict=True):
            self.assertIn(row["transfer_sha256"], hashes)
            self.assertEqual((row["key"], row["plan"]), ("1024-0", capture["plan"]))
            self.assertEqual(row["hdr"], capture["planes"]["hdr"][1])
            self.assertEqual(row["rgba"], capture["rgba_sha256"]["1024-0"])
            self.assertEqual(row["rgba"], row["rebuilt"])
            self.assertEqual(row["mismatches"], [0]*4)
        diff = json.loads((root/"lx-hdr-delta.jsonl").read_text())
        self.assertEqual(diff["hashes"], [v["hdr"] for v in data])
        self.assertEqual(diff["pixels"], [])

    def test_display_transfer_preserves_prior_anomaly(self):
        root = EVIDENCE / "caster-endpoints"
        control = list(map(json.loads, (root / "kp-layers.jsonl").read_text().splitlines()))
        path = EVIDENCE / "rigid-extents" / "lx-prior-hdr.jsonl"
        rows = list(map(json.loads, path.read_text().splitlines()))
        self.assertEqual(len(rows), 3)
        table = (root / "kq-srgb.jsonl").read_text(encoding="utf8")
        hashes = {hashlib.sha256(table.replace("\n", eol).encode()).hexdigest() for eol in ("\n", "\r\n")}
        for case, row in zip(control, rows, strict=True):
            self.assertIn(row["transfer_sha256"], hashes)
            self.assertEqual((case["key"], case["plan"]), (row["key"], row["plan"]))
            self.assertEqual(row["hdr"], case["planes"]["hdr"][1])
            self.assertEqual(row["rgba"], case["rgba_sha256"][row["key"]])
            self.assertEqual(row["rebuilt"], row["rgba"])
            self.assertEqual(row["mismatches"], [0]*4)
        self.assertNotEqual(rows[0]["rebuilt"], rows[1]["rebuilt"])
        self.assertEqual(rows[0]["rebuilt"], rows[2]["rebuilt"])

    def test_coast_display_transfer_detects_changed_channels(self):
        # 伪造两张相同的单调表，把零、负值、超白与一个跨阈值的绿通道放在首像素。
        tables = [{"format": fmt, "gpu": "Mock", "backend": "Test", "count": 15616,
                   "thresholds": list(range(256))} for fmt in ("Rgba8UnormSrgb", "Bgra8UnormSrgb")]
        hdr = struct.pack("<4H", 0x8001, 100, 0x4100, 0) + bytes((1280*720-1)*8)
        target = bytes((0, 100, 255, 255)) + bytes((0, 0, 0, 255))*(1280*720-1)
        rgba = target[:1]+b"c"+target[2:]
        row = {"device": "Mock Test", "key": "512-0", "plan": "test",
               "planes": {"hdr": [len(hdr), hashlib.sha256(hdr).hexdigest()]},
               "rgba_sha256": {"512-0": hashlib.sha256(rgba).hexdigest()}}
        result = coast_probe.display_transfer(hdr, rgba, row, tables)
        self.assertEqual(result["mismatches"], [0, 1, 0, 0])
        self.assertEqual(result["rebuilt"], hashlib.sha256(target).hexdigest())
        self.assertEqual(result["over_white"], [0, 0, 1])
        with self.assertRaisesRegex(ValueError, "同一帧"):
            coast_probe.display_transfer(hdr, target, row, tables)
        tables[1]["thresholds"][-1] += 1
        with self.assertRaisesRegex(ValueError, "色阶"):
            coast_probe.display_transfer(hdr, rgba, row, tables)

    def test_transform_round_dynamic_windows(self):
        root = EVIDENCE / "transform-depth"
        probe = root / "ko-175-trace.jsonl"
        programs = json.loads(probe.read_text().splitlines()[0])["binaries"]
        self.assertEqual(list(dynamic_pairs.verify(probe)), ["grid-jj", "grid-ko"])
        images = {}
        for n in (100000, 175000, 200000):
            h = self.check_dynamic(f"transform-depth/ko-grid-{n}", list(programs),
                                   1 if n == 100000 else 8, n, images)
            self.assertEqual((h["binaries"], h["default_threads"]), (programs, n == 100000))
            baseline = EVIDENCE / "transform-taa" / f"jj-grid-{n}.jsonl"
            header, *rows = map(json.loads, baseline.read_text().splitlines())
            self.assertEqual(programs["grid-jj"], header["binaries"]["grid-jj"])
            for row in rows:
                if "case" in row:
                    self.assertEqual(images[row["case"]], row["png_sha256"])
        for row in map(json.loads, probe.read_text().splitlines()[1:]):
            self.assertEqual(row["png_sha256"], images[dynamic_pairs.KEY])

        repeat = self.check_dynamic("transform-depth/ko-175-repeat", list(programs), 8, 175000,
                                    images, short_frames=600, static_frames=600)
        self.assertEqual(repeat["binaries"], programs)
        self.assertFalse(repeat["default_threads"])

    def test_transform_round_mixed_windows(self):
        prefix = "transform-depth"
        root = EVIDENCE / prefix
        programs = json.loads((root / "ko-175-trace.jsonl").read_text().splitlines()[0])["binaries"]
        for layout, n in [("interleaved", 32768), ("interleaved", 24336),
                          ("terraces", 24336), ("coast", 24336)]:
            stem = f"ko-{layout}-{n}"
            pair = root / f"{stem}.jsonl"
            header, *data = map(json.loads, pair.read_text().splitlines())
            self.assertEqual(header["layout"], layout)
            self.check_shadow_windows(f"{prefix}/{stem}", list(programs), programs,
                                      n, 5, "coast", surface_all=True)
            work = [r["shadow_work"] for r in data if "round" in r]
            self.assertEqual(len(work), 10)
            for steps in work:
                window_shadows.check_cascades(layout, steps, n, 100)
                self.assertEqual(work[0], steps)
            self.check_shadow_windows(f"{prefix}/{stem}-long", ["grid-ko"],
                                      {"grid-ko": programs["grid-ko"]}, n, 1, "coast", frames=6000)
            replay = root / f"{stem}-long.jsonl"
            if layout == "interleaved" and n == 24336:
                with self.assertRaisesRegex(ValueError, "3 张.*1024-3.*4096-3.*512-3"):
                    coast_trace.verify_replay(pair, replay)
            else:
                coast_trace.verify_replay(pair, replay)

    def test_32768_worker_trace_stays_inside_shadow_bounds(self):
        prefix = "transform-depth"
        root = EVIDENCE / prefix
        path = root / "ko-32768.jsonl"
        reference = root / "ko-interleaved-32768.jsonl"
        header, *rows = map(json.loads, reference.read_text().splitlines())
        h, *trial = map(json.loads, path.read_text().splitlines())
        self.assertEqual(h["layout"], header["layout"])
        self.assertEqual([r for r in trial if "errors" in r], [r for r in rows if "errors" in r])
        programs = header["binaries"]
        self.check_shadow_windows(f"{prefix}/ko-32768", list(programs), programs, 32768,
                                  5, "coast", surface_all=True)
        pairs = coast_trace.analyze(path, device=True)
        tasks = list(rigid_packing.samples(path))
        self.assertEqual(len(tasks), 10)
        for side in programs:
            intervals = [r for name, _, _, _, parts in tasks if name == side for r in parts]
            self.assertEqual((len(intervals), len(pairs[side])), (500, 500))
            self.assertTrue(all(0 < r[-1] <= 8 for r in intervals))

    def test_transform_round_markers(self):
        root = EVIDENCE / "transform-depth"
        base, trial = root / "kn-cpu.jsonl", root / "ko-cpu.jsonl"
        recorded = EVIDENCE / "transform-taa/ji-cpu.jsonl"

        def hashes(source):
            return json.loads(source.read_text().splitlines()[0])["binaries"]

        self.assertEqual(hashes(base)["dirty-ji"], hashes(recorded)["dirty-ji"])
        self.assertEqual(hashes(base)["dirty-kn"], hashes(trial)["dirty-kn"])
        self.assertEqual(list(transform_queue.verify(base)), ["dirty-ji", "dirty-kn"])
        pair = transform_queue.verify(trial)
        self.assertEqual(list(pair), ["dirty-kn", "dirty-ko"])
        before, after = pair.values()
        for n in (2048, 4096, 175000):
            self.assertEqual(len(before[n]), 5)
            # 对存档逐帧重算后核对方向。小于计时刻度的取键不单独求比值。
            self.assertTrue(all(b[2] < a[2] for a, b in zip(before[n], after[n], strict=True)))

    def test_depth_at_occlusion_changes_preserves_still_edges(self):
        root = EVIDENCE / "transform-depth"
        base = EVIDENCE / "transform-taa"
        before, after = base / "jk-edges.jsonl", root / "ko-edges.jsonl"
        values = {(key, band): (n, mae, motion, trail)
                  for key, band, view, n, mae, motion, trail in taa_edges.compare([before, after])
                  if view == "taa"}
        self.assertEqual(values[(before.stem, "still")], values[(after.stem, "still")])
        a, b = (values[(p.stem, "moving")] for p in (before, after))
        self.assertEqual(a[0], 3339)
        self.assertTrue(all(x < y for x, y in zip(b[1:], a[1:], strict=True)))
        records = map(json.loads, (root / "ko-wall.jsonl").read_text().splitlines())
        self.assertEqual(list(records), [
            dict(program="kn", samples=320, ghost=268, peak=255),
            dict(program="ko", samples=320, ghost=0, peak=0),
        ])
        reference = root / "kn-mixed.jsonl"
        trial = root / "ko-mixed.jsonl"
        self.assertEqual(list(taa_mixed.verify(reference)), ["mixed-kn"])
        self.assertEqual(list(taa_mixed.verify(trial)), ["mixed-kn", "mixed-ko"])
        first, control = map(json.loads, reference.read_text().splitlines())
        head, *rows = map(json.loads, trial.read_text().splitlines())
        self.assertEqual(first["binaries"]["mixed-kn"], head["binaries"]["mixed-kn"])
        for r in rows:
            for name in ("device", "shadow_draws", "hdr"):
                self.assertEqual(r[name], control[name])
            self.assertEqual(r["side"] == "mixed-kn", r["rgba"] == control["rgba"])

    def test_interleaved_device_intervals_and_shadow_work(self):
        prefix = "transform-depth/kn-32768"
        profile = EVIDENCE / f"{prefix}.jsonl"
        origin = EVIDENCE / "transform-taa/jj-interleaved-32768-long.jsonl"
        header, control, _ = map(json.loads, origin.read_text().splitlines())
        probe, capture, *rows = map(json.loads, profile.read_text().splitlines())
        self.assertEqual(probe["layout"], "interleaved")
        self.assertEqual(header["surface_sha256"], probe["surface_sha256"])
        self.assertEqual(control, capture)
        self.check_shadow_windows(prefix, ["grid-jj"], header["binaries"], 32768, 5, "coast")
        phases = coast_trace.analyze(profile, device=True)["grid-jj"]
        self.assertEqual(len(phases), 500)
        self.assertTrue(all(steps["shadow_work"] == rows[0]["shadow_work"] for steps in rows))
        late = [(t, a) for t, a in phases if t*60 > 1_000_000]
        self.assertEqual(len(late), 37)
        self.assertTrue(all(a[2] > 7_000_000 and a[5] > 3_000_000 for _, a in late))
        self.assertTrue(all(a[-4]*60 <= 1_000_000_000 for _, a in phases))

    def test_taa_origin_after_jitter_correction(self):
        for sample in ("transform-taa/jk-origin", "transform-depth/ko-origin"):
            self.check_taa_origin(EVIDENCE / f"{sample}.jsonl")

    def check_taa_origin(self, path):
        records = list(map(json.loads, path.read_text().splitlines()))
        self.assertEqual(len({(r["adapter"], r["backend"]) for r in records}), 1)
        for row, (x, z) in zip(records, ((0, 0), (781, -782)), strict=True):
            self.assertEqual(row["home"], {"x": x, "z": z})
            frames = row["frames"]
            self.assertEqual([r["frame"] for r in frames], list(range(32)))
            for r in frames:
                self.assertEqual([len(bytes.fromhex(h)) for h in r["hashes"]], [32, 32])
                self.assertTrue(0 <= r["peak"] <= 16)
            for field, name in (("total", "spatial"), ("motion", "motion")):
                self.assertEqual(row[name], max(r[field] for r in frames)/(256*144*3))
                self.assertLess(row[name], 0.05)

    def test_taa_resolve_reuses_the_same_inputs(self):
        root = EVIDENCE / "transform-taa"
        old, pair = (root / f"{name}-mixed.jsonl" for name in ("ji", "jk"))
        self.assertEqual(list(taa_mixed.verify(old)), ["mixed-ji"])
        sides = taa_mixed.verify(pair)
        self.assertEqual(list(sides), ["mixed-ji", "mixed-jk"])
        self.assertEqual([len(r) for r in sides.values()], [5, 5])
        first, reference, *_ = map(json.loads, old.read_text().splitlines())
        header, *rows = map(json.loads, pair.read_text().splitlines())
        self.assertEqual(first["binaries"]["mixed-ji"], header["binaries"]["mixed-ji"])
        for r in rows:
            for key in ("hdr", "device", "shadow_draws"):
                self.assertEqual(reference[key], r[key])
            self.assertEqual(r["side"] == "mixed-ji", reference["rgba"] == r["rgba"])
        with tempfile.TemporaryDirectory() as tmp:
            invalid = Path(tmp) / "mismatch.jsonl"
            rows[1]["hdr"] = "00" * 32
            invalid.write_text("\n".join(map(json.dumps, [header, *rows])))
            with self.assertRaisesRegex(ValueError, "输入"):
                taa_mixed.verify(invalid)
        edges = [root / f"{name}-edges.jsonl" for name in ("ji", "jk")]
        values = {(key, band, view): (n, mae, motion, trail)
                  for key, band, view, n, mae, motion, trail in taa_edges.compare(edges)}
        self.assertEqual(len(values), 8)
        for band in taa_edges.BANDS:
            a, b = (values[(path.stem, band, "taa")] for path in edges)
            self.assertEqual(b[0], 3339 if band == "moving" else 0)
            self.assertLess(b[1], a[1])
            self.assertLess(b[2], a[2])
        self.assertLess(values[("jk-edges", "moving", "taa")][3],
                        values[("ji-edges", "moving", "taa")][3])

    def test_transform_queue_keeps_inputs_and_work(self):
        prefix = "transform-taa"
        root = EVIDENCE / prefix
        first = transform_queue.verify(root / "ji-cpu.jsonl")
        self.assertEqual(list(first), ["dirty-ji"])
        queues = root / "jj-cpu.jsonl"
        times = transform_queue.verify(queues)
        self.assertEqual(list(times), ["dirty-ji", "dirty-jj"])
        for n in transform_queue.COUNTS:
            self.assertTrue(all(len(side[n]) == 5 for side in times.values()))
        header, *records = map(json.loads, queues.read_text().splitlines())
        self.assertEqual(header["binaries"]["dirty-ji"],
                         json.loads((root / "ji-cpu.jsonl").read_text().splitlines()[0])["binaries"]["dirty-ji"])
        with tempfile.TemporaryDirectory() as tmp:
            invalid = Path(tmp) / "short.jsonl"
            records[3]["samples"][0]["ns"].pop()
            invalid.write_text("\n".join(map(json.dumps, [header, *records])))
            with self.assertRaises(ValueError):
                transform_queue.verify(invalid)
        probe = root / "jj-175-trace.jsonl"
        programs = json.loads(probe.read_text().splitlines()[0])["binaries"]
        self.assertEqual(list(dynamic_pairs.verify(probe)), ["grid-ji", "grid-jj"])
        images = {}
        for n in (100000, 175000, 200000):
            h = self.check_dynamic(f"{prefix}/jj-grid-{n}", list(programs),
                                   1 if n == 100000 else 8, n, images)
            self.assertEqual((h["binaries"], h["default_threads"]), (programs, n == 100000))
            for row in map(json.loads, (EVIDENCE / "shadow-filter" / f"jf-grid-{n}.jsonl").read_text().splitlines()[1:]):
                if "case" in row:
                    self.assertEqual(images[row["case"]], row["png_sha256"])
        before, sample = map(json.loads, (root / "ji-175-before.jsonl").read_text().splitlines())
        self.assertEqual(before["binary"], programs["grid-ji"])
        self.assertEqual(before["plan"], run.plan(["175000d"], 24, 1200))
        self.assertEqual(before["moving"], frame_phases.MOVING)
        frame_phases.validate(sample)
        self.assertEqual(len(sample["frame_us"]), 1200)
        self.assertEqual(sample["upload_bytes"], [175000*96]*2 + [175000*16]*1222)
        for row in map(json.loads, probe.read_text().splitlines()[1:]):
            self.assertEqual(row["png_sha256"], images[dynamic_pairs.KEY])

    def test_transform_queue_mixed_windows(self):
        prefix = "transform-taa"
        root = EVIDENCE / prefix
        programs = json.loads((root / "jj-175-trace.jsonl").read_text().splitlines()[0])["binaries"]
        first = self.check_shadow_windows(f"{prefix}/ji-interleaved-32768", ["grid-ji"],
                                          {"grid-ji": programs["grid-ji"]}, 32768, 5, "coast")
        for scene, n in [("interleaved", 32768), ("interleaved", 24336),
                         ("terraces", 24336), ("coast", 24336)]:
            stem = f"jj-{scene}-{n}"
            pair = root / f"{stem}.jsonl"
            head, *records = map(json.loads, pair.read_text().splitlines())
            self.assertEqual(head["layout"], scene)
            short = self.check_shadow_windows(f"{prefix}/{stem}", list(programs), programs,
                                              n, 5, "coast", surface_all=True)
            if n == 32768:
                self.assertEqual(short[0], first[0])
            work = [r["shadow_work"] for r in records if "round" in r]
            self.assertEqual(len(work), 10)
            for steps in work:
                window_shadows.check_cascades(scene, steps, n, 100)
                self.assertEqual(work[0], steps)
            self.check_shadow_windows(f"{prefix}/{stem}-long", ["grid-jj"],
                                      {"grid-jj": programs["grid-jj"]}, n, 1, "coast", frames=6000)
            replay = root / f"{stem}-long.jsonl"
            differs = {("terraces", 24336): "3 张.*1024-3.*4096-3.*512-3",
                       ("interleaved", 24336): "1 张.*4096-3"}.get((scene, n))
            if differs:
                # 原始回读有单个蓝通道差一级，必须保留严格门禁的失败结论。
                with self.assertRaisesRegex(ValueError, differs):
                    coast_trace.verify_replay(pair, replay)
            else:
                coast_trace.verify_replay(pair, replay)

    def test_shadow_filter_and_temporal_origin_history(self):
        source = EVIDENCE / "shadow-filter/origin.jsonl"
        records = list(map(json.loads, source.read_text().splitlines()))
        self.assertEqual(len({(r["adapter"], r["backend"]) for r in records}), 1)
        for row, (tag, x, z) in zip(records, ((stage, a, b) for stage in ("jg", "jh")
                                             for a, b in ((0, 0), (781, -782))), strict=True):
            self.assertEqual(row["tag"], tag)
            self.assertEqual(row["home"], {"x": x, "z": z})
            frames = row["frames"]
            self.assertEqual([r["frame"] for r in frames], list(range(32)))
            for r in frames:
                self.assertEqual(len(r["hashes"]), 2)
                self.assertEqual(len(r["hdr_sha256"]), 2)
                self.assertTrue(all(len(v) == 64 for v in r["hashes"] + r["hdr_sha256"]))
                self.assertGreaterEqual(r["hdr_peak"], abs(r["hdr_row"][0]-r["hdr_row"][1]))
                self.assertGreaterEqual(r["peak"], abs(r["output"][0]-r["output"][1]))
            for field, name in (("total", "spatial"), ("motion", "motion")):
                self.assertEqual(row[name], max(r[field] for r in frames)/(256*144*3))
                self.assertLess(row[name], 0.05)
            peak = max(r["peak"] for r in frames)
            if tag == "jg" and x:
                self.assertEqual(peak, 28)
                self.assertEqual(frames[-1]["output"], [169, 141])
            else:
                self.assertLessEqual(peak, 16)

    def test_terrace_shadow_filter_diagnostics(self):
        root = EVIDENCE / "shadow-filter"
        for kind in ("depth", "final"):
            stem = f"jf-terraces-{kind}"
            path = root / f"{stem}.jsonl"
            control = root / "jf-terraces-pair.jsonl"
            changes = coast_probe.compare(path, control)
            rows = list(map(json.loads, path.read_text().splitlines()))
            delta = json.loads((root / f"{stem}-hdr.json").read_text())
            self.assertEqual([(n, t) for n, t, _, _ in changes], [(100, 8), (6000, 8)])
            for i, row in enumerate(rows):
                self.assertEqual(row["program"], "grid-jf")
                if kind == "depth":
                    self.assertEqual(row["key"], "1024-3")
                    for k in ("frame", "instances", "casters", "depth"):
                        self.assertEqual(row["planes"][k], rows[0]["planes"][k])
                    self.assertEqual(delta["hashes"][i], row["planes"]["hdr"][1])
                else:
                    self.assertEqual(delta["hashes"][i], row["final_hdr"][2])
            self.assertEqual(delta["hashes"][0] != delta["hashes"][1], bool(delta["pixels"]))
            for x, y, channel, bits, values in delta["pixels"]:
                self.assertTrue(0 <= x < 1280 and 0 <= y < 720)
                self.assertIn(channel, "RGBA")
                self.assertNotEqual(*bits)
                self.assertEqual(values, [struct.unpack("<e", struct.pack("<H", v))[0] for v in bits])

    def test_shadow_filter_trace_keeps_full_replay(self):
        root = EVIDENCE / "shadow-filter"
        trace = root / "jf-coast-tail.jsonl"
        coast_trace.verify_replay(root / "jf-coast-pair.jsonl", trace)
        result = coast_trace.analyze(trace, shadows=True)
        self.assertEqual(list(result), ["grid-jf"])
        self.assertEqual(len(result["grid-jf"]), 6000)
        baseline = json.loads((root / "jf-coast-long.jsonl").read_text().splitlines()[-1])
        probe = json.loads(trace.read_text().splitlines()[-1])
        self.assertEqual(probe["shadow_work"], baseline["shadow_work"])

    def test_shadow_filter_shares_single_model_controls(self):
        root = EVIDENCE / "shadow-filter"
        programs = json.loads((root / "jf-interleaved-pair.jsonl").read_text().splitlines()[0])["binaries"]
        images = {}
        for count in (100000, 175000, 200000):
            header = self.check_dynamic(f"shadow-filter/jf-grid-{count}", list(programs),
                                        1 if count == 100000 else 8, count, images)
            self.assertEqual(header["binaries"], programs)
            self.assertEqual(header["default_threads"], count == 100000)
            _, *samples = map(json.loads, (EVIDENCE / "rigid-packing" /
                                           f"jc-grid-{count}.jsonl").read_text().splitlines())
            for row in samples:
                if "case" in row:
                    self.assertEqual(images[row["case"]], row["png_sha256"])

    def test_balanced_dynamic_pairs_replay_the_previous_two_binaries(self):
        root = EVIDENCE / "shadow-filter"
        ref = EVIDENCE / "rigid-packing/jc-grid-175000.jsonl"
        head, *original = map(json.loads, ref.read_text().splitlines())
        image = next(r["png_sha256"] for r in original if r.get("case") == dynamic_pairs.KEY)
        for mode in ("plain", "trace"):
            path = root / f"je-175-{mode}.jsonl"
            meta, *rows = map(json.loads, path.read_text().splitlines())
            self.assertEqual(meta["binaries"], head["binaries"])
            self.assertEqual(meta["trace"], mode == "trace")
            self.assertTrue(all(r["png_sha256"] == image for r in rows))
            pairs = dynamic_pairs.verify(path)
            self.assertEqual([len(a) for a in pairs.values()], [10, 10])
            with tempfile.TemporaryDirectory() as tmp:
                invalid = Path(tmp) / "order.jsonl"
                rows[0], rows[1] = rows[1], rows[0]
                invalid.write_text("\n".join(map(json.dumps, [meta, *rows])))
                with self.assertRaises(ValueError):
                    dynamic_pairs.verify(invalid)

    def test_default_shadow_filter_keeps_depth_and_material_inputs(self):
        root = EVIDENCE / "shadow-filter"
        old = EVIDENCE / "rigid-packing"
        programs = {}
        for scene in ("interleaved", "terraces", "coast"):
            old_depth = old / f"jc-{scene}-view.jsonl"
            original = json.loads((old / f"jc-{scene}-regions.json").read_text())
            before = f"jd-{scene}-before"
            base = {"grid-jc": original["sha256"]}
            images, _, errors = self.check_shadow_windows(
                f"shadow-filter/{before}", list(base), base, 24336, 5, "coast")
            coast_trace.analyze(root / f"{before}.jsonl", device=True)
            self.assertEqual(images, original["rgba_sha256"])
            for tag in ("je", "jf"):
                stem = f"{tag}-{scene}"
                names = ["grid-jc", "grid-" + tag]
                pair = root / f"{stem}-pair.jsonl"
                header = json.loads(pair.read_text().splitlines()[0])
                self.assertTrue(window_shadows.filter_pair(header))
                self.assertEqual(header["layout"], scene)
                self.assertEqual(list(header["binaries"]), names)
                for name, sha in header["binaries"].items():
                    self.assertEqual(programs.setdefault(name, sha), sha)
                for mode in ("pair", "device"):
                    self.check_shadow_windows(f"shadow-filter/{stem}-{mode}", names,
                                              header["binaries"], 24336, 5, "coast",
                                              surface_all=True, quality_change=True)
                device = root / f"{stem}-device.jsonl"
                cascade_views.compare(pair, device)
                view = root / f"{stem}-view.jsonl"
                cascade_views.verify(pair, [old_depth, view])
                if scene == "interleaved":
                    layers = list(map(json.loads, view.read_text().splitlines()))
                    with tempfile.TemporaryDirectory() as tmp:
                        invalid = Path(tmp) / "bad.jsonl"
                        for row, values in ((layers[0]["layers"], {"open": "0" * 64}),
                                            (layers[1]["planes"], {"frame": [1008, "1" * 64]})):
                            with patch.dict(row, values), self.assertRaises(ValueError):
                                invalid.write_text("\n".join(map(json.dumps, layers)))
                                cascade_views.verify(pair, [old_depth, invalid])
                regions = json.loads((root / f"{stem}-regions.json").read_text())
                control = regions["grid-jc"]["grid-jc"]
                self.assertEqual(control["records"], original["records"])
                self.assertEqual(control["scores"], errors)
                values = shadow_filter.verify(pair, regions)
                if tag == "jf":
                    long_run = f"{stem}-long"
                    self.check_shadow_windows(f"shadow-filter/{long_run}", names[-1:],
                                              {names[-1]: programs[names[-1]]},
                                              24336, 1, "coast", frames=6000)
                    if scene == "terraces":
                        with self.assertRaisesRegex(ValueError, "3 张"):
                            coast_trace.verify_replay(pair, root / f"{long_run}.jsonl")
                        capture = json.loads((root / f"{long_run}.jsonl").read_text().splitlines()[1])
                        short = regions[names[1]][names[1]]["rgba_sha256"]
                        long_images = capture["rgba_sha256"]
                        changed = {k: [digest, long_images[k]] for k, digest in short.items()
                                   if digest != long_images[k]}
                        delta = json.loads((root / "jf-terraces-diff.json").read_text())
                        self.assertEqual(changed, {k: v["hashes"] for k, v in delta.items()})
                        self.assertEqual(set(delta), {"512-3", "1024-3", "4096-3"})
                        for record in delta.values():
                            self.assertEqual(record["pixels"], [[719, 150, "B", 35, 34]])
                    else:
                        coast_trace.verify_replay(pair, root / f"{long_run}.jsonl")
                for ref in names:
                    baseline, current = (values[ref, name] for name in names)
                    if tag == "jf":
                        for metric in ("mae", "motion"):
                            self.assertLessEqual(current[1024, "shadow"][metric],
                                                 0.9 * baseline[1024, "shadow"][metric])
                            self.assertLessEqual(current[1024, "rest"][metric],
                                                 baseline[1024, "rest"][metric])
                    for size in (512, 1024):
                        before, after = (window_shadows.totals(regions[ref][s]["scores"], size)
                                         for s in names)
                        self.assertTrue(all(b < a for a, b in zip(before, after, strict=True)))
                        for metric in ("mae", "motion"):
                            self.assertLess(current[size, "shadow"][metric],
                                            baseline[size, "shadow"][metric])
                row = regions[names[1]][names[1]]["records"]["512-1"]["rest"]
                with patch.dict(row, change=row["change"]+1), self.assertRaises(ValueError):
                    shadow_filter.verify(pair, regions)

    def test_shadow_motion_uses_same_surface_history_and_both_references(self):
        root = EVIDENCE / "shadow-filter"
        reference = None
        for tag in ("je", "jf"):
            path = root / f"{tag}-motion.jsonl"
            head, *rows = map(json.loads, path.read_text().splitlines())
            counts, scores = shadow_motion.summarize(path)
            self.assertEqual(sum(counts), sum(r["visible"] for r in rows[1:]))
            self.assertGreater(counts[0], 0.9 * sum(counts))
            common = (head, [(r["counts"], r["missed"],
                              {k: h for k, h in r["hashes"].items() if k.startswith("before-")})
                             for r in rows])
            if reference is not None:
                self.assertEqual(common, reference)
            reference = common
            for ref in shadow_motion.SIDES:
                for size in shadow_motion.SIZES:
                    for metric in ("mae", "reprojected", "screen", "p99", "peak"):
                        self.assertLess(scores[f"{ref}/after-{size}"][metric],
                                        scores[f"{ref}/before-{size}"][metric])
            with tempfile.TemporaryDirectory() as tmp:
                invalid = Path(tmp) / "bad.jsonl"
                for record, override in ((rows[7], {"frame": 9}),
                                         (rows[8]["hashes"], {"after-0": "0" * 64}),
                                         (rows[9], {"counts": [0, 0, 0, 0]})):
                    with patch.dict(record, override):
                        invalid.write_text("\n".join(map(json.dumps, [head, *rows])))
                        with self.assertRaises(ValueError):
                            shadow_motion.summarize(invalid)

    def test_shadow_region_distributions_restore_global_errors(self):
        root = EVIDENCE / "rigid-packing"
        results = []
        for scene in ("interleaved", "terraces", "coast"):
            before = None
            for tag in ("jb", "jc"):
                stem = f"{tag}-{scene}"
                pair = root / f"{stem}-pair.jsonl"
                record = json.loads((root / f"{stem}-regions.json").read_text())
                values = shadow_regions.verify(pair, record)
                if before:
                    self.assertEqual(before, record["records"])
                before = record["records"]
                for region in shadow_regions.REGIONS:
                    a, b = (values[size, region] for size in (512, 1024))
                    self.assertEqual(a["coverage"], b["coverage"])
                    self.assertLess(b["mae"], a["mae"])
                    self.assertLess(b["motion"], a["motion"])
                sample = record["records"]["1024-1"]["shadow"]
                with patch.dict(sample, change=sample["change"] + 1), self.assertRaises(ValueError):
                    shadow_regions.verify(pair, record)
            results.append(values)
        self.assertEqual(results[0], results[1])
        self.assertGreater(results[2][1024, "shadow"]["mae"], results[0][1024, "shadow"]["mae"])

    def test_rigid_buffer_timings_work_and_depth(self):
        folder = "rigid-packing"
        root = EVIDENCE / folder
        baseline = EVIDENCE / "caster-spans"
        programs = {}

        def check(stem, scene, names, frames=100):
            path = root / f"{stem}.jsonl"
            meta, *rows = map(json.loads, path.read_text().splitlines())
            self.assertEqual(list(meta["binaries"]), names)
            self.assertEqual(meta["layout"], scene)
            for name, sha in meta["binaries"].items():
                self.assertEqual(programs.setdefault(name, sha), sha)
            actual, _, errors = self.check_shadow_windows(
                f"{folder}/{stem}", names, meta["binaries"], 24336, 5 if frames == 100 else 1,
                "coast", frames=frames, surface_all=len(names) > 1)
            control = baseline / f"im-{scene}-pair.jsonl"
            head, *orig = map(json.loads, control.read_text().splitlines())
            reference = next(r for r in orig if "errors" in r)
            self.assertEqual(meta["surface_sha256"], head["surface_sha256"])
            self.assertEqual(actual, reference["rgba_sha256"])
            self.assertEqual(errors, reference["errors"])
            first = next(r for r in orig if "round" in r)
            for row in rows:
                if "round" in row:
                    self.assertEqual(row["device"], first["device"])
                    cascade_views.work(row["shadow_work"], scene, 24336, frames, first["shadow_work"][0])
            return path

        for tag, names in (("ja", ["grid-ja"]), ("jb", ["grid-ja", "grid-jb"]),
                           ("jc", ["grid-jb", "grid-jc"])):
            path = check(tag + "-interleaved-pack", "interleaved", names)
            coast_trace.analyze(path, shadows=True)
            groups = list(rigid_packing.samples(path))
            self.assertEqual(len(groups), len(names) * 5)
            for side, _, frames, records, values in groups:
                self.assertEqual([len(frames), len(records), len(values)], [100] * 3)
                size = 0 if side == "grid-ja" else 24337 * 96
                self.assertTrue(all(r["previous_bytes"] == size for r in records))
                self.assertTrue(all(len(r["tasks"]) == 24 for r in records))

        for scene in ("interleaved", "terraces", "coast"):
            original = baseline / f"im-{scene}-view.jsonl"
            for a, b in (("im", "jb"), ("jb", "jc")):
                stem = f"{b}-{scene}"
                names = ["grid-" + a, "grid-" + b]
                pair = check(stem + "-pair", scene, names)
                device = check(stem + "-device", scene, names)
                cascade_views.compare(pair, device)
                view = root / f"{stem}-view.jsonl"
                cascade_views.verify(pair, [original, view])
                original = view
                if b == "jc":
                    replay = check(stem + "-long", scene, ["grid-jc"], 6000)
                    coast_trace.verify_replay(pair, replay)
        self.assertEqual(len(set(programs.values())), 4)

    def test_rigid_buffer_single_model_controls(self):
        folder = "rigid-packing"
        root = EVIDENCE / folder
        sides = ["grid-im", "grid-jc"]
        images = {}
        for count, (long_pass, missed) in {
            100000: (True, ()),
            175000: (True, ()),
            200000: (True, ()),
        }.items():
            header = self.check_dynamic(f"{folder}/jc-grid-{count}", sides,
                                        1 if count == 100000 else 8, count, images, long_pass, missed)
            self.assertEqual(header["default_threads"], count == 100000)
            for tag, side in zip(("jb", "jc"), sides, strict=True):
                path = root / f"{tag}-interleaved-pair.jsonl"
                versions = json.loads(path.read_text().splitlines()[0])["binaries"]
                self.assertEqual(header["binaries"][side], versions[side])

    def test_shadow_replay_checks_the_same_binary_and_every_phase(self):
        folder = EVIDENCE / "cell-town-rigid"
        small = folder / "coast.jsonl"
        large = folder / "coast-large.jsonl"
        coast_trace.verify_replay(small, folder / "coast-control.jsonl")
        coast_trace.verify_replay(large, folder / "coast-large-long.jsonl")
        with self.assertRaisesRegex(ValueError, "8 张"):
            coast_trace.verify_replay(small, folder / "coast-long.jsonl")
        with self.assertRaisesRegex(ValueError, "配置"):
            coast_trace.verify_replay(small, folder / "coast-large-long.jsonl")
        with self.assertRaisesRegex(ValueError, "程序"):
            coast_trace.verify_replay(EVIDENCE / "coast-motion/tile-coast.jsonl",
                                      folder / "coast-control.jsonl")

    def test_coast_probe_localizes_the_known_long_run_difference(self):
        folder = EVIDENCE / "coast-replay"
        prior = EVIDENCE / "cell-town-packed"
        ref = prior / "coast-large.jsonl"
        first = folder / "first.jsonl"
        threads = folder / "threads.jsonl"
        stages = folder / "stages.jsonl"
        self.assertEqual(coast_probe.compare(first, ref),
                         [(n, 8, [], []) for n in (100, 400, 1000, 2000, 3000)])
        self.assertEqual(coast_probe.compare(threads, ref),
                         [(6000, 1, [], []), (6000, 8, [], ["512-0"])])
        self.assertEqual(coast_probe.compare(stages, ref),
                         [(100, 8, [], []), (6000, 8, [], []), (6000, 1, ["hdr"], ["512-0"])])
        direct = folder / "direct.jsonl"
        normal = folder / "normal.jsonl"
        self.assertEqual(coast_probe.compare(direct, ref), [(100, 8, [], []), (6000, 8, [], [])])
        self.assertEqual(coast_probe.compare(normal, ref),
                         [(100, 8, [], []), (6000, 1, ["hdr"], ["512-0"]), (6000, 8, [], [])])
        old = json.loads((prior / "coast-large-delta.json").read_text())["512-0"]
        rows = list(map(json.loads, stages.read_text().splitlines()))
        self.assertEqual([r["key"] for r in rows], ["512-0"]*3)
        self.assertEqual([r["rgba_sha256"]["512-0"] for r in rows[1:]], old["hashes"])
        self.assertEqual(json.loads(threads.read_text().splitlines()[-1])["rgba_sha256"],
                         rows[-1]["rgba_sha256"])
        delta = json.loads((folder / "hdr-delta.json").read_text())
        self.assertEqual([r["planes"]["hdr"][1] for r in rows[1:]], delta["hashes"])
        self.assertEqual(len(delta["pixels"]), 13)
        self.assertEqual(len({(x, y) for x, y, *_ in delta["pixels"]}), 13)
        for x, y, channel, bits, values in delta["pixels"]:
            self.assertEqual(abs(bits[0] - bits[1]), 1)
            self.assertEqual(tuple(values), struct.unpack("<2e", struct.pack("<2H", *bits)))
        self.assertIn([653, 167, "G", [13388, 13387], [0.2685546875, 0.268310546875]], delta["pixels"])
        other = list(map(json.loads, normal.read_text().splitlines()))
        self.assertEqual([r["key"] for r in other], ["1024-0"]*3)
        self.assertEqual(rows[0]["sha256"], json.loads(direct.read_text().splitlines()[0])["sha256"])
        for a, b in zip(rows, [other[0], other[2], other[1]], strict=True):
            for field in ("sha256", "surface_sha256", "plan", "device", "rgba_sha256"):
                self.assertEqual(a[field], b[field])
            for plane in ("instances", "casters"):
                self.assertEqual(a["planes"][plane], b["planes"][plane])
        second = json.loads((folder / "hdr-normal-delta.json").read_text())
        self.assertEqual([r["planes"]["hdr"][1] for r in other[:2]], second["hashes"])
        self.assertEqual(len(second["pixels"]), 10)
        self.assertEqual(sum(p in delta["pixels"] for p in second["pixels"]), 9)
        self.assertEqual(len({r["rgba_sha256"]["1024-0"] for r in other}), 1)
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "missing.jsonl"
            del rows[1]["planes"]["depth"]
            path.write_text("".join(json.dumps(r) + "\n" for r in rows))
            with self.assertRaisesRegex(ValueError, "不完整"):
                coast_probe.compare(path, ref)

    def test_explicit_direct_light_multiply_add_failed_image_identity(self):
        folder = EVIDENCE / "coast-replay"
        ref = EVIDENCE / "cell-town-packed/coast-large.jsonl"
        source = folder / "fma.jsonl"
        changes = sorted(coast_probe.KEYS - {"512-2"})
        self.assertEqual(coast_probe.compare(source, ref), [(100, t, [], changes) for t in (8, 1)])
        a = json.loads((folder / "stages.jsonl").read_text().splitlines()[0])
        b, serial = map(json.loads, source.read_text().splitlines())
        self.assertNotEqual(a["sha256"], b["sha256"])
        self.assertEqual(a["key"], b["key"])
        self.assertEqual(b["rgba_sha256"], serial["rgba_sha256"])
        for k in ("frame", "instances", "casters", "depth"):
            self.assertEqual(a["planes"][k], b["planes"][k])
        hdr = json.loads((folder / "hdr-fma-delta.json").read_text())
        self.assertEqual(hdr["hashes"], [r["planes"]["hdr"][1] for r in (a, b)])
        self.assertEqual(len(hdr["pixels"]), 67)
        rgba = json.loads((folder / "fma-delta.json").read_text())
        self.assertEqual(sorted(rgba), changes)
        for tag, row in rgba.items():
            self.assertEqual(row["hashes"], [r["rgba_sha256"][tag] for r in (a, b)])
        diffs = [abs(x - y) for row in rgba.values() for _, _, _, x, y in row["pixels"]]
        self.assertEqual(diffs, [1]*24)

    def test_signed_motion_residual(self):
        from PIL import Image

        def at(v):
            return Image.new("RGB", (1, 1), (v, v, v))

        # 两帧误差从 +255 到 -255，单通道差是 510。
        a = window_shadows.residual(at(255), at(0))
        b = window_shadows.residual(at(0), at(255))
        self.assertEqual(sum(window_shadows.error(x, y)[0] for x, y in zip(a, b)), 1530)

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

    def check_dynamic(self, file, names, threads, count, images, long_pass=True, missed=(),
                      long_frames=6000, static_frames=100, short_frames=100):
        rows = iter(map(json.loads, (EVIDENCE / f"{file}.jsonl").read_text().splitlines()))
        header = next(rows)
        self.assertEqual(list(header["binaries"]), names)
        self.assertEqual(len(set(header["binaries"].values())), len(names))
        self.assertEqual(header["threads"], threads)
        target = f"{count}d"
        counts = list(dict.fromkeys([target, *stability.CASES]))
        expected = run.plan(counts[:-1], 24, short_frames) + run.plan(["100000s"], 24, static_frames)
        self.assertEqual(header["plan"], expected)
        self.assertEqual(header["long_plan"], run.plan([target], 24, long_frames))
        devices = set()
        for r in range(1, 7):
            order = names if r % 2 else names[::-1]
            inputs = header["long_plan" if r == 6 else "plan"]
            for side in ([names[-1]] if r == 6 else order):
                process = next(rows)
                self.assertEqual((process["round"], process["side"]), (r, side))
                devices.add(process["device"])
                self.assertIn(f"threads={threads}", process["device"].split())
                if file == "p99-parallel-monitored":
                    intervals = process["cpu_intervals"]
                    self.assertGreaterEqual(len(intervals), 50 if r == 6 else 1)
                    last = 0
                    for at, total, idle, active in intervals:
                        self.assertGreaterEqual(at - last, 1000)
                        self.assertTrue(0 <= idle <= total and 0 < active <= total)
                        last = at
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
                    for field, value in stability.frame_stats(dt, header.get("percentile", 95)).items():
                        self.assertEqual(sample[field], value)
                    if side == names[-1] and key == f"{count}-1":
                        self.assertEqual(sample["passed"], long_pass if r == 6 else r not in missed)
                    if static_frames == 1000 and key == "100000-0":
                        self.assertTrue(sample["passed"])
        self.assertEqual(len(devices), 1)
        self.assertIsNone(next(rows, None))
        return header

    def test_mixed_motion_evidence(self):
        reference = self.check_mixed("motion-mixed", "mixhead")
        self.assertEqual(reference, self.check_mixed("motion-mixed-repeat", "mixhead"))
        self.assertEqual(reference, self.check_mixed("motion-mixed-packed", "mixpacked"))
        self.assertEqual(reference, self.check_mixed("motion-mixed-group", "mixgroup", False))
        self.assertEqual(reference, self.check_mixed("motion-mixed-prime", "mixgroup", False))

    def test_gpu_motion_control(self):
        previous = self.check_mixed("motion-mixed-group", "mixgroup", False)
        current = self.check_mixed("p99-gpu", "mixnew", False, "mixgroup")
        self.assertEqual(previous[1], current[0])
        self.assertEqual(current, self.check_mixed("p99-gpu-repeat", "mixnew", False, "mixgroup"))
        self.assertEqual(current, self.check_mixed("p99-gpu-prime", "mixnew", False, "mixgroup"))
        self.assertEqual(current, self.check_mixed("p99-gpu-series", "mixnew", False, "mixgroup"))

        def binaries(file):
            path = EVIDENCE / f"{file}.jsonl"
            return json.loads(path.read_text().splitlines()[0])["binaries"]

        self.assertEqual(binaries("motion-mixed-group")["mixgroup"], binaries("p99-gpu")["mixgroup"])
        self.assertEqual(binaries("p99-gpu"), binaries("p99-gpu-repeat"))
        self.assertEqual(binaries("p99-gpu"), binaries("p99-gpu-prime"))
        self.assertEqual(binaries("p99-gpu"), binaries("p99-gpu-series"))

    def check_mixed(self, file, candidate, intermediates=True, base="mixBase"):
        path = EVIDENCE / f"{file}.jsonl"
        header, *rows = map(json.loads, path.read_text().splitlines())
        names = [base, "mixstream", "mixbatch", candidate] if intermediates else [base, candidate]
        if file.endswith("-prime"):
            if file == "motion-mixed-prime":
                other = EVIDENCE / "motion-mixed-group.jsonl"
                self.assertEqual(header["binaries"], json.loads(other.read_text().splitlines()[0])["binaries"])
            self.assertEqual((header["prime"], header["clock_interval_ms"]), (base, 10))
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
        rounds = 20 if file == "p99-gpu-series" else 5
        if rounds == 20:
            self.assertEqual(header["rounds"], rounds)
        for r in range(1, rounds + 1):
            for name in (names if r % 2 else reversed(names)):
                row = next(samples)
                devices.add(row["device"])
                self.assertEqual((row["round"], row["side"]), (r, name))
                self.assertEqual(row["shadow_draws"], [3520 if name in ("mixBase", "mixstream") else 12] * 100)
                if file.endswith("-prime"):
                    active = [core for t, core, _ in row["clocks"] if -sum(row["wall_us"]) <= t * 1000 <= 0]
                    self.assertGreater(min(active), 0)
                for field, n in (("wall_us", 100), ("main_ns", 100), ("shadow_ns", 400)):
                    self.assertEqual(len(row[field]), n)
                    self.assertGreater(min(row[field]), 0)
        self.assertIsNone(next(samples, None))
        self.assertEqual(len(devices), 1)
        return ref["rgba_sha256"], final["rgba_sha256"], final["rgb_errors"]

    def test_root_propagation_keeps_dynamic_grids_and_workload(self):
        self.check_town_grids("cell-town-batches", ["grid-prior", "grid-keep"])

    def test_sky_target_keeps_grids_and_coast_motion(self):
        folder = "cell-town-sky-target"
        versions = ["grid-keep", "grid-sky"]
        binaries = self.check_town_grids(folder, versions)
        earlier = EVIDENCE / "cell-town-batches/grid-100000.jsonl"
        self.assertEqual(binaries["grid-keep"], json.loads(earlier.read_text().splitlines()[0])["binaries"]["grid-keep"])
        shots = self.check_shadow_windows(f"{folder}/coast", versions, binaries, 20736, 5, "coast", surface_all=True)
        for tag, side in (("long", "grid-sky"), ("control", "grid-keep")):
            long = self.check_shadow_windows(f"{folder}/coast-{tag}", [side], {side: binaries[side]},
                                             20736, 1, "coast", frames=6000)
            self.assertEqual(shots, long)
        rows = map(json.loads, (EVIDENCE / folder / "coast.jsonl").read_text().splitlines())
        trials = [r for r in rows if "frame_us" in r and r["side"] == "grid-sky"]
        self.assertEqual([r["passed"] for r in trials], [False, True, True, True, True])
        sample = json.loads((EVIDENCE / folder / "coast-long.jsonl").read_text().splitlines()[-1])
        self.assertEqual((sample["passed"], sample["p99_us"], sample["late"]), (False, 16798, 62))
        control = json.loads((EVIDENCE / folder / "coast-control.jsonl").read_text().splitlines()[-1])
        self.assertEqual((control["passed"], control["p99_us"], control["late"]), (True, 16412, 55))

    def test_rigid_groups_keep_dynamic_motion_and_project_surfaces(self):
        folder = "cell-town-rigid"
        versions = ["grid-sky", "grid-sh"]
        binaries = self.check_town_grids(folder, versions)
        earlier = EVIDENCE / "cell-town-sky-target/grid-100000.jsonl"
        self.assertEqual(binaries["grid-sky"], json.loads(earlier.read_text().splitlines()[0])["binaries"]["grid-sky"])
        for tag, count in (("coast", 20736), ("coast-large", 24336)):
            shots = self.check_shadow_windows(f"{folder}/{tag}", versions, binaries, count, 5, "coast",
                                              surface_all=True)
            profile = tag.replace("coast", "profile")
            self.assertEqual(shots, self.check_shadow_windows(f"{folder}/{profile}", versions, binaries,
                                                              count, 5, "coast", surface_all=True))
            samples = coast_trace.analyze(EVIDENCE / folder / (profile + ".jsonl"))
            self.assertEqual([sum(t*60 > 1_000_000 for t, _ in samples[v]) for v in versions],
                             [2, 27] if count == 20736 else [48, 30])
            long_run = self.check_shadow_windows(f"{folder}/{tag}-long", ["grid-sh"],
                                                 {"grid-sh": binaries["grid-sh"]}, count, 1, "coast", frames=6000)
            if count == 20736:
                # 中间版本的长测未通过逐字节比较。保留失败样本和完整差异清单，不给后续版本设容差。
                delta = json.loads((EVIDENCE / folder / "coast-delta.json").read_text())
                changes = {k: [v, long_run[0][k]] for k, v in shots[0].items() if v != long_run[0][k]}
                self.assertEqual(changes, {k: v["hashes"] for k, v in delta.items()})
                self.assertEqual(len(changes), 8)
                self.assertEqual([x-y for v in delta.values() for _, _, _, x, y in v["pixels"]], [1]*11)
                control = self.check_shadow_windows(f"{folder}/coast-control", ["grid-sky"],
                                                    {"grid-sky": binaries["grid-sky"]}, count, 1, "coast", frames=6000)
                self.assertEqual(shots, control)
            else:
                self.assertEqual(shots, long_run)

    def test_mixed_transform_refresh_matches_both_prior_programs(self):
        folder = "coast-motion"
        old = EVIDENCE / "cell-town-rigid/coast.jsonl"
        previous = json.loads(old.read_text().splitlines()[0])["binaries"]
        head = json.loads((EVIDENCE / folder / "mr-coast.jsonl").read_text().splitlines()[0])
        versions = ["grid-sky", "grid-sh", "grid-mr"]
        binaries = head["binaries"]
        self.assertEqual(list(binaries), versions)
        self.assertEqual(len(set(binaries.values())), 3)
        self.assertEqual({v: binaries[v] for v in versions[:2]}, previous)
        for tag, count in (("", 20736), ("-large", 24336)):
            shots = self.check_shadow_windows(f"{folder}/mr-coast{tag}", versions, binaries, count,
                                              5, "coast", surface_all=True)
            profile = f"{folder}/mr-profile{tag}"
            self.assertEqual(shots, self.check_shadow_windows(profile, versions[1:],
                {v: binaries[v] for v in versions[1:]}, count, 5, "coast", surface_all=True))
            samples = coast_trace.analyze(EVIDENCE / (profile + ".jsonl"))
            self.assertEqual([sum(t*60 > 1_000_000 for t, _ in samples[v]) for v in versions[1:]],
                             [25, 32] if count == 20736 else [29, 25])
            # 未采用的经度带排序实验也保留原始帧时，不把测量波动当成稳定改善。
            trial = f"{folder}/tile-coast{tag}"
            meta = json.loads((EVIDENCE / (trial + ".jsonl")).read_text().splitlines()[0])
            self.assertEqual(meta["binaries"]["grid-mr"], binaries["grid-mr"])
            self.assertEqual(shots, self.check_shadow_windows(trial, ["grid-mr", "grid-tile"],
                                                              meta["binaries"], count, 5, "coast", surface_all=True))

    def test_packed_rigid_motion_keeps_inputs_uploads_and_checks_long_runs(self):
        folder = "cell-town-packed"
        root = EVIDENCE / folder
        binaries = self.check_town_grids(folder, ["grid-sky", "grid-mx"])

        def header(path):
            return json.loads(path.read_text().splitlines()[0])["binaries"]

        prior = header(EVIDENCE / "cell-town-rigid/grid-100000.jsonl")
        self.assertEqual(binaries["grid-sky"], prior["grid-sky"])
        versions = ["grid-mr", "grid-mx"]
        for suffix, count in (("", 20736), ("-large", 24336)):
            tag = "coast" + suffix
            previous = EVIDENCE / "coast-motion" / f"mr-{tag}.jsonl"
            control = header(previous)["grid-mr"]
            pair = {"grid-mr": control, "grid-mx": binaries["grid-mx"]}
            short = root / (tag + ".jsonl")
            shots = self.check_shadow_windows(f"{folder}/{tag}", versions, pair, count, 5,
                                              "coast", surface_all=True)
            baseline = next(t for t in map(json.loads, previous.read_text().splitlines())
                            if t.get("side") == "grid-mr" and "errors" in t)
            self.assertEqual(shots[1:], (baseline["rgba_sha256"], baseline["errors"]))
            profile = "profile" + suffix
            self.assertEqual(shots, self.check_shadow_windows(f"{folder}/{profile}", versions, pair,
                                                              count, 5, "coast", surface_all=True))
            samples = coast_trace.analyze(root / (profile + ".jsonl"))
            self.assertEqual([sum(t*60 > 1_000_000 for t, _ in samples[v]) for v in versions],
                             [20, 5] if count == 20736 else [43, 36])

            def check_long(label, side):
                return self.check_shadow_windows(f"{folder}/{tag}-{label}", [side], {side: pair[side]},
                                                 count, 1, "coast", frames=6000)

            long_run = check_long("long", "grid-mx")
            path = root / (tag + "-long.jsonl")
            if count == 20736:
                self.assertEqual(coast_trace.verify_replay(short, path), [9, 16, 19, 18, 24, 24])
                self.assertEqual(shots, long_run)
                continue
            # 两次长测都必须判失败。对照程序同条件通过，不能引入单通道容差。
            control_run = check_long("reference", "grid-mr")
            coast_trace.verify_replay(short, root / f"{tag}-reference.jsonl")
            self.assertEqual(shots, control_run)
            self.assertEqual(long_run, check_long("repeat", "grid-mx"))
            for failed in (path, root / f"{tag}-repeat.jsonl"):
                with self.assertRaisesRegex(ValueError, "1 张.*512-0"):
                    coast_trace.verify_replay(short, failed)
            delta = json.loads((root / "coast-large-delta.json").read_text())
            changes = {k: [v, long_run[0][k]] for k, v in shots[0].items() if v != long_run[0][k]}
            self.assertEqual(changes, {k: v["hashes"] for k, v in delta.items()})
            self.assertEqual(set(changes), {"512-0"})
            self.assertEqual(delta["512-0"]["pixels"], [[653, 167, "G", 142, 141]])

    def check_town_grids(self, folder, versions):
        images = {}
        binaries = None
        for count in (100000, 175000, 200000):
            threads = 1 if count == 100000 else 8
            header = self.check_dynamic(f"{folder}/grid-{count}", versions, threads,
                                        count, images)
            self.assertEqual(header["default_threads"], threads == 1)
            binaries = binaries or header["binaries"]
            self.assertEqual(header["binaries"], binaries)
        return binaries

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
