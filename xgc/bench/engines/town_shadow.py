"""石廊阴影准备。独立计时与实窗、离屏主实验使用同一对播放器。"""
import argparse
import json
from pathlib import Path
from statistics import median

import town_cadence
import town_maps
import town_reuse
import town_sky

LABELS = ["bounds", "fit", "targets", "casters", "pack", "upload", "encode", "submit"]


def check_shadow(run):
    d = run["devices"]
    if d["shadow_labels"] != LABELS:
        raise ValueError("阴影阶段顺序不符")
    for row, scene, submits in zip(d["shadow_ns"], run["scene_parts"], d["submit_ns"], strict=True):
        if len(row) != len(LABELS) or min(row) < 0 or sum(row) > scene[2] or row[-1] < submits[0]:
            raise ValueError("阴影分段计时未包含提交或超出外层")


def shadow_report(probe):
    runs = probe["runs"]
    crossings = town_cadence.route_crossings()
    rows = []
    for run in runs:
        town_sky.events(run, "after")
        check_shadow(run)
        d = run["devices"]
        # 首帧含目标创建。后续按实际重建统计，不把同一步的重复重绘算作第二次换区。
        rebuilt = [(scene[2], *parts) for i, (scene, parts, batch) in enumerate(zip(
            run["scene_parts"], d["shadow_ns"], d["batches"], strict=True)) if i and batch[0]]
        rows.append([round(median(xs)/1e6, 5) for xs in zip(*rebuilt, strict=True)])
    _, tail = town_cadence.pair_rows(runs, lambda r, i: (r["scene_parts"][i][2],
                                                        *r["devices"]["shadow_ns"][i]))
    return dict(rebuilt=rows,
                slow=town_cadence.paired_summary([s for s in tail if s[0] in crossings]))


def verify(data, window, probes):
    groups, windows = town_maps.verify(data, window, both_prefetch=True)
    if any(t["sky_builds"] != 1 for t in data["trials"]) or any(
            t["run"]["sky_builds"] != 1 for t in window["trials"]):
        raise ValueError("天空管线重复创建")
    stats = {}
    for version in ("before", "after"):
        probe = probes[version]
        devices = town_maps.verify_devices(window, probe, version)
        stats[version] = shadow_report(probe)
        stats[version]["devices"] = devices
    return groups, windows, stats


def redraw(run, i):
    # 本次返回间隔等于开始间隔加本次调用时长减上次调用时长。按帧核对，不能把分位数相加。
    start, end = run["frames"][i][:2]
    previous, last = run["frames"][i-1][:2]
    return start-previous, end-start, last-previous, *run["stages"][i]


def report(data, window, probes):
    groups, windows, stats = verify(data, window, probes)

    def compare(label, a, b):
        print(label, round(median(a), 5), round(median(b), 5), town_reuse.comparison(a, b))

    versions = ("before", "after")
    crossings = town_cadence.route_crossings()
    for source in ("native", "archive"):
        for i, name in enumerate(("绘制中位数", "绘制 P99", "整步 P99", "累计")):
            compare(source + " " + name, *[[town_reuse.metrics(t)[i] for t in groups[source, v]]
                                           for v in versions])
        for v in versions:
            print(source, v, "铜顶命中", [town_maps.hits(t["surfaces"][1][2]) for t in groups[source, v]])
    for v, runs in windows.items():
        raw = [t["run"] for t in window["trials"] if t["version"] == v]
        _, slow = town_cadence.pair_rows(raw, redraw)
        print(v, "实窗推进 P99", [r["p99_ms"][1] for r in runs], "重复和追帧",
              [(r["repeat"], r["catchup"]) for r in runs])
        print(v, "实窗最慢 1% 返回、开始间隔、本次和上次调用、各阶段", town_cadence.paired_summary(slow))
        print(v, "最慢 1% 中换区以外的样本", town_cadence.paired_summary(
            [s for s in slow if s[0] not in crossings]))
        print(v, "独立探针换区时阴影及其各段 ms", ["total", *LABELS])
        print(v, "重建帧各轮中位数", stats[v]["rebuilt"])
        print(v, "各轮中位数的中位数", list(map(median, zip(*stats[v]["rebuilt"], strict=True))))
        print(v, "最慢 1% 换区及同一步对照，首列为返回间隔", stats[v]["slow"])
        print(v, "换区慢帧的设备与线程", stats[v]["devices"]["换区"])
    for i, label in ((1, "实窗推进 P99"), (2, "重绘调用 P99"), (5, "实窗场景 P99")):
        compare(label, *[[r["p99_ms"][i] for r in windows[v]] for v in versions])


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("folder", type=Path)
    p.add_argument("--before-probe", type=Path, help="复用同一对照播放器和包的设备记录")
    args = p.parse_args()

    def read(name):
        path = args.before_probe if name == "before" and args.before_probe else args.folder / (name + ".json")
        return json.loads(path.read_text(encoding="utf8"))

    report(read("offline"), read("window"), {k: read(k) for k in ("before", "after")})
