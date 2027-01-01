"""对同一批单模型动态物体各跑五对正序、逆序。完整帧时与分段另起实窗。"""
import argparse
import json
import os
from pathlib import Path
from statistics import median
from unittest.mock import patch

import frame_phases as phases
from parallel import check_workers, digest
from run import PROGRAMS, plan, run
from stability import frame_stats
from town_reuse import comparison

KEY = "175000-1"
PLAN = plan(["175000d"], phases.WARM, 100)


def order(names):
    for i in range(10):
        for name in (names if i % 2 == 0 else names[::-1]):
            yield i+1, name


def capture(root, programs, trace):
    files = {p.stem: p.resolve(strict=True) for p in programs}
    hashes = {name: digest(path) for name, path in files.items()}
    if len(set(hashes.values())) != 2:
        raise ValueError("需要两份不同的实窗程序")
    root.mkdir(parents=True)
    with (root / "samples.jsonl").open("x", encoding="utf8", newline="\n") as out:
        def write(**row):
            print(json.dumps(row, separators=(",", ":")), file=out, flush=True)

        write(binaries=hashes, plan=PLAN, threads=8, trace=trace)
        for index, side in order(list(files)):
            exe = files[side]
            folder = root / f"{index}-{side}"
            if digest(exe) != hashes[side]:
                raise ValueError("程序发生变化")
            if trace:
                phases.measure(folder, exe, PLAN)
                meta, sample = map(json.loads, (folder / "samples.jsonl").read_text().splitlines())
                device = meta["device"]
            else:
                PROGRAMS["xgc"] = exe
                with patch.dict(os.environ):
                    os.environ.pop("XGC_GRID_TRACE", None)
                    report = run(folder, "xgc", PLAN, 300, 8)
                device = report["device"]
                lines = (folder / f"{KEY}.csv").read_text().splitlines()
                times, updates = zip(*(map(int, line.split(",")) for line in lines[1:]))
                sample = dict(case=KEY, draws=report["cases"][KEY]["draws"],
                              png_sha256=digest(folder / f"{KEY}.png"),
                              workers=json.loads((folder / f"{KEY}.workers").read_text()),
                              setup_us=int(lines[0].split(",")[0]),
                              frame_us=times, update_us=updates, **frame_stats(times))
            if digest(exe) != hashes[side]:
                raise ValueError("程序发生变化")
            write(round=index, side=side, device=device, **sample)


def verify(path):
    head, *rows = map(json.loads, path.read_text().splitlines())
    sides = list(head["binaries"])
    if (len(sides) != 2 or len(set(head["binaries"].values())) != 2
            or head["plan"] != PLAN or head["threads"] != 8
            or len({r["device"] for r in rows}) != 1 or len({r["png_sha256"] for r in rows}) != 1):
        raise ValueError("双向对照程序、场景、设备或图像不同")
    results = {name: [] for name in sides}
    for row, (index, name) in zip(rows, order(sides), strict=True):
        times = row["frame_us"]
        if ((row["round"], row["side"], row["case"], row["draws"]) != (index, name, KEY, 1)
                or len(times) != 100 or any(row[k] != v for k, v in frame_stats(times).items())
                or any(not 0 <= u <= t for u, t in zip(row["update_us"], times, strict=True))
                or ("phase_ns" in row) != head["trace"]):
            raise ValueError("顺序、帧时或绘制工作不符")
        check_workers(KEY, row["workers"], 8, 100)
        summary = dict(p99=row["p99_us"], p50=row["p50_us"], late=row["late"])
        if head["trace"]:
            phases.validate(row)
            # 初建和首个运动帧写整条记录。随后单模型平移只更新位置流。
            expected = [175000 * 96] * 2 + [175000 * 16] * (len(times)+phases.WARM-2)
            if row["upload_bytes"] != expected:
                raise ValueError("主实例上传量变化")
            series = row["phase_ns"][phases.WARM:]
            summary.update(zip(phases.MOVING, map(median, zip(*series, strict=True)), strict=True))
        results[name].append(summary)
    return results


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    p.add_argument("--programs", type=Path, nargs=2)
    p.add_argument("--trace", action="store_true")
    args = p.parse_args()
    if args.programs:
        capture(args.path, args.programs, args.trace)
        args.path = args.path / "samples.jsonl"
    a, b = verify(args.path).values()
    for key in a[0]:
        if key == "late":
            print(key, sum(r[key] for r in a), sum(r[key] for r in b))
            continue
        x, y = ([r[key] for r in rows] for rows in (a, b))
        print(key, median(x), median(y), comparison(x, y), comparison(x[::2], y[::2]),
              comparison(x[1::2], y[1::2]))
