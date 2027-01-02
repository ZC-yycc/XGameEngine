"""同一原生目录，交替复测休眠进度、跨区移动和无进度路线。图像与计时分开。"""
import argparse
from hashlib import sha256
import json
import math
from pathlib import Path
from statistics import median

from cell_commit import stages
from cell_route import check_route, compare, run, stats


def crossings(leg, trips):
    live = set()
    for step in range(leg * 2 * trips + 1):
        t = step % (2 * leg)
        x = 781 + (192 + min(t, 2 * leg - t)) // 128
        wanted = {(x + dx, z) for dx in (-1, 0, 1) for z in range(-782, -779)}
        if wanted != live:
            yield step, x, wanted - live, live | wanted
            live = wanted


PATH = list(crossings(1664, 3))
RETURN_PATH = list(crossings(256, 1))
COUNTS = (None, 0, 1, 10000)
RETEST = {"empty": 0, "single": 1, "many": 10000}
BASELINE = (0, 1, 10000, 10000, 1, 0)


def diagnose(path, root, before):
    digest = sha256(before.read_bytes()).hexdigest()
    with path.open("x", encoding="utf8") as out:
        for count in BASELINE:
            row = run(before, root, "cpu", str(count))
            print(json.dumps(row, separators=(",", ":")), file=out, flush=True)
            print(digest, count, measure(row), flush=True)
            assert sha256(before.read_bytes()).hexdigest() == digest


def plan(mode):
    if mode in ("return", "return-reverse"):
        for pair in range(5):
            first = (pair + int(mode == "return-reverse")) % 2
            for variant in (first, 1 - first):
                yield pair, 10000, variant
    elif mode in RETEST:
        for pair in range(20):
            for variant in (pair % 2, 1 - pair % 2):
                yield pair, RETEST[mode], variant
    elif mode in ("reference", "drive"):
        yield 0, 10000, int(mode == "drive")
    elif mode == "images":
        for edits in (0, 10000):
            for variant in range(2):
                yield 0, edits, variant
    else:
        for pair in range(5):
            reverse = (pair + int(mode == "reverse")) % 2
            for edits in COUNTS[::(-1 if reverse else 1)]:
                for variant in (reverse, 1 - reverse):
                    yield pair, edits, variant


def capture(path, root, programs, mode):
    def binaries():
        return [sha256(p.read_bytes()).hexdigest() for p in programs]

    digests = binaries()
    assert len(set(digests)) == 2
    raw = (root / "fixture.json").read_bytes()
    cells = [[r["cell"]["x"], r["cell"]["z"], r["bytes"]] for r in json.loads(raw)]
    with path.open("x", encoding="utf8") as out:
        def write(item):
            print(json.dumps(item, separators=(",", ":")), file=out, flush=True)
        write(dict(mode=mode, binaries=digests, index_sha256=sha256(raw).hexdigest(), cells=cells))
        for pair, edits, variant in plan(mode):
            extra = [] if edits is None else [str(edits)]
            task = {"images": "images", "return": "return", "return-reverse": "return",
                    "drive": "drive", "reference": "drive"}.get(mode, "cpu")
            row = run(programs[variant], root, task, *extra)
            assert binaries() == digests and raw == (root / "fixture.json").read_bytes()
            write(dict(pair=pair, edits=edits, variant=variant, **row))
            print(mode, pair, edits, variant, stats([e[5] for e in row["events"][1:]]), flush=True)


