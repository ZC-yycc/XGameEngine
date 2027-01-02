"""固定相机运动与海岸材质，用不同帧数和线程数重放同一相位。只比图，不计时。"""
import argparse
import hashlib
import json
import os
import re
import struct
from itertools import product
from math import isfinite
from pathlib import Path
from unittest.mock import patch

import run
import window_shadows as shots
from parallel import check_workers, digest

PLANES = ("frame", "instances", "casters", "depth", "hdr")
LAYERS = ("lit", "base", "normals", "metallic", "roughness", "ambient", "direct", "open", "restored")
KEYS = {f"{s}-{f}" for s in shots.SIZES for f in shots.PHASES}


def plane_sizes(count, key):
    size = int(key.split("-")[0])
    if key not in KEYS or not size:
        raise ValueError("需要带方向光阴影的回读相位")
    return dict(zip(PLANES, (None, (count + 1)*96, (count + 1)*64, size*size*16,
                             1280*720*8), strict=True))


def planes(folder, count, key):
    result = {}
    for tag, length in plane_sizes(count, key).items():
        path = folder / f"{count}-{key}.{tag}"
        actual = path.stat().st_size
        if (length is not None and actual != length) or actual == 0 or actual % 16:
            raise ValueError(f"{tag} 字节数异常 {actual}")
        result[tag] = [actual, digest(path)]
    return result


def depth_coverage(path, size):
    """按投影顺序统计小于清屏值 1 的深度纹素，不据此决定是否跳过绘制。"""
    stride = size * size * 4
    if size <= 0 or path.stat().st_size != 4 * stride:
        raise ValueError("级联深度尺寸错误")
    layers = []
    whole = hashlib.sha256()
    with path.open("rb") as stream:
        for _ in range(4):
            data = stream.read(stride)
            whole.update(data)
            covered = 0
            nearest = 1.0
            for z, in struct.iter_unpack("<f", data):
                if not 0 <= z <= 1:
                    raise ValueError("阴影深度超出范围")
                if z < 1:
                    covered += 1
                    nearest = min(nearest, z)
            layers.append(dict(sha256=hashlib.sha256(data).hexdigest(), covered=covered, nearest=nearest))
    return dict(sha256=whole.hexdigest(), size=size, layers=layers)


def cascade_coverage(path, row):
    """对照同一相位的帧参数与深度图，在实窗场景的世界 Z 轴上投影光源裁剪体。"""
    size = int(row["key"].split("-")[0])
    frame = path.with_suffix(".frame").read_bytes()
    planes = row["planes"]
    if (len(frame) != 1008 or [len(frame), hashlib.sha256(frame).hexdigest()] != planes["frame"]):
        raise ValueError("光照帧参数与记录不符")
    result = depth_coverage(path, size)
    if [path.stat().st_size, result["sha256"]] != planes["depth"]:
        raise ValueError("深度文件与记录不符")
    # Frame 中 light_view_proj 前有视图矩阵、眼点、环境、九个 SH 向量和天空参数。
    # 对列主序的正交矩阵 [A,t]，逆矩阵第三行是前两列的叉积除以行列式。
    for i, layer in enumerate(result["layers"]):
        m = struct.unpack_from("<16f", frame, 256 + 64*i)
        if m[3::4] != (0, 0, 0, 1) or not all(map(isfinite, m)):
            raise ValueError("需要有限的正交投影")
        cross = (m[1]*m[6] - m[2]*m[5], m[2]*m[4] - m[0]*m[6], m[0]*m[5] - m[1]*m[4])
        det = sum(v*m[8+j] for j, v in enumerate(cross))
        if not det:
            raise ValueError("投影矩阵不可逆")
        depths = [sum(v*(p[j]-m[12+j]) for j, v in enumerate(cross))/det
                  for p in product((-1, 1), (-1, 1), (0, 1))]
        layer["world_z"] = [min(depths), max(depths)]
    return result


