"""石廊换区前预解码。记录实际复用层数、首次铜顶成本和全路线 P99。"""
import argparse
import json
import os
from pathlib import Path
from statistics import median

import cell_town
import town_batches
import town_cadence
import town_reuse


def hits(stats):
    n, size, bg = (stats[k] for k in ("prefetched_layers", "prefetched_source_bytes", "prefetched_decode_us"))
    if (stats["decoded_layers"], stats["copied_layers"], stats["uploaded_bytes"], stats["pipeline_us"]) != (
            3, 3, 786432, 0):
        raise ValueError("铜顶贴图装入或管线创建异常")
    # 三张铜顶图实际压缩长度。未就绪时允许原始加载路径，必须如实计入。
    lengths = (123273, 86691, 104398)
    if not (0 <= n <= 3 and 0 <= bg and 0 <= stats["decode_us"]) or (
            n == 0 and (size or bg)) or (n == 3 and (stats["decode_us"] or size != sum(lengths))) or (
            n == 1 and size not in lengths) or (n == 2 and sum(lengths)-size not in lengths):
        raise ValueError("预解码命中与字节或耗时矛盾")
    return n


def verify(data, window, *, both_prefetch=False):
    groups = cell_town.verify(data, lazy=None)
    windows = town_reuse.verify_window(window)
    if any(data["sha256"][k] != window["sha256"][k] for k in ("archive", "before", "after")):
        raise ValueError("实窗程序或独立包与离屏不符")
    first = data["trials"][0]
    for trial in data["trials"]:
        cold, entry = [s[2] for s in trial["surfaces"]]
        if "batches" in trial or cold.get("prefetched_layers", 0):
            raise ValueError("逐行探针不应打开，起点不能提前命中")
        if both_prefetch or trial["version"] == "after":
            hits(entry)
        elif entry.get("prefetched_layers", 0):
            raise ValueError("对照不可命中")
    for trial in window["trials"]:
        run = trial["run"]
        if run["state"] != first["travel"][-1][3] or run["cells"]["bytes_read"] != first["cells"]["bytes_read"]:
            raise ValueError("离屏和实窗的终点状态或读取量不同")
        if both_prefetch or trial["version"] == "after":
            hits(run["last_material"])
    return groups, windows


def verify_devices(window, probe, version="after"):
    if probe["sha256"][0] != window["sha256"][version]:
        raise ValueError("探针使用了其他版本的播放器")
    groups = town_cadence.device_groups(window, probe)
    for run in probe["runs"]:
        if run["devices"]["textures"][1][2] != run["last_material"]:
            raise ValueError("窗口最终统计与铜顶装入帧不符")
        hits(run["last_material"])
    return groups


def report(data, window):
    groups, windows = verify(data, window)
    for source in ("native", "archive"):
        a, b = [groups[source, name] for name in ("before", "after")]
        for name, trials in (("before", a), ("after", b)):
            print(source, name, "第 25 步 CPU 绘制、同步解码、上传准备 ms 和后两项占比",
                  town_batches.entry_cost(trials), "工作集峰值中位数 MiB",
                  round(median(t["peak_ws"] for t in trials)/2**20, 3) if all(t["peak_ws"] for t in trials) else "-")
        rows = [t["surfaces"][1][2] for t in b]
        print(source, "命中层数", [hits(r) for r in rows], "命中层后台解码中位数 ms",
              median(r["prefetched_decode_us"] for r in rows)/1000)
        for label, field in (("第 25 步 CPU 绘制", lambda t: t["rows"][24][1]),
                             ("第 21 至 25 步 CPU 绘制累计", lambda t: sum(r[1] for r in t["rows"][20:25])),
                             ("第 25 步合计", lambda t: cell_town.measures(t)[1]),
                             ("行进 P99", lambda t: cell_town.measures(t)[5]),
                             ("行进合计", lambda t: cell_town.measures(t)[6])):
            x, y = [[field(t)/1e6 for t in ts] for ts in (a, b)]
            print(source, label, round(median(x), 4), round(median(y), 4), town_reuse.comparison(x, y))
    entries = [t["run"]["last_material"] for t in window["trials"] if t["version"] == "after"]
    print("实窗最后一次装入命中及上传准备 ms", [hits(s) for s in entries],
          [s["upload_us"]/1000 for s in entries])
    for name in ("before", "after"):
        runs = [r["run"] for r in window["trials"] if r["version"] == name]
        _, samples = town_cadence.pair_rows(runs, lambda r, i: (
            r["frames"][i][0] - r["frames"][i-1][0], *r["stages"][i], r["stages"][i-1][2]))
        print(name, "最慢 1% 返回间隔、起点间隔、五段耗时和上次场景与同步数对照",
              town_cadence.paired_summary(samples))
    for field, key, i in (("实窗推进 P99", "p99_ms", 1), ("实窗场景 P99", "p99_ms", 5),
                          ("实窗第 25 步返回间隔", "crossing_ms", 0), ("实窗第 25 步场景", "crossing_ms", 1)):
        a, b = [[row[key][i] for row in windows[k]] for k in ("before", "after")]
        print(field, a, b, median(a), median(b), town_reuse.comparison(a, b))


def capture(folder, project, package, programs):
    if "XGC_BATCH_TRACE" in os.environ:
        raise ValueError("正式计时不能启用批次探针")
    folder.mkdir()
    offline = cell_town.capture(project, package, programs, folder / "offline")
    town_batches.save(folder / "offline.json", offline)
    cell_town.verify(offline, lazy=None)
    ref = Path(__file__).resolve().parents[1] / "evidence/cell-town-frames.json"
    print("一致 PNG", town_reuse.check_pictures(folder / "offline", json.loads(ref.read_text(encoding="utf8")),
          offline["sha256"]["archive"], cell_town.order), flush=True)
    town_batches.save(folder / "window.json", town_reuse.window(programs, package, folder / "window"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--probe", type=Path, help="独立采集的候选版实窗设备记录")
    for key in ("project", "package", "before", "after"):
        parser.add_argument("--"+key, type=Path)
    args = parser.parse_args()
    folder = args.folder.resolve()
    if args.project:
        capture(folder, args.project.resolve(), args.package.resolve(),
                dict(before=args.before.resolve(), after=args.after.resolve()))
    data, window = (json.loads((folder / name).read_text(encoding="utf8"))
                    for name in ("offline.json", "window.json"))
    report(data, window)
    if args.probe:
        probe = json.loads(args.probe.read_text(encoding="utf8"))
        for kind, result in verify_devices(window, probe).items():
            print("探针", kind, result)