def check_history(row, sizes, count, *, returning=False):
    steps = RETURN_PATH if returning else PATH
    h = row["history"]
    assert h["edits"] == count and h["cells"] == math.ceil(count / 127)
    assert h["removed"] == count // 4 and h["changed"] == count - count // 4 + 1
    assert h["bytes"] > 0 and len(h["digest"]) == 64 and h["capture_ns"] >= 0
    assert row["visited"] == (15 if returning else 48)
    assert len(row["frames"]) == row["hits"] == (513 if returning else 9985)
    assert min(row["frames"]) > 0 and 0 <= row["late"] < len(steps)
    seeded = sorted(sizes, key=lambda c: (c[1], c[0]), reverse=True)[:h["cells"]]
    assert all(z > -780 for _, z in seeded)
    total = sum(sizes[c] for c in seeded)
    peak = 0
    for event, (step, x, new, both) in zip(row["events"], steps, strict=True):
        t, cx, cz, size, ready, commit = event
        assert (t, cx, cz) == (step, x, -781)
        assert size == sum(sizes[c] for c in new) and ready >= 0 and commit > 0
        assert ready + commit <= row["frames"][t]
        total += size
        peak = max(peak, sum(sizes[c] for c in both))
    s = row["stream"]
    assert s["jobs"] == s["activated"] == s["unloaded"] + 9 == sum(len(e[2]) for e in steps) + len(seeded)
    assert s["bytes_read"] == total and s["peak_source_bytes"] == peak <= 1_500_000
    assert s["peak_slots"] == 12 and s["peak_entities"] == 1537
    assert s["stale"] == s["canceled"] == s["failures"] == 0
    assert min(s[k] for k in ("queue_ns", "read_ns", "decode_ns", "max_ready_ns")) > 0


def measure(row):
    _, _, phases = stages(row)
    assert len(phases) == (4 if len(row["frames"]) == 513 else 78)
    host = [v["host_ns"] for v in phases.values()]
    commits = sorted(v["commit_ns"] for v in phases.values())
    frames = row["frames"][1:]
    steady = [t for i, t in enumerate(frames, start=1) if i not in phases]
    # 长路线的最近秩 P99 是第 100 慢的一步，短折返是第 6 慢的一步。
    rank = len(frames) - math.ceil(.99 * len(frames)) + 1
    tail = sorted(range(1, len(row["frames"])), key=row["frames"].__getitem__, reverse=True)[:rank]
    return dict(commit50=stats(commits)[0], commit95=commits[math.ceil(.95 * len(commits)) - 1] / 1000,
                commit99=stats(commits)[1], over=sum(v > 1000000 for v in commits),
                host50=stats(host)[0], host99=stats(host)[1], frame99=stats(frames)[1],
                steady99=stats(steady)[1], crossings_in_tail=sum(i in phases for i in tail),
                crossing_ms=sum(commits) / 1e6, ready_ms=sum(e[4] for e in row["events"][1:]) / 1e6,
                boundary_ms=sum(row["frames"][step] for step in phases) / 1e6,
                worst=max(frames) / 1000, route_ms=sum(frames) / 1e6,
                peak_mib=row["peak_sample_bytes"] / (1 << 20))


def identity(row):
    h = row.get("history", {})
    return row["world"], h.get("digest"), h.get("bytes")