def hdr_delta(left, right):
    """保留半精度编码和实际值，可辨别相邻可表示值跨过显示量化边界的情况。"""
    a, b = left.read_bytes(), right.read_bytes()
    if len(a) != 1280*720*8 or len(b) != len(a):
        raise ValueError("HDR 回读尺寸错误")
    pixels = []
    for base in range(0, len(a), 4096):
        if a[base:base+4096] == b[base:base+4096]:
            continue
        for offset in range(base, min(base + 4096, len(a)), 2):
            if a[offset:offset+2] == b[offset:offset+2]:
                continue
            bits = [struct.unpack_from("<H", x, offset)[0] for x in (a, b)]
            values = [struct.unpack_from("<e", x, offset)[0] for x in (a, b)]
            pixels.append([offset//8 % 1280, offset//8//1280, "RGBA"[offset//2 % 4], bits, values])
    return dict(hashes=[digest(left), digest(right)], pixels=pixels)


def display_transfer(hdr, rgba, row, tables):
    """在海岸实窗的单位曝光、无曲线设置下，按同一设备测得的阈值重建整张 RGBA。"""
    from bisect import bisect_right

    if ([t["format"] for t in tables] != ["Rgba8UnormSrgb", "Bgra8UnormSrgb"]
            or any(t["gpu"] not in row["device"] or t["backend"] not in row["device"]
                   or t["count"] < 0x3c01 for t in tables)):
        raise ValueError("显示转换表与采集设备不符")
    starts = tables[0]["thresholds"]
    if (starts != tables[1]["thresholds"] or len(starts) != 256 or starts != sorted(set(starts))
            or starts[0] != 0 or starts[-1] > 0x3c00):
        raise ValueError("显示转换表不一致或缺少色阶")
    if (len(hdr) != 1280*720*8 or len(rgba) != 1280*720*4
            or hashlib.sha256(hdr).hexdigest() != row["planes"]["hdr"][1]
            or hashlib.sha256(rgba).hexdigest() != row["rgba_sha256"][row["key"]]):
        raise ValueError("HDR 或窗口图像不属于指定的同一帧")
    # 只映射非负半精度数到 1。负数和超白在无符号目标处分别饱和为 0、255。
    lut = bytes(bisect_right(starts, i)-1 for i in range(0x3c01))
    expected = bytearray(b"\xff") * len(rgba)
    clipped = [0, 0, 0]
    for i, pixel in enumerate(struct.iter_unpack("<4H", hdr)):
        for channel in range(3):
            bits = pixel[channel]
            if bits & 0x7fff >= 0x7c00:
                raise ValueError("线性颜色出现非有限值")
            if bits & 0x8000:
                bits = 0
            if bits > 0x3c00:
                bits = 0x3c00
                clipped[channel] += 1
            expected[i*4+channel] = lut[bits]
    errors = [sum(a != b for a, b in zip(rgba[i::4], expected[i::4])) for i in range(4)]
    return dict(key=row["key"], plan=row["plan"], hdr=row["planes"]["hdr"][1],
                rgba=row["rgba_sha256"][row["key"]], rebuilt=hashlib.sha256(expected).hexdigest(),
                over_white=clipped, mismatches=errors)


def check_transfers(source, table):
    tables = list(map(json.loads, table.read_text(encoding="utf8").splitlines()))
    for i, row in enumerate(map(json.loads, source.read_text(encoding="utf8").splitlines())):
        count, *_, frames = row["plan"].split()
        threads = int(row["device"].split("threads=")[-1])
        name = f"{i}-{row['program']}-{frames}-{threads}"
        if "checkpoints" in row:
            for result in checkpoint_transfers(source.parent / name, row, tables):
                yield {**result, "transfer_sha256": digest(table)}
            continue
        base = source.parent / name / f"{count}-{row['key']}"
        result = display_transfer(base.with_suffix(".hdr").read_bytes(), base.with_suffix(".rgba").read_bytes(),
                                  row, tables)
        yield {**result, "transfer_sha256": digest(table)}


def checkpoint_transfers(folder, row, tables):
    """同一对线性和显示颜色只重建一次。先验证每帧六份数据与原记录对应。"""
    checkpoint_changes(row)
    series, paths = timeline(folder, row, row["checkpoints"]["interval"])
    if series != row["checkpoints"]:
        raise ValueError("同姿态原始文件与记录不符")
    pairs = {}
    for entry in series["samples"]:
        h = entry["hashes"]
        pairs.setdefault((h["hdr"], h["rgba"]), []).append(entry["frame"])
    for (hdr, rgba), frames in pairs.items():
        sample = {**row, "planes": {**row["planes"], "hdr": [1280*720*8, hdr]},
                  "rgba_sha256": {**row["rgba_sha256"], row["key"]: rgba}}
        result = display_transfer(paths[hdr].read_bytes(), paths[rgba].read_bytes(), sample, tables)
        yield {**result, "frames": frames}


def timeline(folder, row, interval):
    count = int(row["plan"].split()[0])
    sizes = plane_sizes(count, row["key"])
    sizes.update(frame=row["planes"]["frame"][0], rgba=1280*720*4)
    states = {}
    samples = []
    files = (folder / f"{count}-3.checkpoints").read_text(encoding="utf8")
    for sample in map(json.loads, files.splitlines()):
        if set(sample["files"]) != set(sizes):
            raise ValueError("姿态分量不完整")
        values = {}
        for name, size in sizes.items():
            file = sample["files"][name]
            if not re.fullmatch(r"[0-9a-f]{64}\."+name, file):
                raise ValueError("姿态文件名不符")
            if file not in states:
                path = folder / file
                if path.stat().st_size != size:
                    raise ValueError("姿态文件长度不符")
                states[file] = digest(path)
            values[name] = states[file]
        samples.append(dict(frame=sample["frame"], hashes=values))
    return dict(interval=interval, samples=samples), {sha: folder / name for name, sha in states.items()}


def checkpoint_changes(row):
    if "key" not in row or "planes" not in row:
        raise ValueError("姿态探针未指定")
    count, mode, _, _, warm, frames = map(int, row["plan"].split())
    key = row["key"]
    interval = row["checkpoints"]["interval"]
    if (key not in {f"1024-{i}" for i in range(4)} or mode != 3 or count <= 0
            or type(interval) is not int or interval < 4):
        raise ValueError("姿态采集参数不符")
    phase = int(key.split("-")[1])
    end = warm + frames
    expected = [*range(phase, end, interval), end + phase]
    samples = row["checkpoints"]["samples"]
    if len(expected) < 3 or [s["frame"] for s in samples] != expected:
        raise ValueError("姿态采集有遗漏或错位")
    final = {tag: pair[1] for tag, pair in row["planes"].items()}
    final["rgba"] = row["rgba_sha256"][key]
    if samples[-1]["hashes"] != final:
        raise ValueError("姿态末帧与正式回读不符")
    changed = {}
    for sample in samples:
        record = sample["hashes"]
        if set(record) != set(final) or any(not re.fullmatch("[0-9a-f]{64}", v) for v in record.values()):
            raise ValueError("姿态摘要格式不符")
        for tag, value in record.items():
            if value != samples[0]["hashes"][tag]:
                changed.setdefault(tag, []).append(sample["frame"])
    return changed


def capture(root, exe, surface, count, trials, key, layers=False, final_hdr=False, checkpoint_interval=None):
    if checkpoint_interval is not None:
        if (key not in {f"1024-{i}" for i in range(4)} or checkpoint_interval < 4
                or any(24 + n <= checkpoint_interval + int(key[-1]) for n, _ in trials)):
            raise ValueError("需要 1024 阴影和至少两次帧内姿态采集")
    if final_hdr and (key or layers):
        raise ValueError("尾帧读回不能与中途探针或分层回放混用")
    if layers and not key:
        raise ValueError("分层回放需要指定阴影尺寸和相位")
    root.mkdir(parents=True)
    binary = digest(exe)
    material = shots.surface_digest(surface)
    with patch.dict(run.PROGRAMS, xgc=exe.resolve()), patch.dict(os.environ), (
            root / "probe.jsonl").open("x", encoding="utf8", newline="\n") as out:
        os.environ.pop("XGC_GRID_TRACE", None)
        os.environ.pop("XGC_GRID_DEVICE", None)
        os.environ.pop("XGC_GRID_PROBE", None)
        os.environ.pop("XGC_GRID_LAYERS", None)
        os.environ.pop("XGC_GRID_FINAL_HDR", None)
        if final_hdr:
            os.environ["XGC_GRID_FINAL_HDR"] = "1"
        if key:
            os.environ["XGC_GRID_PROBE"] = key
        if layers:
            os.environ["XGC_GRID_LAYERS"] = "1"
        for i, (n, threads) in enumerate(trials):
            if digest(exe) != binary or shots.surface_digest(surface) != material:
                raise ValueError("程序或测试材质变化")
            folder = root / f"{i}-{exe.stem}-{n}-{threads}"
            plan = shots.plan(count, n)
            report = run.run(folder, "xgc", plan, 380, threads, surface=surface,
                             checkpoint_interval=checkpoint_interval)
            if digest(exe) != binary or shots.surface_digest(surface) != material:
                raise ValueError("程序或测试材质变化")
            workers = json.loads((folder / f"{count}-3.workers").read_text())
            check_workers(f"{count}-3", workers, threads, n)
            images = {k: digest(folder / f"{count}-{k}.rgba") for k in sorted(KEYS)}
            row = dict(program=exe.stem, sha256=binary, surface_sha256=material,
                       plan=plan, device=report["device"], rgba_sha256=images)
            if layout := os.environ.get("XGC_GRID_LAYOUT"):
                actual, steps = json.loads((folder / f"{count}-3.cascades").read_text())
                if actual != layout:
                    raise ValueError("场景布局不匹配")
                shots.check_cascades(layout, steps, count, n)
                row.update(layout=layout, shadow_work=steps)
            if key:
                row.update(key=key, planes=planes(folder, count, key))
            if checkpoint_interval is not None:
                row["checkpoints"], _ = timeline(folder, row, checkpoint_interval)
                checkpoint_changes(row)
            if final_hdr:
                file = folder / f"{count}-4096-3.hdr"
                if file.stat().st_size != 1280*720*8:
                    raise ValueError("尾帧颜色尺寸错误")
                row["final_hdr"] = ["4096-3", file.stat().st_size, digest(file)]
            if layers:
                row["layers"] = {}
                for layer in LAYERS:
                    file = folder / f"{count}-{key}.{layer}"
                    if file.stat().st_size != 1280*720*8:
                        raise ValueError(f"{layer} 颜色尺寸错误")
                    row["layers"][layer] = digest(file)
            print(json.dumps(row, separators=(",", ":")), file=out, flush=True)
            print("回读", n, threads, images[key or "512-0"], flush=True)


def compare(source, reference):
    meta, *trials = map(json.loads, reference.read_text(encoding="utf8").splitlines())
    count = meta["bodies"]
    rows = list(map(json.loads, source.read_text(encoding="utf8").splitlines()))
    if not rows:
        raise ValueError("没有诊断记录")
    first = rows[0]
    shots_by_side = [t for t in trials if "rgba_sha256" in t]
    if len(meta["binaries"]) == 1 and not meta["surface_all"]:
        # 光照实现可能有意改变无投影画面。此时用相同程序、设备和材质的完整五轮短测。
        name = first["program"]
        runs = [r for r in trials if "round" in r]
        if (meta["binaries"] != {name: first["sha256"]} or not meta["identical"]
                or not meta.get("surface_sha256") or meta["plan"] != shots.plan(count)
                or meta["rounds"] < 5 or len(shots_by_side) != 1 or shots_by_side[0]["side"] != name
                or set(shots_by_side[0]["rgba_sha256"]) != KEYS
                or [r["round"] for r in runs] != list(range(1, meta["rounds"]+1))
                or any(r["side"] != name or len(r["frame_us"]) != 100 or r["device"] != first["device"]
                       for r in runs) or any(r["device"] != first["device"] for r in rows)):
            raise ValueError("单程序对照要求同版本、同设备、同材质且有完整短测")
        reference_images = shots_by_side[0]["rgba_sha256"]
    elif shots.filter_pair(meta):
        # 两种过滤有意改变阴影，复现诊断只能使用被测程序自己的正式画面。
        if (first["program"] not in meta["binaries"] or len(shots_by_side) != 2
                or {r["side"] for r in shots_by_side} != set(meta["binaries"])
                or any(set(r["rgba_sha256"]) != KEYS for r in shots_by_side)):
            raise ValueError("缺少同程序阴影过滤对照")
        reference_images = next(r["rgba_sha256"] for r in shots_by_side if r["side"] == first["program"])
    else:
        refs = [t["rgba_sha256"] for t in shots_by_side]
        if (not meta["identical"] or not meta["surface_all"] or len(refs) != len(meta["binaries"])
                or not refs or set(refs[0]) != KEYS or any(r != refs[0] for r in refs)):
            raise ValueError("短测对照不一致")
        reference_images = refs[0]
    if "final_hdr" in first and first["program"] not in meta["binaries"]:
        raise ValueError("尾帧诊断需要对应的正式实窗程序")
    if meta["binaries"].get(first["program"], first["sha256"]) != first["sha256"]:
        raise ValueError("与短测同名的程序内容发生变化")
    changes = []
    for row in rows:
        frames = int(row["plan"].split()[-1])
        if meta.get("layout") != row.get("layout"):
            raise ValueError("分层诊断的场景布局与对照不符")
        if "layout" in row:
            shots.check_cascades(row["layout"], row["shadow_work"], count, frames)
        if (row["sha256"] != first["sha256"] or row["program"] != first["program"]
                or row["surface_sha256"] != meta["surface_sha256"]
                or frames < 1 or row["plan"] != shots.plan(count, frames)
                or row["device"].rsplit(" threads=", 1)[0] != first["device"].rsplit(" threads=", 1)[0]
                or set(row["rgba_sha256"]) != KEYS or row.get("key") != first.get("key")
                or ("key" in row) != ("planes" in row) or ("layers" in row) != ("layers" in first)):
            raise ValueError("诊断输入或回读不一致")
        changed = []
        if ("final_hdr" in row) != ("final_hdr" in first):
            raise ValueError("尾帧诊断模式不一致")
        if "final_hdr" in row:
            name, size, sha = row["final_hdr"]
            if ("key" in row or name != "4096-3" or size != 1280*720*8 or len(sha) != 64
                    or any(c not in "0123456789abcdef" for c in sha)):
                raise ValueError("尾帧回读格式错误")
            if row["final_hdr"] != first["final_hdr"]:
                changed.append("final_hdr")
        if "key" in first:
            if first["key"] not in KEYS or set(row["planes"]) != set(PLANES):
                raise ValueError("场景中间结果不完整")
            for k, expected in plane_sizes(count, row["key"]).items():
                length, sha = row["planes"][k]
                if (length <= 0 or length % 16 or length != first["planes"][k][0]
                        or (expected is not None and length != expected) or len(sha) != 64):
                    raise ValueError("场景中间结果与工作量不符")
            changed = [k for k in PLANES if row["planes"][k] != first["planes"][k]]
        if ("checkpoints" in row) != ("checkpoints" in first):
            raise ValueError("姿态探针模式不一致")
        if "checkpoints" in row:
            if row["checkpoints"]["interval"] != first["checkpoints"]["interval"]:
                raise ValueError("姿态探针间隔不一致")
            changed.extend(f"repeat-{tag}" for tag in checkpoint_changes(row))
        if "layers" in row:
            layers = row["layers"]
            if ("planes" not in row or set(layers) != set(LAYERS)
                    or any(len(d) != 64 for d in layers.values())
                    or len({layers[k] for k in LAYERS[1:-1]}) != len(LAYERS) - 2):
                raise ValueError("材质和光照分层回放缺失或重复")
            changed.extend(k for k in LAYERS if layers[k] != first["layers"][k])
            for k in ("lit", "restored"):
                if layers[k] != row["planes"]["hdr"][1]:
                    changed.append(k + "-vs-game")
        images = sorted(k for k in KEYS if row["rgba_sha256"][k] != reference_images[k])
        changes.append((frames, int(row["device"].split("threads=")[-1]), changed, images))
    return changes


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    p.add_argument("reference", type=Path, help="同一程序或两端相同作者材质的短测记录")
    p.add_argument("--exe", type=Path)
    p.add_argument("--surface", type=Path)
    p.add_argument("--key", help="采样分辨率和相位，如 512-0")
    p.add_argument("--layers", action="store_true", help="完成正式读回后重放各材质和光照分量")
    p.add_argument("--final-hdr", action="store_true", help="16 张画面全部呈现后仅读最后一张的场景 HDR")
    p.add_argument("--checkpoint-interval", type=int, help="每隔指定帧数回到相同姿态，读取六个分量，禁止计时")
    p.add_argument("--runs", nargs="+", help="依次指定帧数和线程，如 100/8 6000/8")
    p.add_argument("--hdr-delta", nargs=2, type=Path, help="逐通道比较这两份 HDR 读回并打印差异")
    p.add_argument("--depth-coverage", type=Path, help="逐级统计指定原始深度回读的非清屏纹素")
    p.add_argument("--srgb", type=Path, help="用本机灰阶记录及同目录原始帧核对整张显示转换")
    args = p.parse_args()
    src = args.path
    if args.exe:
        if not args.runs or not args.surface:
            p.error("采集需要场景材质和帧数线程清单")
        count = json.loads(args.reference.read_text().splitlines()[0])["bodies"]
        capture(src, args.exe, args.surface, count,
                [tuple(map(int, trial.split("/"))) for trial in args.runs], args.key, args.layers,
                args.final_hdr, args.checkpoint_interval)
        src = src / "probe.jsonl"
    results = compare(src, args.reference)
    if args.srgb:
        transfers = list(check_transfers(src, args.srgb))
        for sample in transfers:
            print(json.dumps(sample, separators=(",", ":")))
        if any(any(r["mismatches"]) for r in transfers):
            raise SystemExit("实窗颜色与本机灰阶重建不符")
    if args.depth_coverage:
        records = list(map(json.loads, src.read_text(encoding="utf8").splitlines()))
        if "key" not in records[0]:
            raise ValueError("缺少深度回读记录")
        sha = digest(args.depth_coverage)
        row = next((r for r in records if r["planes"]["depth"][1] == sha
                    and r["planes"]["frame"][1] == digest(args.depth_coverage.with_suffix(".frame"))), None)
        if row is None:
            raise ValueError("深度文件与本组记录不符")
        coverage = cascade_coverage(args.depth_coverage, row)
        print(json.dumps(coverage, separators=(",", ":")))
    if args.hdr_delta:
        delta = hdr_delta(*args.hdr_delta)
        records = list(map(json.loads, src.read_text(encoding="utf8").splitlines()))
        if "final_hdr" in records[0]:
            channels = {"final_hdr": {r["final_hdr"][2] for r in records}}
        elif "planes" in records[0]:
            channels = {"hdr": {r["planes"]["hdr"][1] for r in records}}
        else:
            raise ValueError("本组没有 HDR 读回记录")
        if "layers" in records[0]:
            channels.update({k: {r["layers"][k] for r in records} for k in LAYERS})
        if not any(set(delta["hashes"]) <= values for values in channels.values()):
            raise ValueError("HDR 文件与本组记录不符")
        print(json.dumps(delta, separators=(",", ":"), allow_nan=False))
    for sample in results:
        print(*sample)
    if any(planes_changed or images for _, _, planes_changed, images in results):
        raise SystemExit(1)
