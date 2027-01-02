"""分区返程的宿主分项。压力、短折返、完整节拍路线和独立读回分别验算。"""
import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
from statistics import median

import cell_history as history
from cell_commit import stages
from cell_route import compare


def breakdown(row):
    _, worst, phases = stages(row)
    assert len(row["host"]) == len(row["events"])
    for event, parts, internal in zip(row["events"], row["host"], row["commits"], strict=True):
        assert len(parts) == 4 and min(parts) >= 0
        assert sum(parts) + sum(internal.values()) <= event[5]
    values = []
    for event, parts in zip(row["events"][1:], row["host"][1:], strict=True):
        step = event[0]
        capture, overlay, align, activate = [v / 1e3 for v in parts]
        host = phases[step]["host_ns"] / 1e3
        values.append(dict(step=step, capture=capture, overlay=overlay, align=align,
                           activate=activate, host=host, commit=event[5] / 1e3, frame=row["frames"][step] / 1e3))
    return values, worst


def check_short(row, sizes, source, history_id, *, activation=False):
    assert not row["images"] and row["source"] == source and row["peak_sample_bytes"] > 0
    history.check_history(row, sizes, 10000, returning=True)
    assert history.identity(row)[1:] == history_id
    result = history.paced(row, 513)
    values, _ = breakdown(row)
    assert [v["step"] for v in values] == [64, 192, 321, 449]
    costs = activation_cost(row) if activation else {}
    return dict(**values[2], **costs, max_commit=result["commit99"], over=result["over"],
                before_commit=row["events"][3][4] / 1e3, frame99=result["frame99"],
                late=result["late"], missed=len(result["misses"]), peak=result["peak_mib"],
                decode=row["stream"]["decode_ns"] / 1e6)


def diagnostics(activation):
    if activation:
        return [("cpu", 0), ("cpu", 10000), ("return", 10000),
                ("return", 10000), ("cpu", 10000), ("cpu", 0)]
    return [("cpu", 10000), ("return", 0), ("return", 10000), ("return", 10000)]


def activation_cost(row):
    rows, _ = breakdown(row)
    return dict(activate50=median(r["activate"] for r in rows),
                activate99=max(r["activate"] for r in rows),
                unload50=median(v["unload_ns"] for v in row["commits"][1:]) / 1e3,
                unload99=max(v["unload_ns"] for v in row["commits"][1:]) / 1e3,
                decode_ms=row["stream"]["decode_ns"] / 1e6)


def capture_extra(path, root, program, *, sweep, activation=False):
    """诊断按固定序列运行，独立画面程序采两次 GPU 回读。"""
    digest = sha256(program.read_bytes()).hexdigest()
    index = (root / "fixture.json").read_bytes()
    trials = [("return-images", n) for n in (0, 10000)] if sweep else diagnostics(activation)
    with path.open("x", encoding="utf8") as out:
        if sweep:
            print(json.dumps(dict(binary=digest, index_sha256=sha256(index).hexdigest())), file=out)
        for mode, edits in trials:
            row = history.run(program, root, mode, str(edits))
            assert sha256(program.read_bytes()).hexdigest() == digest
            assert (root / "fixture.json").read_bytes() == index
            print(json.dumps(row, separators=(",", ":")), file=out, flush=True)


def check_images(row, anchor):
    assert not row["starts"] and row["images"]
    samples = [0, *range(188, 197), *range(316, 325), 512]
    for image, step in zip(row["images"], samples, strict=True):
        assert image[0] == step and image[1:3] == [3, 12] and len(image[3]) == 64
    assert row["images"][0] == anchor
    hashes = {frame: digest for frame, _, _, digest in row["images"]}
    assert all(digest == hashes[512 - frame] for frame, digest in hashes.items())
    assert len(set(hashes.values())) > 1
    return hashes


def capture_motion(directory, root, program, name):
    import subprocess
    digest = sha256(program.read_bytes()).hexdigest()
    process = subprocess.run([program, root, "motion"], capture_output=True, timeout=180, check=True)
    row = json.loads(process.stdout)
    assert digest == sha256(program.read_bytes()).hexdigest()
    with (directory / f"motion-{name}.json").open("x", encoding="utf8") as out:
        print(json.dumps(dict(binary=digest, **row), separators=(",", ":")), file=out)