def verify(directory, baseline=None):
    common = None
    source = None
    identities = {}
    images = None
    samples = set()
    groups = {n: [[], []] for n in COUNTS}
    modes = ["forward", "reverse", "images"]
    modes.extend(name for name in (*RETEST, "reference", "drive") if (directory / f"{name}.jsonl").is_file())
    for mode in modes:
        with (directory / f"{mode}.jsonl").open(encoding="utf8") as raw:
            head = json.loads(next(raw))
            assert head.pop("mode") == mode and len(set(head["binaries"])) == 2
            common = common or head
            assert common == head
            sizes = {(x, z): size for x, z, size in head["cells"]}
            assert len(sizes) == len(head["cells"]) == 256 and min(sizes.values()) > 0
            for item, spec in zip(raw, plan(mode), strict=True):
                row = json.loads(item)
                pair, count, variant = spec
                assert (row["pair"], row["edits"], row["variant"]) == spec
                source = source or row["source"]
                assert row["source"] == source and len(source) == 64
                assert row["wall_ns"] >= sum(row["frames"])
                if mode in ("reference", "drive"):
                    paced(row)
                else:
                    assert not row["starts"]
                assert row["peak_sample_bytes"] > 0
                if count is None:
                    assert "history" not in row
                    check_route(row, sizes, 9985)
                else:
                    check_history(row, sizes, count)
                assert identities.setdefault(count, identity(row)) == identity(row)
                if mode == "images":
                    images = images or row["images"]
                    assert row["images"] == images
                    assert [f[0] for f in images] == [0, 63, 64, 65, 1664, 2112, 6272, 9984]
                    assert all(draw == 3 and shadow == 12 and len(h) == 64 for _, draw, shadow, h in images)
                    assert images[0][1:] == images[-1][1:] and len({f[3] for f in images}) == 7
                else:
                    digest = sha256(str(row["frames"]).encode()).digest()
                    assert digest not in samples and not row["images"]
                    samples.add(digest)
                    if mode not in ("reference", "drive"):
                        key = mode if mode in RETEST else count
                        groups.setdefault(key, [[], []])[variant].append(measure(row))
    with (baseline or directory / "baseline.jsonl").open(encoding="utf8") as raw:
        for item, count in zip(raw, BASELINE, strict=True):
            row = json.loads(item)
            assert not row["images"] and row["source"] == source
            check_history(row, sizes, count)
            assert identity(row) == identities[count]
            measure(row)
    return groups


def paced(row, length=9985):
    starts = row["starts"]
    assert len(starts) == len(row["frames"]) == length
    assert all(b >= a + cost for a, b, cost in zip(starts, starts[1:], row["frames"]))
    assert all(t * 60 >= i * 10**9 - 6000 for i, t in enumerate(starts))
    ends = [t + cost for t, cost in zip(starts, row["frames"], strict=True)]
    assert ends[-1] <= row["wall_ns"]
    return dict(**measure(row), late=row["late"], last_start_ms=starts[-1] / 1e6,
                misses=[i for i, end in enumerate(ends) if end * 60 > (i + 1) * 10**9])


def report(directory, baseline):
    groups = verify(directory, baseline)
    for mode in ("reference", "drive"):
        if (directory / f"{mode}.jsonl").is_file():
            with (directory / f"{mode}.jsonl").open(encoding="utf8") as raw:
                next(raw)
                row = json.loads(next(raw))
                times, worst, phases = stages(row)
                print(mode, "60 Hz", paced(row))
                print("分项 P50/P99/最大（微秒）", times)
                print("最慢提交步号与分项（纳秒）", worst, phases[worst])
    # 将追加复测和原始配对同时列入总计，原始组仍单独报告。
    for mode, n in RETEST.items():
        if mode in groups:
            groups[f"{mode}-all"] = [a + b for a, b in zip(groups[n], groups[mode], strict=True)]
    for count, (before, after) in groups.items():
        for key in before[0]:
            pairs = [(a[key], b[key]) for a, b in zip(before, after, strict=True)]
            a, b = zip(*pairs)
            print(count, key, *[round(t, 3) for col in (a, b) for t in (median(col), min(col), max(col))],
                  [round(t, 2) for t in compare(pairs)] if min(a) else "")
        print("每轮提交 P99（微秒）", [[r["commit99"] for r in rows] for rows in (before, after)])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    operation = parser.add_mutually_exclusive_group()
    operation.add_argument("--before", type=Path)
    operation.add_argument("--mode", choices=("forward", "reverse", "images", *RETEST, "reference", "drive", "return", "return-reverse"))
    parser.add_argument("--root", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--programs", type=Path, nargs=2)
    args = parser.parse_args()
    if args.before:
        if not args.root:
            parser.error("基线需要原生目录")
        diagnose(args.directory / "baseline.jsonl", args.root, args.before)
    elif args.mode:
        if not args.programs or not args.root:
            parser.error("采样需要原生目录和两个程序")
        capture(args.directory / f"{args.mode}.jsonl", args.root, args.programs, args.mode)
    else:
        report(args.directory, args.baseline)
