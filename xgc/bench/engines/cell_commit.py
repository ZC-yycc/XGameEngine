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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--program", type=Path)
    parser.add_argument("--map", type=Path)
    args = parser.parse_args()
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
