"""每个姿态独立运行。先比较工作量和全部回读，再判断级联是否只执行了清屏。"""
import argparse
import hashlib
import json
import os
import struct
from pathlib import Path
from statistics import median
from unittest.mock import patch

import caster_counts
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
    filtering = shots.filter_pair(header)
    if (not (header["identical"] or filtering) or not header["surface_all"] or header["rounds"] != 5
            or len(names) != 2 or len(set(header["binaries"].values())) != 2
            or len(paths) != 2 or header["plan"] != shots.plan(count)):
        raise ValueError("需要两份使用相同材质的交替短测记录")
    images = {r["side"]: r["rgba_sha256"] for r in data if "rgba_sha256" in r}
    if set(images) != set(names) or any(set(value) != probe.KEYS for value in images.values()):
        raise ValueError("正式回读缺失")
    changed = {k for k in probe.KEYS if images[names[0]][k] != images[names[1]][k]}
    expected_changes = {k for k in probe.KEYS if not k.startswith("0-")} if filtering else set()
    if changed != expected_changes:
        raise ValueError("变化必须局限于显式过滤对照的有阴影图像")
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
            other, passes, depth = reference.setdefault(key, (planes, layers, coverage))
            changed_planes = {k for k in planes if planes[k] != other[k]}
            altered = filtering and side == names[1]
            if coverage != depth or changed_planes != ({"hdr"} if altered else set()):
                raise ValueError("两版的场景输入、深度或 HDR 不符")
            if key == KEYS[0]:
                changed_passes = {k for k in layers if layers[k] != passes[k]}
                if changed_passes != ({"lit", "direct", "restored"} if altered else set()):
                    raise ValueError("分层变化必须局限于开启阴影的直接光")
            elif layers != passes:
                raise ValueError("两版额外分层不一致")
    return [tuple(layer["covered"] for layer in coverage["layers"]) for _, _, coverage in reference.values()]


