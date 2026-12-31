"""海岸材质热更。独立进程配对，交替先后顺序，保留失败注入和每帧读回摘要。"""
import argparse
import hashlib
import json
import math
from pathlib import Path
from statistics import median
import subprocess
import tempfile

from surface_report import compare


def run(path, work, before, after, rounds, repeats, background):
    modes = ["full", "sync"] + (["async"] if background else [])
    binaries = {"full": before, "sync": after, "async": after}
    files = {k: hashlib.sha256(binaries[k].read_bytes()).hexdigest() for k in modes}
    with tempfile.TemporaryDirectory(dir=work) as temp, path.open("x", encoding="utf8") as out:
        header = dict(rounds=rounds, repeats=repeats, files=files, sides=[256, 1024])
        print(json.dumps(header), file=out, flush=True)
        for side in header["sides"]:
            root = Path(temp) / str(side)
            subprocess.run([before, "prepare", root, str(side)], check=True)
            for n in range(rounds):
                for mode in (modes[::-1] if n % 2 else modes):
                    directory = root.parent / f"{side}-{n}-{mode}"
                    command = [binaries[mode], "async" if mode == "async" else "sync",
                               root, str(side), directory, str(repeats)]
                    result = subprocess.run(command, check=True, stdout=subprocess.PIPE, timeout=120)
                    rows = list(map(json.loads, result.stdout.splitlines()))
                    print(json.dumps(dict(mode=mode, pair=n, rows=rows), separators=(",", ":")),
                          file=out, flush=True)


def verify(path):
    header, *runs = map(json.loads, path.read_text(encoding="utf8").splitlines())
    modes = list(header["files"])
    repeats = header["repeats"]
    sequence = [("preload", 0), ("same", 0)]
    for op in ("uv", "map", "shader"):
        sequence.extend((op, i) for i in range(repeats))
        if op != "uv":
            sequence.append(("bad_" + op, 0))
    assert modes in (["full", "sync"], ["full", "sync", "async"])
    assert repeats > 0 and repeats % 2 == 0 and header["rounds"] > 0
    assert header["sides"] == [256, 1024]
    assert len(runs) == len(modes) * header["rounds"] * 2
    device, pixels = set(), {}
    batches = {}
    for index, run_data in enumerate(runs):
        k, slot = divmod(index, len(modes))
        s, n = divmod(k, header["rounds"])
        side = header["sides"][s]
        mode = (modes[::-1] if n % 2 else modes)[slot]
        assert (n, mode) == (run_data["pair"], run_data["mode"])
        rows = run_data["rows"]
        assert [(r["op"], r["step"]) for r in rows] == sequence
        batches.setdefault((side, mode), []).append(rows)
        starts = 1
        for row in rows:
            device.add((row["backend"], row["gpu"]))
            op, step = row["op"], row["step"]
            starts += op == "shader"
            assert row["side"] == side and row["installs"] == starts
            assert row["resident"] == (4 * side * side - 1) * 8
            assert 0 <= row["host_us"] <= row["ready_us"] <= row["visible_us"]
            assert pixels.setdefault((side, op, step), row["hash"]) == row["hash"]
            stats = row["stats"]
            layers = copied = shared = 0
            if op == "preload" or (mode == "full" and op in ("uv", "map")):
                layers = 6
            elif op == "map":
                layers, copied, shared = 1, 1, 2
            elif op == "uv":
                shared = 3
            assert stats["decoded_layers"] == layers and stats["uploaded_bytes"] == layers*side*side*4
            assert stats["copied_layers"] == copied and stats["shared_arrays"] == shared
    assert len(device) == 1
    return header, batches


def summary(path):
    header, batches = verify(path)
    for side in header["sides"]:
        for op in ("preload", "same", "uv", "map", "shader"):
            for mode in header["files"]:
                groups = [[r for r in batch if r["op"] == op] for batch in batches[side, mode]]
                rows = sum(groups, [])
                host = [median(r["host_us"] for r in group) for group in groups]
                if mode == "full":
                    baseline = host
                visible = sorted(r["visible_us"] for r in rows)
                p95 = visible[math.ceil(len(visible)*0.95)-1]
                stages = [median(r["stats"][key + "_us"] for r in rows)
                          for key in ("read", "validate", "decode", "upload", "pipeline")]
                print(side, op, mode, f"host={median(host):.1f} us",
                      f"visible={median(visible):.1f}/{p95} us", stages,
                      "" if mode == "full" else [round(v, 2) for v in compare(list(zip(baseline, host)))])


def verify_stress(directory):
    groups = []
    sequence = [("preload", 0), ("same", 0)] + [
        (op, step) for step in range(100) for op in ("shader", "bad_shader")]
    for name in ("stress", "reference"):
        path = directory / f"{name}.jsonl"
        rows = list(map(json.loads, path.read_text(encoding="utf8").splitlines()))
        assert [(r["op"], r["step"]) for r in rows] == sequence
        assert all(r["side"] == 256 for r in rows)
        assert len({r["hash"] for r in rows[2::2]}) == 100
        for i, (good, bad) in enumerate(zip(rows[2::2], rows[3::2])):
            assert good["hash"] == bad["hash"]
            assert good["installs"] == bad["installs"] == i + 2
            assert all(r["stats"]["decoded_layers"] == 0 for r in (good, bad))
        groups.append(rows)
    assert all((a["gpu"], a["backend"], a["hash"]) == (b["gpu"], b["backend"], b["hash"])
               for a, b in zip(*groups))
    return groups[0]


def report_stress(directory):
    rows = verify_stress(directory)
    for op in ("shader", "bad_shader"):
        items = [r for r in rows if r["op"] == op]
        print(op, "旧帧读回次数", sum(r["waiting_frames"] for r in items))
        for key in ("host_us", "visible_us", "waiting_max_us"):
            values = sorted(r[key] for r in items)
            print(key, "P50/P95/P99/max", median(values), values[94], values[98], values[-1])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--binaries", nargs=2, type=Path)
    parser.add_argument("--work", type=Path)
    parser.add_argument("--rounds", type=int, default=10)
    parser.add_argument("--repeats", type=int, default=4)
    parser.add_argument("--background", action="store_true")
    parser.add_argument("--stress", type=Path)
    args = parser.parse_args()
    if args.binaries:
        run(args.path, args.work, *args.binaries, args.rounds, args.repeats, args.background)
    summary(args.path)
    if args.stress:
        report_stress(args.stress)