def verify_motion(directory, header, source):
    import cell_motion
    outputs = []
    scores = []
    for variant, name in enumerate(("before", "after")):
        row = json.loads((directory / f"motion-{name}.json").read_text(encoding="utf8"))
        assert row["binary"] == header["binaries"][variant] and row["source"] == source
        assert len(row["runs"]) == 8 and row["gpu"] and row["backend"]
        for i, run in enumerate(row["runs"]):
            axis, wet = i // 2 % 2 * 2, bool(i % 2)
            origin = [(782, -781), (783, -777)][i // 4]
            score = cell_motion.sequence(run, origin, axis, wet)
            if variant == 1:
                scores.append(score)
            if wet:
                dry = row["runs"][i - 1]["frames"]
                assert all(a["hashes"][0] != b["hashes"][0]
                           for a, b in zip(dry, run["frames"], strict=True))
        outputs.append(row)
    before, after = outputs
    assert all(before[k] == after[k] for k in ("rain", "backend", "gpu"))
    for a, b in zip(before["runs"], after["runs"], strict=True):
        assert a["frames"] == b["frames"]
    return scores


def trip_summary(row):
    """三次同路往返只用于定位尖峰，配对分析仍以独立进程为单位。"""
    _, _, phases = stages(row)
    assert len(row["frames"]) == 9985 and len(phases) == 78
    results = []
    for start in range(0, 9984, 3328):
        events = [v for step, v in phases.items() if start < step <= start + 3328]
        assert len(events) == 26
        over = [v for v in events if v["commit_ns"] > 1_000_000]
        results.append(dict(over=len(over), maximum=max(v["commit_ns"] for v in events) / 1000,
                            unload=sum(v["unload_ns"] for v in over) / 1000,
                            append=sum(v["append_ns"] for v in over) / 1000))
    return results


def over_budget(row):
    """只累计同一笔超预算提交的耗时，保留宿主未细分的余量。"""
    steps = []
    times = Counter()
    for event, internal, host in zip(row["events"][1:], row["commits"][1:], row["host"][1:], strict=True):
        if event[5] <= 1_000_000:
            continue
        steps.append(event[0])
        times.update(internal)
        times.update(dict(zip(("capture_ns", "overlay_ns", "align_ns", "activate_ns"), host, strict=True)))
        times["remaining_ns"] += event[5] - sum(internal.values()) - sum(host)
    return steps, times


def paced_series(directory, header, ids, source):
    trials = []
    starts = set()
    for i in range(5):
        path = directory / ("drive.jsonl" if i == 0 else f"drive-{i + 1}.jsonl")
        with path.open(encoding="utf8") as raw:
            assert json.loads(next(raw)) == dict(header, mode="drive")
            row, = map(json.loads, raw)
        assert (row["pair"], row["edits"], row["variant"]) == (0, 10000, 1)
        assert row["source"] == source and history.identity(row) == ids[10000]
        assert not row["images"] and row["peak_sample_bytes"] > 0
        history.check_history(row, {(x, z): n for x, z, n in header["cells"]}, 10000)
        starts.add(tuple(row["starts"]))
        summary = history.paced(row)
        values, worst = breakdown(row)
        steps, times = over_budget(row)
        assert len(steps) == summary["over"]
        trials.append(dict(**summary, step=worst, trips=trip_summary(row), **activation_cost(row),
                           over_steps=steps, over_ns=times,
                           activation448=next(p["activate"] for p in values if p["step"] == 448)))
    assert len(starts) == len(trials)
    return trials


def verify(directory, *, activation=False, trials=None, motion=None):
    old = directory.parent / "cell-history"
    groups = history.verify(directory, old / "baseline.jsonl")
    with (old / "departures" / "forward.jsonl").open(encoding="utf8") as data:
        previous = json.loads(next(data))
        sample = next(r for r in map(json.loads, data) if r["edits"] == 10000)
    source = sample["source"]
    history_id = history.identity(sample)[1:]
    with (directory / "forward.jsonl").open(encoding="utf8") as data:
        header = json.loads(next(data))
        header.pop("mode")
    assert header["cells"] == previous["cells"] and header["index_sha256"] == previous["index_sha256"]
    sizes = {(x, z): size for x, z, size in header["cells"]}
    ids = {}
    retests = [n for n in history.RETEST if n in groups]
    for name in ("forward", "reverse", "images", "reference", "drive", *retests):
        with (directory / f"{name}.jsonl").open(encoding="utf8") as data:
            assert json.loads(next(data)) == dict(header, mode=name)
            for row in map(json.loads, data):
                breakdown(row)
                if name == "images":
                    ids[row["edits"]] = history.identity(row)
                if name in ("forward", "reverse", *retests):
                    key = name if name in retests else row["edits"]
                    slot = row["pair"] + (5 if name == "reverse" else 0)
                    groups[key][row["variant"]][slot].update(activation_cost(row))
    with (directory / "baseline.jsonl").open(encoding="utf8") as data:
        for item, (mode, edits) in zip(data, diagnostics(activation), strict=True):
            row = json.loads(item)
            history.check_history(row, sizes, edits, returning=mode == "return")
            assert row["source"] == source and not row["images"]
            assert history.identity(row) == ids[edits]
            if mode == "return":
                history.paced(row, 513)
            else:
                assert not row["starts"]
            breakdown(row)
    pairs = [[], []]
    starts = set()
    world = None
    for mode in ("return", "return-reverse"):
        with (directory / f"{mode}.jsonl").open(encoding="utf8") as data:
            assert json.loads(next(data)) == dict(header, mode=mode)
            for item, (pair, count, variant) in zip(data, history.plan(mode), strict=True):
                row = json.loads(item)
                assert (row["pair"], row["edits"], row["variant"]) == (pair, count, variant)
                if world is None:
                    world = row["world"]
                assert row["world"] == world
                starts.add(tuple(row["starts"]))
                pairs[variant].append(check_short(row, sizes, source, history_id, activation=activation))
    assert len(starts) == 20 and world == sample["world"]
    with (directory / "images.jsonl").open(encoding="utf8") as data:
        next(data)
        images = json.loads(next(data))["images"]
    with (old / "departures" / "images.jsonl").open(encoding="utf8") as data:
        next(data)
        assert images == json.loads(next(data))["images"]
    expected = None
    files = ("sweep-before", "sweep") if activation else ("sweep",)
    for i, name in enumerate(files):
        with (directory / f"{name}.jsonl").open(encoding="utf8") as data:
            meta = json.loads(next(data))
            assert len(meta["binary"]) == 64 and meta["index_sha256"] == header["index_sha256"]
            if activation:
                assert meta["binary"] == header["binaries"][i]
            for row, count in zip(map(json.loads, data), (0, 10000), strict=True):
                history.check_history(row, sizes, count, returning=True)
                assert row["source"] == source and history.identity(row) == ids[count]
                breakdown(row)
                hashes = check_images(row, images[0])
                expected = expected or hashes
                assert hashes == expected
    if activation:
        scores = verify_motion(directory, header, source)
        if motion is not None:
            motion.extend(scores)
        series = paced_series(directory, header, ids, source)
        if trials is not None:
            trials.extend(series)
    return groups, pairs


def report(directory, *, activation=False):
    trials = []
    motion = []
    groups, pairs = verify(directory, activation=activation, trials=trials, motion=motion)
    for i, score in enumerate(motion):
        print("常驻与流送", i + 1, "雨湿" if i % 2 else "默认", "最差帧空间均差、运动残差、峰值", *score)
    for i, trial in enumerate(trials):
        print("长线", i + 1, trial)
    if trials:
        steps = [step for t in trials for step in t["over_steps"]]
        totals = sum((t["over_ns"] for t in trials), Counter())
        print("超预算提交次数、不同步号、合计纳秒", len(steps), len(set(steps)), totals.total())
        for key, cost in totals.most_common():
            print(key, cost, round(100 * cost / totals.total(), 2))
    for key in pairs[0][0]:
        values = [(a[key], b[key]) for a, b in zip(*pairs, strict=True)]
        print("返程", key, *[list(col) for col in zip(*values)],
              [round(v, 2) for v in compare(values)] if min(t[0] for t in values) else "")
    for name, count in history.RETEST.items():
        if name not in groups:
            continue
        groups[name + "-all"] = [a + b for a, b in zip(groups[count], groups[name], strict=True)]
    for count, (before, after) in groups.items():
        for key in ("commit50", "commit99", "frame99", "steady99", "route_ms", "ready_ms",
                    "crossing_ms", "boundary_ms", "peak_mib", "activate50", "activate99",
                    "unload50", "unload99", "decode_ms"):
            values = [(a[key], b[key]) for a, b in zip(before, after, strict=True)]
            print(count, key, *(round(median(c), 3) for c in zip(*values)),
                  [round(v, 2) for v in compare(values)] if min(a for a, _ in values) else "")
    for name in ("reference", "drive"):
        with (directory / f"{name}.jsonl").open(encoding="utf8") as data:
            next(data)
            row = json.loads(next(data))
        values, worst = breakdown(row)
        print(name, history.paced(row))
        if activation:
            print(name, "每趟超预算数、提交峰值、超预算事件的卸载与装入累计（微秒）", trip_summary(row))
        for v in values:
            if v["step"] in (448, 3137, 6465, 9793, worst):
                print(name, v)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--before", type=Path, metavar="PROGRAM")
    group.add_argument("--confirm", nargs=2, type=Path, metavar=("OLD", "NEW"))
    group.add_argument("--sweep", type=Path, metavar="PROGRAM")
    group.add_argument("--sweep-before", type=Path, metavar="PROGRAM")
    parser.add_argument("--activation", action="store_true", help="按根位姿试验的固定序列采样和核对双程序折返")
    parser.add_argument("--root", type=Path)
    args = parser.parse_args()
    if args.sweep_before and not args.activation:
        parser.error("双程序折返需指定 --activation")
    if args.confirm:
        if not args.activation or not args.root:
            parser.error("复核四轮长线需要 --activation 和 --root")
        for i in range(2, 6):
            history.capture(args.directory / f"drive-{i}.jsonl", args.root, args.confirm, "drive")
    elif args.sweep or args.sweep_before or args.before:
        if not args.root:
            parser.error("采集需要原生目录 --root")
        output = "sweep.jsonl" if args.sweep else "baseline.jsonl"
        if args.sweep_before:
            output = "sweep-before.jsonl"
        capture_extra(args.directory / output, args.root, args.sweep or args.sweep_before or args.before,
                      sweep=not args.before, activation=args.activation)
        if args.activation and not args.before:
            capture_motion(args.directory, args.root, args.sweep or args.sweep_before,
                           "before" if args.sweep_before else "after")
    else:
        report(args.directory, activation=args.activation)