def row_major(data, name, n):
    """按逻辑行号恢复原平台的主实例与投影矩阵，包含第一个模型的接影墙。"""
    cols, rows = shots.GRIDS[n]
    if name not in ("instances", "casters") or len(data) != (n+1) * (96 if name == "instances" else 64):
        raise ValueError("缺少模型、主实例或投射体")
    groups = [[0], [], []]
    for slot in range(n):
        i = slot % rows * cols + slot // rows
        groups[i % 3].append(i // 3 + int(i % 3 == 0))
    result = bytearray(len(data))
    offset = 0
    for group in groups:
        for stride in ((16, 80) if name == "instances" else (64,)):
            for src, dst in enumerate(group):
                a = offset + src * stride
                b = offset + dst * stride
                result[b:b+stride] = data[a:a+stride]
            offset += len(group) * stride
    return result


def check_order(folder, reference, group_size):
    """用完整投射平台的原始摘要交叉检查列优先探针，归档时保留重排前后的摘要。"""
    baseline = list(map(json.loads, reference.read_text().splitlines()))
    views = list(map(json.loads, (folder / "depth.jsonl").read_text().splitlines()))
    result = []
    for key, old, row in zip(KEYS, baseline, views, strict=True):
        count = int(row["plan"].split()[0])
        if (old["layout"] != "terraces" or row["layout"] != "interleaved"
                or row["key"] != key or row["plan"] != shots.plan(count)
                or any(old[k] != row[k] for k in ("plan", "device", "key", "surface_sha256",
                                                  "coverage", "rgba_sha256"))
                or old.get("layers") != row.get("layers")):
            raise ValueError("交错前后的场景、图像或运动相位不同")
        planes = dict(row["planes"])
        base = folder / key / f"0-{row['program']}-100-8"
        frame = (base / f"{count}-{key}.frame").read_bytes()
        if [len(frame), hashlib.sha256(frame).hexdigest()] != planes["frame"]:
            raise ValueError("原始光照参数与采集记录不一致")
        for name in ("instances", "casters"):
            raw = (base / f"{count}-{key}.{name}").read_bytes()
            if [len(raw), hashlib.sha256(raw).hexdigest()] != planes[name]:
                raise ValueError("交错回读字节与本次采集不匹配")
            planes[name] = [len(raw), hashlib.sha256(row_major(raw, name, count)).hexdigest()]
            if name == "casters":
                layers = caster_counts.predict(frame, raw, count, group_size)
                submitted = sum(n for layer in layers for n, _ in layer)
                calls = sum(n > 0 for layer in layers for n, _ in layer)
                work(row["shadow_work"], row["layout"], count, 100, [calls, 4*(count+1)-submitted])
        if old["planes"] != planes:
            raise ValueError("按行恢复后的投射体、实例或渲染目标不同")
        result.append(dict(key=key, program=row["sha256"], source=row["planes"], restored=planes,
                           group_size=group_size, layers=layers))
    return result


def sweep(folder):
    """核对同次正式探针记录后再离线试算，防止混入别的布局或程序。"""
    views = list(map(json.loads, (folder / "depth.jsonl").read_text().splitlines()))
    first = views[0]
    for key, row in zip(KEYS, views, strict=True):
        n = int(row["plan"].split()[0])
        if (key != row["key"] or row["plan"] != shots.plan(n)
                or any(row[k] != first[k] for k in ("program", "sha256", "surface_sha256",
                                                    "layout", "plan", "device"))):
            raise ValueError("分段试算必须使用同一场景的四相位记录")
        base = folder / key / f"0-{row['program']}-100-8"
        raw = {}
        for name in ("frame", "casters"):
            data = (base / f"{n}-{key}.{name}").read_bytes()
            if [len(data), hashlib.sha256(data).hexdigest()] != row["planes"][name]:
                raise ValueError("试算数据与回读摘要不同")
            raw[name] = data
        counts = caster_counts.sweep(raw["frame"], raw["casters"], n)
        yield dict(layout=row["layout"], program=row["sha256"], key=key,
                   source={k: row["planes"][k] for k in raw}, **counts)


def tail_summary(samples, meta):
    """每个独立进程按帧时取最慢五帧。按相对本进程各阶段中位数的耗时增量计数。"""
    phases = meta["phases"]
    shadow = meta["shadow_labels"]
    if len(samples) != 500:
        raise ValueError("慢帧定位需要五轮各 100 帧")
    slow = []
    peaks = {}
    for start in range(0, 500, 100):
        batch = samples[start:start+100]
        # 同一帧保留原始 CPU 与设备时钟记录，避免将不同帧的尖峰相加。
        tail = sorted(batch, key=lambda r: r[0])[-5:]
        slow.extend(tail)
        for labels, offset in ((phases, 0), (shadow, len(phases))):
            indices = range(offset, offset+len(labels))
            typical = {i: median(v[i] for _, v in batch) for i in indices}
            for _, v in tail:
                i = max(indices, key=lambda j: v[j]-typical[j])
                k = (offset, labels[i-offset])
                peaks[k] = peaks.get(k, 0) + 1

    def summary(rows):
        columns = {label: phases.index(label) for label in ("acquire", "shadows")}
        for label in ("bounds", "targets"):
            columns[label] = len(phases)+shadow.index(label)
        columns["gpu_cascades"] = -3
        return {k: median(v[i] for _, v in rows) for k, i in columns.items()}

    return dict(total=summary(samples), slow=summary(slow),
                phases={k: v for (offset, k), v in peaks.items() if not offset},
                shadow={k: v for (offset, k), v in peaks.items() if offset})


def compare(pair, device):
    """用原始帧时比较五轮，另用同配置的设备探针拆出窗口等待与阴影。"""
    header, *runs = map(json.loads, pair.read_text().splitlines())
    meta, *timed = map(json.loads, device.read_text().splitlines())
    sides = list(header["binaries"])
    if (len(sides) != 2 or header["rounds"] != 5
            or not (header["identical"] or shots.filter_pair(header))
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
                            tail=tail_summary(samples[side], meta),
                            late=sum(s["late"] for s in stats))
        # 阴影目标阶段包含本帧的级联剔除及可见索引更新，不能把整段都算作纯几何运算。
        for label, col in [("acquire_ns", meta["phases"].index("acquire")),
                           ("shadows_ns", meta["phases"].index("shadows")),
                           ("bounds_ns", len(meta["phases"]) + meta["shadow_labels"].index("bounds")),
                           ("targets_ns", len(meta["phases"]) + meta["shadow_labels"].index("targets")),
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
    mode.add_argument("--order", type=Path, nargs=2, help="交错采集目录与原平台分层文件，输出摘要到 path")
    mode.add_argument("--sweep", type=Path, nargs="+", help="在各采集目录按六档分段试算判定次数")
    p.add_argument("--group-size", type=int, choices=[8, 1024], help="交错夹具离线验算的组大小")
    p.add_argument("--surface", type=Path)
    p.add_argument("--layout", choices=["coast", "terraces", "interleaved"])
    p.add_argument("--count", type=int, choices=[20736, 24336])
    args = p.parse_args()
    if args.exe:
        if not all((args.surface, args.layout, args.count)):
            p.error("采集需要材质、布局和数量")
        capture(args.path, args.exe, args.surface, args.layout, args.count)
    elif args.order or args.sweep:
        if args.order:
            if not args.group_size:
                p.error("--order 需要明确提供 --group-size")
            records = check_order(*args.order, args.group_size)
        else:
            records = [r for folder in args.sweep for r in sweep(folder)]
        with args.path.open("x", encoding="utf8", newline="\n") as output:
            for record in records:
                print(json.dumps(record, separators=(",", ":")), file=output)
    elif args.compare:
        a, b = compare(args.path, args.compare).values()
        for k in ("p99_us", "acquire_ns", "shadows_ns", "bounds_ns", "targets_ns", "gpu_ns", "cascades_ns"):
            unit = 1e3 if k == "p99_us" else 1e6
            print(k, "五轮中位 ms", median(a[k])/unit, median(b[k])/unit,
                  "配对变化 % 和改善轮数", comparison(a[k], b[k]))
        print("超期帧", a["late"], b["late"])
        print("各阶段中位 ns、慢帧中位 ns、最大增量次数", a["tail"], b["tail"])
    else:
        print("四相位每层非清屏纹素", verify(args.path, args.verify))
