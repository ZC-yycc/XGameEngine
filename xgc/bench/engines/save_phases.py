"""在同一条分区往返路线上分开测量模拟步、写入过程与可读时间。"""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
from statistics import median
import subprocess

from surface_report import compare

DISK = ("validate", "encode", "path", "prepare", "create", "write", "sync", "close", "replace")
STAGES = ("snapshot", "queue", "root", *DISK)
MODES = ("modified", "paced")


def run(exe, mode):
    result = subprocess.run([exe, "--ignored", "--exact", f"persistence::profile_{mode}_journey",
                             "--nocapture", "--test-threads=1"], capture_output=True)
    if result.returncode or b"1 passed" not in result.stdout:
        raise RuntimeError((result.stdout + result.stderr).decode("utf8", errors="replace"))
    trial, = re.findall(rb"save_phases=(\{.+\})", result.stdout)
    rows, = re.findall(rb"journey_ns=(\[\[.*?\]\])", result.stdout)
    return dict(json.loads(trial), rows=json.loads(rows))


def order(n):
    for mode in MODES:
        for i in range(5):
            for program in (range(n) if i % 2 == 0 else reversed(range(n))):
                yield mode, i, program


def capture(executables):
    def hashes():
        return [sha256(p.read_bytes()).hexdigest() for p in executables]

    binaries = hashes()
    if len(set(binaries)) != len(binaries) or len(binaries) not in (1, 2):
        raise ValueError("需要一份基线或两份不同的测试程序")
    trials = []
    for mode, i, program in order(len(binaries)):
        trial = run(executables[program].resolve(), mode)
        trials.append(dict(mode=mode, pair=i, program=program, **trial))
        print(mode, i, program, flush=True)
    assert binaries == hashes()
    return {"binaries": binaries, "trials": trials}


def trial_stats(trial):
    frames = trial["stages"]
    starts = trial["starts"]
    assert len(frames) == len(trial["rows"]) == len(trial["slots"]) == 100
    assert len(set(trial["slots"])) == 100
    assert all(len(bytes.fromhex(h)) == 32 for h in trial["slots"])
    assert len(starts) == (200 if trial["mode"] == "paced" else 0)
    if starts:
        assert all(a < b for a, b in zip(starts, starts[1:]))
        assert starts[-1] >= 199 * 10**9 // 60
    records = []
    for i, ((frame, done, t), (ready, revisit, load, size)) in enumerate(
            zip(frames, trial["rows"], strict=True)):
        write = t["write"]
        assert write["replaced"] and write["bytes"] == size and size > 0
        assert min(frame, revisit, load) > 0 and frame <= done == ready
        times = {k: (write if k in DISK else t)[k + "_ns"] for k in STAGES}
        assert all(type(v) is int and v >= 0 for v in times.values())
        assert sum(times.values()) <= t["total_ns"] <= done
        if starts:
            assert starts[2 * i] + done <= starts[2 * i + 1]
            if i < 99:
                assert starts[2 * i + 1] + revisit + load <= starts[2 * i + 2]
        records.append(dict(**times, frame=frame, ready=done, revisit=revisit, load=load,
                            other=done - sum(times.values())))
    worst = max(records, key=lambda r: r["ready"])
    stats = {}
    for key in records[0]:
        values = sorted(r[key] for r in records)
        stats[key] = [median(values) / 1000, values[98] / 1000, values[99] / 1000]
    misses = {}
    for key in ("frame", "ready"):
        misses[key] = [i + 1 for i, row in enumerate(records)
                       if 60 * (row[key] + (starts[2 * i] if starts else 0))
                       > (2 * i + 1 if starts else 1) * 10**9]
    return stats, worst, misses


def verify(data):
    binaries = data["binaries"]
    assert len(set(binaries)) == len(binaries) in (1, 2)
    assert all(len(bytes.fromhex(h)) == 32 for h in binaries)
    seen = set()
    groups = {mode: [[] for _ in binaries] for mode in MODES}
    control = data["trials"][0]
    for expected, trial in zip(order(len(binaries)), data["trials"], strict=True):
        assert (trial["mode"], trial["pair"], trial["program"]) == expected
        assert trial["slots"] == control["slots"]
        assert [r[3] for r in trial["rows"]] == [r[3] for r in control["rows"]]
        identity = tuple(row[0] for row in trial["rows"])
        assert identity not in seen
        seen.add(identity)
        groups[trial["mode"]][trial["program"]].append(trial_stats(trial))
    return groups


def report(groups):
    for mode, variants in groups.items():
        print(mode, "P50 P99 max us / misses")
        for i, runs in enumerate(variants):
            for key in ("frame", "ready", *STAGES, "other", "revisit", "load"):
                values = [r[key] for r, _, _ in runs]
                print(i, key, list(map(median, zip(*values))), [r[1] for r in values])
            print(i, "worst ns", max((w for _, w, _ in runs), key=lambda r: r["ready"]))
            print(i, [m for _, _, m in runs])
        if len(variants) == 2:
            for key in ("frame", "ready", "revisit", "load"):
                pairs = [(a[0][key][1], b[0][key][1]) for a, b in zip(*variants, strict=True)]
                print(mode, key, "P99 paired %", [round(x, 2) for x in compare(pairs)])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--programs", type=Path, nargs="+")
    args = parser.parse_args()
    if args.programs and args.path.exists():
        parser.error("结果文件已存在")
    if args.programs:
        data = capture(args.programs)
        with args.path.open("x", encoding="utf8") as out:
            print(json.dumps(data, separators=(",", ":")), file=out)
    else:
        data = json.loads(args.path.read_text(encoding="utf8"))
    report(verify(data))


if __name__ == "__main__":
    main()
