"""同一路线分别复测多模型分组、无关列版本和天空照明的复用。"""
import argparse
import json
from math import ceil
from pathlib import Path
from statistics import median

import cell_town
import town_window

VERSIONS = ("before", "models", "columns", "after")


def schedule():
    for i in range(6):
        offset = i // 2
        names = VERSIONS[offset:] + VERSIONS[:offset]
        if i % 2:
            names = names[::-1]
        for source in ("native", "archive"):
            for name in names if source == "native" else reversed(names):
                yield source, i, name


def verify(data):
    hashes = [data["sha256"][k] for k in VERSIONS]
    if len(set(hashes)) != len(VERSIONS) or any(len(k) != 64 for k in hashes):
        raise ValueError("四版程序摘要重复或缺失")
    return cell_town.verify(data, schedule, lazy=None)


def pairs():
    for i in range(5):
        for j in range(2):
            yield i, ("before", "after")[(i+j) % 2]


def window(programs, package, root):
    root.mkdir()
    def hashes():
        return dict(archive=cell_town.digest(package),
                    **{k: cell_town.digest(programs[k]) for k in ("before", "after")})
    start, trials = hashes(), []
    for i, name in pairs():
        row = town_window.play(programs[name], package, root / f"{name}-{i}")
        trials.append(dict(version=name, iteration=i, run=row))
        print(name, i, town_window.summary(row)["p99_ms"], flush=True)
    if hashes() != start:
        raise ValueError("实窗程序或独立包变化")
    return dict(sha256=start, trials=trials)


def verify_window(data):
    stamps = data["sha256"]
    if len(set(stamps.values())) != 3 or any(len(stamps[k]) != 64 for k in ("before", "after", "archive")):
        raise ValueError("实窗程序或独立包摘要不符")
    groups = {"before": [], "after": []}
    ref, seen = None, set()
    for (i, name), trial in zip(pairs(), data["trials"], strict=True):
        run = trial["run"]
        if (trial["iteration"], trial["version"]) != (i, name) or "scene_parts" in run or "devices" in run:
            raise ValueError("实窗顺序或计时模式错误")
        check = run["gpu"], run["state"], run["cells"]["bytes_read"]
        ref = ref or check
        times = tuple(tuple(row[:2]) for row in run["frames"])
        if check != ref or times in seen:
            raise ValueError("回访状态或计时重复")
        seen.add(times)
        groups[name].append(run)
    return {name: town_window.verify(dict(runs=runs)) for name, runs in groups.items()}


def metrics(trial):
    render = [row[1] for row in trial["rows"][1:]]
    totals = cell_town.measures(trial)
    return [median(render)/1e6, sorted(render)[ceil(len(render)*.99)-1]/1e6,
            totals[5]/1e6, totals[6]/1e6, totals[4]/1e6, totals[7]]


def check_pictures(folder, reference, package_digest, trial_order=schedule):
    # 另一次 GPU 回读生成 PNG。核对启动器搬迁后用播放器回放的同点截图。
    if reference["files"]["Portico.xgpak"] != package_digest:
        raise ValueError("截图使用的独立包不符")
    steps = reference["steps"]
    if reference["native"] != reference["archive"] or len(set(steps)) != len(steps):
        raise ValueError("原工程与独立包的截图基线不一致")
    expected = dict(zip(steps, reference["archive"]["png"], strict=True))
    count = 0
    for source, iteration, version in trial_order():
        path = folder / f"{source}-{iteration}-{version}"
        for step in cell_town.FRAMES:
            image = path / f"{step}.png"
            if cell_town.digest(image) != expected[step]:
                raise ValueError(f"回放画面变化 {image}")
            count += 1
    return count


def comparison(before, after):
    # 每一轮与同来源同轮次对齐，不能直接相除两列中位数。
    pairs = list(zip(before, after, strict=True))
    change = [100 * (b/a - 1) for a, b in pairs]
    return round(median(change), 3), sum(v < 0 for v in change)


def report(data):
    groups = verify(data)
    print("首帧 第25步 第26步 渲染中位数 渲染P99 整步P99 行进累计 最慢一步 超期合计 工作集峰值中位数/最大值MiB")
    for source in ("native", "archive"):
        values = {}
        for name in VERSIONS:
            runs = groups[source, name]
            startup = [[v/1e6 for v in cell_town.measures(t)[:3]] for t in runs]
            values[name] = [metrics(t) for t in runs]
            times = list(zip(*startup)) + list(zip(*values[name]))[:4]
            peaks = [t["peak_ws"]/2**20 for t in runs if t["peak_ws"] is not None]
            memory = (round(median(peaks), 3), round(max(peaks), 3)) if len(peaks) == len(runs) else ("-", "-")
            print(source, name, *(round(median(x), 4) for x in times),
                  max(t[4] for t in values[name]), sum(t[5] for t in values[name]),
                  *memory)
        print("配对变化百分比和下降轮数，依次为渲染中位数、整步P99、行进累计")
        for a, b in [*zip(VERSIONS, VERSIONS[1:]), ("before", "after")]:
            print(source, a, b, *(comparison([t[i] for t in values[a]], [t[i] for t in values[b]])
                                  for i in (0, 2, 3)))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("output", type=Path)
    p.add_argument("--window", action="store_true")
    p.add_argument("--pictures", type=Path, help="附加复核离屏 .work 目录内的 PNG，传入独立包回放记录")
    for key in ("package", "project", *VERSIONS):
        p.add_argument("--"+key, type=Path)
    args = p.parse_args()
    if args.window and args.pictures:
        p.error("实窗计时不回读图片")
    if args.package:
        root = args.output.resolve().with_suffix(".work")
        names = ("before", "after") if args.window else VERSIONS
        exes = {k: getattr(args, k).resolve() for k in names}
        if args.window:
            result = window(exes, args.package.resolve(), root)
        else:
            result = cell_town.capture(args.project.resolve(), args.package.resolve(), exes, root, schedule)
        with args.output.open("x", encoding="utf8") as out:
            out.write(json.dumps(result, separators=(",", ":"))+"\n")
    data = json.loads(args.output.read_text(encoding="utf8"))
    if args.window:
        windows = verify_window(data)
        for name, runs in windows.items():
            for row in runs:
                print(name, row)
        for i, title in ((1, "推进"), (5, "场景绘制")):
            a, b = [[t["p99_ms"][i] for t in windows[k]] for k in ("before", "after")]
            print(title, "P99 中位数及配对变化百分比和下降轮数", median(a), median(b), comparison(a, b))
    else:
        report(data)
        if args.pictures:
            reference = json.loads(args.pictures.read_text(encoding="utf8"))
            print("与独立包回放一致的 PNG 数", check_pictures(
                args.output.resolve().with_suffix(".work"), reference, data["sha256"]["archive"]))
