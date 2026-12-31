"""分区提交分项。所有时间来自同一固定步，超期和超预算分别判定。"""
import argparse
import json
from pathlib import Path
from statistics import median

from cell_route import compare, drive, stats, verify, verify_drive

FIELDS = ("validate_ns", "rebase_ns", "unload_ns", "append_ns", "physics_ns")


def stages(row):
    events = row["events"]
    assert len(row["polls"]) == len(row["frames"])
    boundaries = {e[0] for e in events}
    polls = []
    for i, (poll, step) in enumerate(zip(row["polls"], row["frames"], strict=True)):
        assert 0 <= poll <= step
        if i in boundaries:
            assert poll == 0
        else:
            polls.append(poll)
    phases = {}
    for event, stage in zip(events, row["commits"], strict=True):
        assert set(stage) == set(FIELDS) and min(stage.values()) >= 0
        host = event[5] - sum(stage.values())
        assert host >= 0
        if event[0]:
            phases[event[0]] = dict(**stage, host_ns=host, commit_ns=event[5])
    assert all(sum(r[k] for r in phases.values()) > 0 for k in FIELDS)
    worst = max(phases, key=lambda i: phases[i]["commit_ns"])
    values = {k: stats([r[k] for r in phases.values()]) for k in phases[worst]}
    values["poll_ns"] = stats(polls)
    return values, worst, phases


def inspect_drive(path, baseline):
    summary = verify_drive(path, baseline)
    row = json.loads(path.read_text(encoding="utf8"))
    values, worst, phases = stages(row)
    assert len(phases) == 78 and summary["commit_us"] == values["commit_ns"]
    print(path.name, summary, flush=True)
    print("P50/P99/max (us)", values, flush=True)
    for i in sorted({worst, 7233} | {i for i, p in phases.items() if p["commit_ns"] > 1_000_000}):
        print(i, "ns", phases[i], flush=True)
    return row["binary"], summary


def pairs(path):
    verify(path)
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    assert len(rows) == 22
    for mode, section in (("cpu", rows[:10]), ("paced", rows[12:])):
        groups = [[], []]
        for row in section:
            values, _, _ = stages(row)
            groups[row["variant"]].append(values)
        for key in groups[0][0]:
            times = [(a[key][1], b[key][1]) for a, b in zip(*groups, strict=True)]
            delta = compare(times) if min(a for a, _ in times) else []
            print(mode, key, "us", *map(median, zip(*times)), [round(x, 2) for x in delta])
    return head["binaries"]


def series(pair_path, paths):
    """按次复核，不允许用同一个进程的结果填充多轮。"""
    verify(pair_path)
    head = json.loads(pair_path.read_text(encoding="utf8").splitlines()[0])
    assert len(paths) == 5
    seen = set()
    results = []
    for path in paths:
        row = json.loads(path.read_text(encoding="utf8"))
        assert row["binary"] == head["binaries"][1]
        starts = tuple(row["starts"])
        assert starts not in seen
        seen.add(starts)
        summary = verify_drive(path, pair_path)
        phases, worst, events = stages(row)
        assert len(events) == 78 and phases["commit_ns"] == summary["commit_us"]
        misses = []
        for i, (start, step) in enumerate(zip(starts, row["frames"], strict=True)):
            if (start + step) * 60 > (i + 1) * 10**9:
                misses.append((i, round((start - i * 1e9 / 60) / 1000, 2), step / 1000))
        assert len(misses) == summary["deadline_misses"]
        results.append(dict(**summary, worst=worst, stages_ns=events[worst],
                            step7233_ns=events[7233]["commit_ns"], misses=misses,
                            over_steps=[i for i, e in events.items() if e["commit_ns"] > 1_000_000],
                            peak_bytes=row["peak_sample_bytes"], ready_ns=row["stream"]["max_ready_ns"],
                            poll_us=phases["poll_ns"]))
    return results


def confirmation(pair_path, paths):
    """四组独立重测，依次反转先跑的一端，保留每一个进程的整条路线。"""
    verify(pair_path)
    head, *original = map(json.loads, pair_path.read_text(encoding="utf8").splitlines())
    assert len(paths) == 4
    samples = {}
    seen = {tuple(r["frames"]) for r in original[:10]}

    def measure(key, a, b):
        samples.setdefault(key, []).append((a, b))

    for i, path in enumerate(paths):
        groups, paced = verify(path)
        assert not paced
        meta, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
        expected = head["binaries"][::-1] if i % 2 else head["binaries"]
        assert meta == {**head, "binaries": expected}
        assert rows[10]["images"] == original[10]["images"]
        assert rows[0]["world"] == original[0]["world"] and rows[0]["source"] == original[0]["source"]
        for trial in range(5):
            pair = rows[2 * trial:2 * trial + 2]
            if (i + trial) % 2:
                pair.reverse()
            for variant, row in enumerate(pair):
                assert meta["binaries"][row["variant"]] == head["binaries"][variant]
                frames = tuple(row["frames"])
                assert frames not in seen
                seen.add(frames)
            a, b = [stages(r)[0] for r in pair]
            for phase in a:
                if phase != "poll_ns":
                    measure(phase.removesuffix("_ns") + "_p50_us", a[phase][0], b[phase][0])
            old, new = [groups[r["variant"]][trial] for r in pair]
            for key in ("commit", "boundary", "steady", "frame", "route_ms", "peak"):
                measure(key, old[key], new[key])
    return samples


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--program", type=Path)
    parser.add_argument("--map", type=Path)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--series", type=Path, nargs=5, metavar="DRIVE")
    group.add_argument("--confirm", type=Path, nargs=4, metavar="PAIRS")
    args = parser.parse_args()
    if (args.series or args.confirm) and (args.baseline or args.map or args.program):
        parser.error("多轮复核只读取配对和指定的记录文件")
    if args.confirm:
        for key, values in confirmation(args.path, args.confirm).items():
            print(key, *map(median, zip(*values)), [round(x, 2) for x in compare(values)])
        return
    if args.series:
        for path, result in zip(args.series, series(args.path, args.series), strict=True):
            print(path.name, result)
        return
    if args.program:
        if not args.map or not args.baseline:
            parser.error("采集需要 --map 和 --baseline")
        drive(args.path, args.map, args.program)
    if args.baseline:
        inspect_drive(args.path, args.baseline)
    else:
        pairs(args.path)


if __name__ == "__main__":
    main()
