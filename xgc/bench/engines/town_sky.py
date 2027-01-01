"""石廊天空管线。实窗与离屏计数，另用设备探针定位构建阶段和换区重建。"""
import argparse
import json
from pathlib import Path
from statistics import median

import cell_route
import cell_town
import town_maps
import town_reuse
import town_cadence


def expected_builds(version, frames):
    return 2 * frames if version == "before" else 1


def events(run, version):
    frames = run["frames"]
    devices = run["devices"]
    builds = devices["sky_builds"]
    if len(builds) != run["sky_builds"] or len(builds) != expected_builds(version, len(frames)):
        raise ValueError("天空管线创建次数不符")
    if version == "after":
        if builds[0][:3] != [0, "Rgba16Float", 1] or not 0 < builds[0][3] <= run["scene_parts"][0][-1]:
            raise ValueError("场景天空首次创建目标不符")
    else:
        output = builds[0][1]
        if output not in ("Bgra8UnormSrgb", "Rgba8UnormSrgb", "Bgra8Unorm", "Rgba8Unorm"):
            raise ValueError("窗口格式不符")
        for i, (frame, fmt, samples, ns) in enumerate(builds):
            at, part = divmod(i, 2)
            if (frame, fmt, samples) != (at, (output, "Rgba16Float")[part], 1):
                raise ValueError("天空管线未按窗口、场景顺序交替")
            if not 0 < ns <= run["scene_parts"][at][part]:
                raise ValueError("天空管线创建不在对应 CPU 阶段内")
    # 初始绘制先于第一次固定步，二者共享起点。用实际模拟进度处理追帧与重复重绘。
    route = list(cell_route.route())[::8]
    previous = None
    for frame, work in zip(frames, devices["batches"], strict=True):
        x, z = route[max(frame[3]-1, 0)]
        cell = x//128, z//128
        groups = 7 if cell[0] in (3, 4) else 6
        expected = [1152, groups, groups, 1152*64] if cell != previous else [0]*4
        if work != expected:
            raise ValueError(f"第 {frame[3]} 步列表或阴影重建与分区不符 {work} {expected}")
        previous = cell


def verify(data, window, probes):
    groups, windows = town_maps.verify(data, window, both_prefetch=True)
    for t in data["trials"]:
        if t["sky_builds"] != expected_builds(t["version"], len(t["rows"])):
            raise ValueError("离屏天空创建数不符")
    for t in window["trials"]:
        if t["run"]["sky_builds"] != expected_builds(t["version"], len(t["run"]["frames"])):
            raise ValueError("窗口天空创建数不符")
    device_groups = {}
    for name in ("before", "after"):
        probe = probes[name]
        device_groups[name] = town_maps.verify_devices(window, probe, name)
        for run in probe["runs"]:
            events(run, name)
    return groups, windows, device_groups


def timings(probe):
    # 每轮先取中位数。首帧管线、资源和目标初始化不并入稳态。
    rows = []
    for run in probe["runs"]:
        d = run["devices"]
        samples = []
        for i, parts in enumerate(run["scene_parts"][1:], 1):
            sky = d["sky_builds"][2*i:2*i+2]
            total = sum(s[3] for s in sky)
            scene = run["stages"][i][2]
            samples.append([parts[0], parts[1], total, scene, d["thread"][i][0], total/scene])
        rows.append(list(map(median, zip(*samples, strict=True))))
    return [round(median(xs)*scale, 5) for xs, scale in
            zip(zip(*rows, strict=True), [1e-6]*5 + [100], strict=True)]


def report(data, window, probes):
    groups, windows, devices = verify(data, window, probes)

    def change(label, a, b):
        print(label, round(median(a), 5), round(median(b), 5), town_reuse.comparison(a, b))

    for source in ("native", "archive"):
        for index, label in enumerate(("CPU 绘制中位数", "CPU 绘制 P99", "整步 P99", "累计")):
            change(source + " " + label, *[[town_reuse.metrics(t)[index] for t in groups[source, v]]
                                           for v in ("before", "after")])
        for v in ("before", "after"):
            trials = groups[source, v]
            print(source, v, "贴图命中", [town_maps.hits(t["surfaces"][1][2]) for t in trials],
                  "第 25 步 CPU 绘制 ms", [t["rows"][24][1]/1e6 for t in trials])
    for name, runs in windows.items():
        print(name, "实窗推进 P99", [r["p99_ms"][1] for r in runs], "重复和追帧",
              [(r["repeat"], r["catchup"]) for r in runs])
        print(name, "探针列表、可见性、天空创建、场景 ms、线程百万周期和天空创建占比 %", timings(probes[name]))
        raw = [t["run"] for t in window["trials"] if t["version"] == name]
        _, slow = town_cadence.pair_rows(raw, lambda r, i: (
            r["frames"][i][0] - r["frames"][i-1][0], *r["stages"][i], r["stages"][i-1][2]))
        print(name, "无探针最慢 1%", town_cadence.paired_summary(slow))
        print(name, "实窗场景 P99", [r["p99_ms"][5] for r in runs],
              "天空创建", [r["sky_builds"] for r in raw])
        print(name, "最慢 1% 换区", devices[name]["换区"])
    for i, label in ((1, "实窗推进 P99"), (2, "重绘调用 P99"), (5, "实窗场景 P99")):
        change(label, *[[r["p99_ms"][i] for r in windows[v]] for v in ("before", "after")])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    for key in ("project", "package", "before", "after"):
        parser.add_argument("--"+key, type=Path)
    args = parser.parse_args()
    folder = args.folder.resolve()
    if args.project:
        town_maps.capture(folder, args.project.resolve(), args.package.resolve(),
                          dict(before=args.before.resolve(), after=args.after.resolve()))
    else:
        def read(name):
            return json.loads((folder / (name + ".json")).read_text(encoding="utf8"))
        report(read("offline"), read("window"),
               {k: read(k) for k in ("before", "after")})
