"""每个姿态独立运行。先比较工作量和全部回读，再判断级联是否只执行了清屏。"""
import argparse
import hashlib
import json
import os
import struct
from pathlib import Path
from statistics import median
from unittest.mock import patch

import coast_probe as probe
import coast_trace
from stability import frame_stats
from town_reuse import comparison
import window_shadows as shots

KEYS = [f"1024-{i}" for i in shots.PHASES]


def capture(root, exe, surface, layout, count):
    root.mkdir(parents=True)
    with patch.dict(os.environ, XGC_GRID_LAYOUT=layout), (root / "depth.jsonl").open(
            "x", encoding="utf8", newline="\n") as out:
        for key in KEYS:
            folder = root / key
            probe.capture(folder, exe, surface, count, [(100, 8)], key, key == KEYS[0])
            record = json.loads((folder / "probe.jsonl").read_text())
            path = folder / f"0-{exe.stem}-100-8" / f"{count}-{key}.depth"
            coverage = probe.cascade_coverage(path, record)
            print(key, [layer["covered"] for layer in coverage["layers"]], record["shadow_work"][0])
            print(json.dumps(dict(**record, coverage=coverage), separators=(",", ":")),
                  file=out, flush=True)


def work(steps, layout, count, frames, expected):
    shots.check_cascades(layout, steps, count, frames)
    for i, step in enumerate(steps):
        if i - (24 + frames) not in range(4, 8) and step != expected:
            raise ValueError("实际投影绘制次数或剔除量改变")


def verify(pair, paths):
    header, *data = map(json.loads, pair.read_text().splitlines())
    count, layout = header["bodies"], header["layout"]
    names = list(header["binaries"])
    if (not header["identical"] or not header["surface_all"] or header["rounds"] != 5
            or len(names) != 2 or len(set(header["binaries"].values())) != 2
            or len(paths) != 2 or header["plan"] != shots.plan(count)):
        raise ValueError("需要两份使用相同材质的交替短测记录")
    images = {r["side"]: r["rgba_sha256"] for r in data if "rgba_sha256" in r}
    if (set(images) != set(names) or images[names[0]] != images[names[1]]
            or set(images[names[0]]) != probe.KEYS):
        raise ValueError("正式回读未对齐")
    clear = hashlib.sha256(struct.pack("<f", 1.) * 1024**2).hexdigest()
    reference = {}
    for side, path in zip(names, paths, strict=True):
        rows = list(map(json.loads, path.read_text().splitlines()))
        if [row["key"] for row in rows] != KEYS:
            raise ValueError("四个运动相位不完整")
        trials = [r for r in data if r["side"] == side and "shadow_work" in r]
        if [r["round"] for r in trials] != list(range(1, 6)):
            raise ValueError("正式短测缺少投射帧记录")
        expected = trials[0]["shadow_work"][0]
        for trial in trials:
            work(trial["shadow_work"], layout, count, 100, expected)
        for row in rows:
            key, layers, planes = row["key"], row.get("layers"), row["planes"]
            if (row["program"] != side or row["sha256"] != header["binaries"][side]
                    or row["layout"] != layout or row["surface_sha256"] != header["surface_sha256"]
                    or row["plan"] != header["plan"] or row["device"] != trials[0]["device"]
                    or row["rgba_sha256"] != images[side] or set(planes) != set(probe.PLANES)):
                raise ValueError("回读程序、场景、材质或最终画面不符")
            work(row["shadow_work"], layout, count, 100, expected)
            for tag, size in probe.plane_sizes(count, key).items():
                length, sha = planes[tag]
                if length != (size or 1008) or len(sha) != 64:
                    raise ValueError("中间量大小不符")
            if key == KEYS[0]:
                if (not layers or set(layers) != set(probe.LAYERS) or len(set(layers.values())) != 8
                        or any(layers[k] != planes["hdr"][1] for k in ("lit", "restored"))):
                    raise ValueError("材质分层缺失或未恢复正常光照")
            coverage = row["coverage"]
            if (coverage["size"] != 1024 or coverage["sha256"] != planes["depth"][1]
                    or len(coverage["layers"]) != 4):
                raise ValueError("深度附件与各层记录不一致")
            for i, layer in enumerate(coverage["layers"]):
                if layout == "coast" and i < 3:
                    if layer["covered"] or layer["nearest"] != 1 or layer["sha256"] != clear:
                        raise ValueError("空级联存在非清屏深度")
                elif (not 0 < layer["covered"] <= 1024**2 or layer["sha256"] == clear
                      or not 0 <= layer["nearest"] < 1):
                    raise ValueError("有效级联丢失")
            result = (planes, layers, coverage)
            if result != reference.setdefault(key, result):
                raise ValueError("两版的场景输入、深度或 HDR 不一致")
    return [tuple(layer["covered"] for layer in coverage["layers"]) for _, _, coverage in reference.values()]


