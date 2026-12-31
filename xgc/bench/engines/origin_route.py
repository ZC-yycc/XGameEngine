"""逐步核对百公里坐标路线，按独立进程配对，单列换原点固定步和提交。"""
import argparse
from hashlib import sha256
import json
import math
from pathlib import Path
from statistics import median
import subprocess

from surface_report import compare

ORDER = ["absolute", "relative"]
PAIRS = {"optimized": ["relative", "shifted"], "hierarchy": ["shifted", "tracked"],
         "verified": ["tracked", "verified"]}
ROUTE = [*range(2048), *range(2048, 0, -1), *[95, 96] * 100]


def capture(path, binaries, rounds, names):
    if rounds < 5 or binaries[0].resolve() == binaries[1].resolve():
        raise ValueError("需要两份不同的程序和至少五对独立进程")
    paths = dict(zip(names, binaries, strict=True))
    digests = {name: sha256(file.read_bytes()).hexdigest() for name, file in paths.items()}
    with path.open("x", encoding="utf8") as out:
        print(json.dumps(dict(binaries=digests, rounds=rounds)), file=out)
        for n in range(rounds):
            for name in names[::-1] if n % 2 else names:
                data = json.loads(subprocess.check_output([paths[name]], timeout=120))
                assert sha256(paths[name].read_bytes()).hexdigest() == digests[name]
                print(json.dumps(dict(pair=n, program=name, **data), separators=(",", ":")),
                      file=out, flush=True)


def stats(values):
    ordered = sorted(values)
    return [ordered[math.ceil(len(values) * p) - 1] / 1000 for p in (0.5, 0.99, 1)]


def verify(path):
    header, *runs = map(json.loads, path.read_text(encoding="utf8").splitlines())
    names = list(header["binaries"])
    assert names == ORDER or names in PAIRS.values()
    assert len(set(header["binaries"].values())) == 2
    assert header["rounds"] >= 5 and len(runs) == 2 * header["rounds"]
    series = {name: [] for name in names}
    for i, r in enumerate(runs):
        pair, slot = divmod(i, 2)
        name = (names[::-1] if pair % 2 else names)[slot]
        assert r["program"] == name and r["pair"] == pair
        assert r["entities"] == 4227 and r["road"] == 129
        assert len(r["steps"]) == r["hits"] == len(ROUTE)
        relative = name != "absolute"
        assert r["lost"] == (0 if relative else len(ROUTE))
        for key in ("root_um", "child_um"):
            assert math.isfinite(r[key]) and 0 <= r[key]
            assert r[key] < 10 if relative else 999 < r[key] < 1001
        previous = 100000 // 128
        frames, boundary, commit = [], [], []
        for expected, (index, changed, cost, elapsed) in zip(ROUTE, r["steps"], strict=True):
            current = (100000 + expected) // 128
            crossing = previous != current
            assert index == expected and changed == (crossing and relative)
            assert 0 <= cost <= elapsed and elapsed > 0 and (cost > 0) == changed
            frames.append(elapsed)
            if crossing:
                boundary.append(elapsed)
                if relative:
                    commit.append(cost)
            previous = current
        assert len(boundary) == 231
        series[name].append([stats(frames), stats(boundary), stats(commit) if commit else []])
    return series


def report(path):
    series = verify(path)
    for name, batch in series.items():
        for group, label in enumerate(("固定步含射线", "边界步", "原点提交")):
            if batch[0][group]:
                rows = [r[group] for r in batch]
                print(name, label, "微秒 P50/P99/全批最慢",
                      median(v[0] for v in rows), median(v[1] for v in rows), max(v[2] for v in rows))
                print("各轮 P99", [v[1] for v in rows])
    for group in (0, 1):
        pairs = [(old[group][1], new[group][1]) for old, new in zip(*series.values())]
        print("P99 配对变化与 95% 区间", *(round(v, 2) for v in compare(pairs)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--binaries", nargs=2, type=Path)
    parser.add_argument("--rounds", type=int, default=5)
    variants = parser.add_mutually_exclusive_group()
    for flag, names in PAIRS.items():
        variants.add_argument(f"--{flag}", dest="names", action="store_const", const=names)
    args = parser.parse_args()
    if args.binaries:
        capture(args.path, args.binaries, args.rounds, args.names or ORDER)
    report(args.path)
