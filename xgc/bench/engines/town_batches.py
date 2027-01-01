"""石廊换区时核对原型版本、真实变换、主通道与投射体重建。诊断与计时分开运行。"""
import argparse
import json
import os
import subprocess
from pathlib import Path
from statistics import median

import cell_route
import cell_town
import town_cadence
import town_reuse


def verify_trace(trace, hashes):
    keys = ("archive", "before", "after")
    if any(trace["sha256"][k] != hashes[k] for k in keys):
        raise ValueError("诊断与实测程序或单文件包不同")
    if hashes["before"] == hashes["after"]:
        raise ValueError("两次诊断使用同一程序")
    crossed = town_cadence.route_crossings()
    totals = {}
    for name in ("before", "after"):
        rows = trace[name]
        positions = list(cell_route.route())[::8]
        for step, (row, (x, z)) in enumerate(zip(rows, positions, strict=True), 1):
            cx, cz = x//128, z//128
            # 铜顶从第 4 列起出现。九区邻域跨第 3 和第 4 列时同时用两种屋顶。
            groups = 7 if cx in (3, 4) else 6
            moved = step == 1 or step in crossed
            rebuild = moved or (name == "before" and step-1 in crossed)
            work = [1152, groups, groups, 1152*96, 1152*64] if rebuild else [0]*5
            draws = [1152, groups, 0, 4, groups*4, 0]
            if row[:5] != [cx, cz, rebuild, moved, moved]:
                raise ValueError(f"{name} 第 {step} 步原点、版本或变换不符")
            if row[5:10] != work or row[10:] != draws:
                raise ValueError(f"{name} 第 {step} 步提取、分组、上传或可见实例不符")
        totals[name] = [sum(row[k] for row in rows) for k in (2, 5, 6, 7, 8, 9)]
    return totals


def time_groups(trial):
    rows = trial["rows"]
    crossed = town_cadence.route_crossings()
    other = set(range(2, len(rows)+1)) - crossed - {k+1 for k in crossed}
    def phases(indices):
        samples = [rows[k-1] for k in indices]
        return [round(median(xs)/1e6, 5) for xs in zip(*samples, strict=True)]
    return [phases(crossed), phases(k+1 for k in crossed), phases(other)]


def entry_cost(trials):
    """第 25 步同步装入贴图。逐轮计算占比，避免用不同样本的中位数相除。"""
    values = []
    for trial in trials:
        step, _, stats, _ = trial["surfaces"][1]
        decode, upload = stats["decode_us"], stats["upload_us"]
        draw = trial["rows"][step-1][1]
        if step != 25 or min(decode, upload) < 0 or not 0 < (decode+upload)*1000 <= draw:
            raise ValueError("贴图装入时间超出第 25 步 CPU 绘制")
        values.append((draw/1e6, decode/1e3, upload/1e3, (decode+upload)*100000/draw))
    return tuple(round(median(field), 4) for field in zip(*values, strict=True))


def verify(data, trace, window):
    totals = verify_trace(trace, data["sha256"])
    if any(data["sha256"][key] != window["sha256"][key] for key in ("archive", "before", "after")):
        raise ValueError("实窗程序或独立包与离屏不符")
    groups = cell_town.verify(data, lazy=None)
    for trial in data["trials"]:
        if "batches" in trial:
            raise ValueError("计时不能打开逐行变换核对")
    first = data["trials"][0]
    for trial in window["trials"]:
        run = trial["run"]
        if run["state"] != first["travel"][-1][3] or run["cells"]["bytes_read"] != first["cells"]["bytes_read"]:
            raise ValueError("离屏和实窗的终点状态或读取量不同")
    return totals, groups, town_reuse.verify_window(window)


def report(data, trace, window):
    totals, groups, windows = verify(data, trace, window)
    print("重建步数、绘制项、主分组、投影分组、主上传字节、阴影上传字节", totals)
    for source in ("native", "archive"):
        for name in ("before", "after"):
            print(source, name, "第 25 步 CPU 绘制、解码、上传准备 ms 和后两项占比", entry_cost(groups[source, name]))
            for trial in groups[source, name]:
                print(source, name, trial["iteration"], time_groups(trial),
                      "整步 P99 和行进累计 ms", *[v/1e6 for v in cell_town.measures(trial)[5:7]])
        def change(f):
            return town_reuse.comparison(*[[f(t) for t in groups[source, k]] for k in ("before", "after")])
        print(source, "后一步 CPU 绘制、整步 P99、累计配对变化百分比和下降轮数",
              change(lambda t: time_groups(t)[1][1]), change(lambda t: cell_town.measures(t)[5]),
              change(lambda t: cell_town.measures(t)[6]))
    for field, idx in (("实窗推进", 1), ("实窗场景", 5)):
        a, b = [[row["p99_ms"][idx] for row in windows[k]] for k in ("before", "after")]
        print(field, a, b, town_reuse.comparison(a, b))


def save(path, result):
    with path.open("x", encoding="utf8") as f:
        f.write(json.dumps(result, separators=(",", ":"))+"\n")


def capture(folder, project, package, programs, reference):
    if "XGC_BATCH_TRACE" in os.environ:
        raise ValueError("正式计时由脚本单独切换批次检查")
    folder.mkdir()
    paths = dict(archive=package, **programs)
    trace = dict(sha256={k: cell_town.digest(p) for k, p in paths.items()})
    trips = []
    for key, program in programs.items():
        images = folder / key
        env = dict(os.environ, XGC_TOWN=str(package), XGC_IMAGES=str(images), XGC_BATCH_TRACE="1",
                   XGC_THREADS="1", RUST_TEST_THREADS="1", XGC_STEPS="1249",
                   LOCALAPPDATA=str(images.with_suffix(".profile")))
        subprocess.run([program, "--ignored", "--exact", "view::town::travel", "--nocapture"],
                       check=True, env=env, timeout=180)
        record = json.loads((images / "run.json").read_text(encoding="utf8"))
        trace[key] = record["batches"]
        trips.append(record["travel"])
    save(folder / "trace.json", trace)
    print("批次与上传", verify_trace(trace, {k: cell_town.digest(p) for k, p in paths.items()}), flush=True)
    offline = cell_town.capture(project, package, programs, folder / "offline")
    save(folder / "offline.json", offline)
    cell_town.verify(offline, lazy=None)
    if not all(trip == offline["trials"][0]["travel"] for trip in trips):
        raise ValueError("诊断与计时的回访图像或状态不一致")
    print("一致 PNG", town_reuse.check_pictures(folder / "offline", reference,
          offline["sha256"]["archive"], cell_town.order), flush=True)
    window = town_reuse.window(programs, package, folder / "window")
    save(folder / "window.json", window)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    for key in ("project", "package", "before", "after"):
        parser.add_argument("--"+key, type=Path)
    args = parser.parse_args()
    folder = args.folder.resolve()
    if args.project:
        images = Path(__file__).resolve().parents[1] / "evidence/cell-town-frames.json"
        capture(folder, args.project.resolve(), args.package.resolve(),
                dict(before=args.before.resolve(), after=args.after.resolve()),
                json.loads(images.read_text(encoding="utf8")))
    report(*(json.loads((folder / name).read_text(encoding="utf8"))
             for name in ("offline.json", "trace.json", "window.json")))