def compare(pair, device):
    """用原始帧时比较五轮，另用同配置的设备探针拆出窗口等待与阴影。"""
    header, *runs = map(json.loads, pair.read_text().splitlines())
    meta, *timed = map(json.loads, device.read_text().splitlines())
    sides = list(header["binaries"])
    if (len(sides) != 2 or header["rounds"] != 5 or not header["identical"]
            or not header["surface_all"] or header != {
                k: v for k, v in meta.items() if k not in ("phases", "shadow_labels")}):
        raise ValueError("计时探针和正式配对配置不一致")
    order = [(i, name) for i in range(1, 6) for name in (sides if i % 2 else reversed(sides))]
    samples = coast_trace.analyze(device, device=True)
    for rows in (runs, timed):
        if [(r["round"], r["side"]) for r in rows if "round" in r] != order:
            raise ValueError("短测换序或轮次不符")
    values = {}
    for side in sides:
        a, b = [[r for r in rows if r["side"] == side] for rows in (runs, timed)]
        if a[0] != b[0] or "rgba_sha256" not in a[0]:
            raise ValueError("独立探针的画面不同")
        stats = []
        for r, t in zip(a[1:], b[1:], strict=True):
            if (r["device"] != t["device"] or r["shadow_work"] != t["shadow_work"]
                    or len(r["frame_us"]) != 100 or "gpu" in r):
                raise ValueError("短测设备、投影工作或帧数改变")
            stats.append(frame_stats(r["frame_us"]))
        values[side] = dict(p99_us=[s["p99_us"] for s in stats],
                            late=sum(s["late"] for s in stats))
        for label, col in [("acquire_ns", meta["phases"].index("acquire")),
                           ("gpu_ns", -4), ("cascades_ns", -3)]:
            values[side][label] = [median(v[col] for _, v in samples[side][i:i+100])
                                   for i in range(0, 500, 100)]
    return values


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path, help="采集目录，或核验用的两版交替短测文件")
    mode = p.add_mutually_exclusive_group(required=True)
    mode.add_argument("--exe", type=Path)
    mode.add_argument("--verify", type=Path, nargs=2, help="按基线、候选传入两份 depth.jsonl")
    mode.add_argument("--compare", type=Path, help="传入同一配对的 profile.jsonl")
    p.add_argument("--surface", type=Path)
    p.add_argument("--layout", choices=["coast", "terraces", "interleaved"])
    p.add_argument("--count", type=int, choices=[20736, 24336])
    args = p.parse_args()
    if args.exe:
        if not all((args.surface, args.layout, args.count)):
            p.error("采集需要材质、布局和数量")
        capture(args.path, args.exe, args.surface, args.layout, args.count)
    elif args.compare:
        a, b = compare(args.path, args.compare).values()
        for k in ("p99_us", "acquire_ns", "gpu_ns", "cascades_ns"):
            unit = 1e3 if k == "p99_us" else 1e6
            print(k, "五轮中位 ms", median(a[k])/unit, median(b[k])/unit,
                  "配对变化 % 和改善轮数", comparison(a[k], b[k]))
        print("超期帧", a["late"], b["late"])
    else:
        print("四相位每层非清屏纹素", verify(args.path, args.verify))
