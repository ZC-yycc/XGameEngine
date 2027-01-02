"""原生分区高速穿越。保留每一步，首访单独统计，图像回读不混入计时。"""
import argparse
import ctypes
from hashlib import sha256
import json
import math
from pathlib import Path
from statistics import median
import subprocess
import sys
import tempfile
import time

from origin_route import stats
from surface_report import compare


def route():
    x, z = 192, 192
    yield x, z
    for tx, tz in [(1856, 192), (1856, 704), (192, 704), (192, 1344),
                   (1856, 1344), (1856, 1856), (192, 1856), (192, 192)]:
        while (x, z) != (tx, tz):
            x += (tx > x) - (tx < x)
            z += (tz > z) - (tz < z)
            yield x, z


def changes():
    last, visited = set(), set()
    for i, (x, z) in enumerate(route()):
        cell = (781 + x // 128, -782 + z // 128)
        desired = {(cell[0] + dx, cell[1] + dz)
                   for dx in (-1, 0, 1) for dz in (-1, 0, 1)}
        if desired != last:
            new = desired - last
            yield i, cell, new, len(visited | new)
            visited.update(new)
            last = desired


STEPS = list(changes())
FIRST = [b[0] for a, b in zip(STEPS, STEPS[1:]) if b[3] - a[3] == len(b[2])]
REVISIT = [b[0] for a, b in zip(STEPS, STEPS[1:]) if b[3] == a[3]]


def run(program, root, mode, *extra):
    # 工作集取 Windows 内核维护的进程峰值，进程退出时计数可能失效，留存最后的非零值。
    class Memory(ctypes.Structure):
        _fields_ = [("size", ctypes.c_uint32), ("faults", ctypes.c_uint32),
                    ("peak", ctypes.c_size_t), ("rest", ctypes.c_size_t * 7)]

    with tempfile.TemporaryFile(dir=root.parent) as raw:
        before = time.monotonic_ns()
        peak = 0
        with subprocess.Popen([program, root, mode, *extra], stdout=raw) as proc:
            while True:
                if sys.platform == "win32":
                    info = Memory()
                    info.size = ctypes.sizeof(info)
                    if ctypes.windll.psapi.GetProcessMemoryInfo(
                            ctypes.c_void_p(int(proc._handle)), ctypes.byref(info), info.size):
                        peak = max(peak, info.peak)
                try:
                    proc.wait(timeout=0.01)
                    break
                except subprocess.TimeoutExpired:
                    timeout = 240 if mode == "drive" else 120
                    if time.monotonic_ns() - before > timeout * 10**9:
                        proc.kill()
                        raise
            if proc.returncode:
                raise RuntimeError(f"{program} 退出 {proc.returncode}")
        wall = time.monotonic_ns() - before
        raw.seek(0)
        return dict(wall_ns=wall, peak_sample_bytes=peak, **json.load(raw))


def capture(path, binaries, root, paced, paired_paced):
    digests = [sha256(p.read_bytes()).hexdigest() for p in binaries]
    if len(set(digests)) != 2:
        raise ValueError("缺少独立对照")
    index = (root / "fixture.json").read_bytes()
    header = dict(binaries=digests, index_sha256=sha256(index).hexdigest(),
                  cells=[[r["cell"]["x"], r["cell"]["z"], r["bytes"]] for r in json.loads(index)])
    with path.open("x", encoding="utf8") as out:
        def write(item):
            print(json.dumps(item, separators=(",", ":")), file=out, flush=True)
        write(header)
        for pair in range(5):
            for slot in range(2):
                k = (pair + slot) % 2
                row = run(binaries[k], root, "cpu")
                write(dict(pair=pair, variant=k, **row))
                assert sha256(binaries[k].read_bytes()).hexdigest() == digests[k]
                print(pair, k, row["hits"], row["visited"], flush=True)
        for k, exe in enumerate(binaries):
            result = run(exe, root, "images")
            write(dict(variant=k, source=result["source"], world=result["world"],
                       images=result["images"], hits=result["hits"]))
        if paced or paired_paced:
            for trial in range(5):
                for k in ([trial % 2, 1 - trial % 2] if paired_paced else [1]):
                    result = run(binaries[k], root, "paced")
                    write(dict(trial=trial, variant=k, **result))
                    print("paced", trial, k, result["late"], flush=True)
        assert [sha256(p.read_bytes()).hexdigest() for p in binaries] == digests
        assert (root / "fixture.json").read_bytes() == index


def check_route(r, sizes, length):
    frames = r["frames"]
    assert len(frames) == r["hits"] == length and min(frames) > 0 and not r["images"]
    steps = [s for s in STEPS if s[0] < length]
    assert r["visited"] == steps[-1][-1] and len(r["events"]) == len(steps)
    live, total, peak = set(), 0, 0
    for (t, x, z, size, load, commit), (i0, cell, new, _) in zip(r["events"], steps, strict=True):
        assert (t, x, z) == (i0, *cell)
        assert size == sum(sizes[c] for c in new) and load >= 0 and commit > 0
        assert load + commit <= frames[t]
        total += size
        peak = max(peak, sum(sizes[c] for c in live | new))
        live = {(x + dx, z + dz) for dx in (-1, 0, 1) for dz in (-1, 0, 1)}
    if "stream" in r:
        s = r["stream"]
        assert s["jobs"] == s["activated"] == s["unloaded"] + 9 == sum(len(t[2]) for t in steps)
        assert s["bytes_read"] == total and s["peak_source_bytes"] == peak <= 1_500_000
        assert s["peak_slots"] == 12 and s["peak_entities"] == 1536
        assert s["stale"] == s["canceled"] == s["failures"] == 0
        assert min(s[k] for k in ("queue_ns", "read_ns", "decode_ns", "max_ready_ns")) > 0
        assert 0 <= r["late"] < len(steps)


def check_pacing(rows, sizes, count=321):
    for i, row in enumerate(rows):
        trial, slot = divmod(i, 2) if len(rows) == 10 else (i, 1)
        variant = (trial + slot) % 2 if len(rows) == 10 else 1
        assert row["trial"] == trial and row["variant"] == variant
        assert row["world"] == rows[0]["world"]
        check_route(row, sizes, count)
        starts = row["starts"]
        assert len(starts) == count
        assert all(b >= a + t for a, b, t in zip(starts, starts[1:], row["frames"]))
        assert all(t * 60 >= i * 10**9 - 6000 for i, t in enumerate(starts))
        ends = [t + d for t, d in zip(starts, row["frames"], strict=True)]
        assert ends[-1] <= row["wall_ns"]
        commits = [e[5] for e in row["events"][1:]]
        yield dict(variant=variant, late=row["late"], last_start_ms=starts[-1] / 1e6,
                   max_commit_us=max(commits) / 1000, over_budget=sum(t > 1_000_000 for t in commits),
                   deadline_misses=sum(t * 60 > (i + 1) * 10**9 for i, t in enumerate(ends)))


def drive(path, root, program):
    digest = sha256(program.read_bytes()).hexdigest()
    index = sha256((root / "fixture.json").read_bytes()).hexdigest()
    with path.open("x", encoding="utf8") as out:
        row = run(program, root, "drive")
        print(json.dumps(dict(variant=1, trial=0, binary=digest, index_sha256=index, **row),
                         separators=(",", ":")), file=out)
    assert digest == sha256(program.read_bytes()).hexdigest()


def verify_drive(path, baseline):
    row = json.loads(path.read_text(encoding="utf8"))
    head, sample, *_ = map(json.loads, baseline.read_text(encoding="utf8").splitlines())
    assert row["index_sha256"] == head["index_sha256"] and len(row["binary"]) == 64
    assert row["source"] == sample["source"] and row["world"] == sample["world"]
    sizes = {(x, z): size for x, z, size in head["cells"]}
    summary, = check_pacing([row], sizes, 9985)
    for label, values in [
        ("step", row["frames"][1:]),
        ("boundary", [row["frames"][e[0]] for e in row["events"][1:]]),
        ("commit", [e[5] for e in row["events"][1:]]),
    ]:
        summary[label + "_us"] = stats(values)
    return summary


def verify(path):
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    assert len(rows) in (12, 17, 22) and len(set(head["binaries"])) == 2
    sizes = {(x, z): size for x, z, size in head["cells"]}
    assert len(sizes) == len(head["cells"]) == 256 and all(v > 0 for v in sizes.values())
    assert len(STEPS) == 79 and all(r["source"] == rows[0]["source"] for r in rows)
    assert (len(FIRST), len(REVISIT)) == (67, 11)
    groups = [[], []]
    for i, r in enumerate(rows[:12]):
        assert len(r["source"]) == 64 and r["hits"] == 9985
        assert r["world"] == rows[0]["world"]
        if i >= 10:
            assert r["variant"] == i - 10 and r["images"] == rows[11]["images"]
            assert [f[0] for f in r["images"]] == [0, 63, 64, 65, 1664, 2112, 6272, 9984]
            assert all(draw == 3 and shadow == 12 and len(h) == 64 for _, draw, shadow, h in r["images"])
            assert r["images"][0][1:] == r["images"][-1][1:]
            assert len({f[3] for f in r["images"]}) == 7
            continue
        pair, slot = divmod(i, 2)
        assert r["pair"] == pair and r["variant"] == (pair + slot) % 2
        check_route(r, sizes, 9985)
        assert not r.get("starts") and r["peak_sample_bytes"] > 0
        assert "stream" in r or (not r["variant"] and "stream" not in rows[0])
        frames = r["frames"]
        changed = r["events"][1:]
        crossings = {e[0] for e in r["events"]}
        typical = sorted(frames[1:])
        groups[r["variant"]].append(dict(
            initial=frames[0] / 1000, p50=stats(typical)[0],
            p95=typical[math.ceil(len(typical) * .95) - 1] / 1000, frame=stats(typical)[1],
            steady=stats([t for k, t in enumerate(frames) if k not in crossings])[1],
            boundary=stats([frames[e[0]] for e in changed])[1],
            first=stats([frames[t] for t in FIRST])[1],
            revisit=stats([frames[t] for t in REVISIT])[1],
            commit=stats([e[5] for e in changed])[1], wait=stats([e[4] for e in changed])[1],
            route_ms=sum(frames[1:]) / 1e6,
            worst=max(frames[1:]) / 1000, peak=r["peak_sample_bytes"] / 1048576))
    return groups, list(check_pacing(rows[12:], sizes))


def report(path):
    (a, b), paced = verify(path)
    for field in a[0]:
        pairs = [(old[field], new[field]) for old, new in zip(a, b, strict=True)]
        print(field, *(round(median(values), 2) for values in zip(*pairs)), end=" ")
        if min(v[0] for v in pairs) > 0:
            print([round(v, 2) for v in compare(pairs)], end=" ")
        print(pairs)
    _, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    for k in (0, 1):
        variant = [row for row in rows[:10] if row["variant"] == k and "stream" in row]
        if variant:
            print("variant", k, "late", [row["late"] for row in variant])
            for key in ("queue_ns", "read_ns", "decode_ns", "max_ready_ns"):
                print(key, [row["stream"][key] for row in variant])
    for row in paced:
        print(row)
    if len(paced) == 10:
        times = [[r["max_commit_us"] for r in paced if r["variant"] == k] for k in (0, 1)]
        print("paced_max_commit", [median(v) for v in times],
              compare(list(zip(*times, strict=True))))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    sources = parser.add_mutually_exclusive_group()
    sources.add_argument("--binaries", nargs=2, type=Path)
    sources.add_argument("--drive", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--map", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--paced", action="store_true")
    mode.add_argument("--paired-paced", action="store_true")
    args = parser.parse_args()
    if (args.binaries or args.drive) and not args.map:
        parser.error("采集时需要用 --map 指定原生文件目录")
    if args.drive and not args.baseline:
        parser.error("完整节拍采集需要 --baseline 指定同一条路线的对照记录")
    if args.baseline and args.binaries:
        parser.error("完整节拍路线和交替对照应分别采集")
    if (args.paced or args.paired_paced) and not args.binaries:
        parser.error("短节拍试验需要 --binaries 指定两个程序")
    if args.baseline:
        if args.drive:
            drive(args.path, args.map, args.drive)
        print(verify_drive(args.path, args.baseline))
    else:
        if args.binaries:
            capture(args.path, args.binaries, args.map, args.paced, args.paired_paced)
        report(args.path)
