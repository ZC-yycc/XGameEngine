"""转向实窗墙面采样。几何可见性独立给出，只在其后读取实际阴影深度。"""
import argparse
import hashlib
import json
import math
import struct
from functools import lru_cache
from pathlib import Path
from statistics import median

import coast_turn

BASE = Path(__file__).resolve().parents[1]/"evidence"
WIDTH, HEIGHT, SIZE = 1920, 1080, 1024


def project(matrix, point):
    clip = [sum(matrix[4*j+i]*x for j, x in enumerate((*point, 1))) for i in range(4)]
    if clip[3] <= 0 or not all(map(math.isfinite, clip)):
        raise ValueError("投影位于相机背面或非有限")
    return [v/clip[3] for v in clip[:3]]


def screen(matrix, point):
    x, y, _ = project(matrix, point)
    return math.floor((x+1)*WIDTH/2), math.floor((1-y)*HEIGHT/2)


def taps(u, v, size):
    """纹素中心在半整数位置，越过边界时重复边界纹素。"""
    def axis(p):
        t = p*size - .5
        i = math.floor(t)
        return [(min(size-1, max(0, j)), 1-abs(t-j)) for j in (i, i+1)]
    return [(x, y, a*b) for y, b in axis(v) for x, a in axis(u)]


def footprint(frame, point, size=SIZE):
    """按 scene_shading.wgsl 的视线切分与混合计算各层四个深度比较位置。"""
    splits = frame[128:132]
    forward = frame[132:135]
    softness, blend, _, bias = frame[140:144]
    if (len(frame) != 144 or not all(map(math.isfinite, frame)) or frame[135] != 4
            or softness != 0 or not 0 <= blend < 1 or bias <= 0
            or not 0 < splits[0] < splits[1] < splits[2] < splits[3]
            or min(frame[136:140]) <= 0):
        raise ValueError("需要四级方向光、有效深度偏置及双线性比较过滤")
    z = sum((v-eye)*n for v, eye, n in zip(point, frame[16:19], forward, strict=True))
    first = next((i for i in range(3) if z <= splits[i]), 3)

    def layer(i):
        x, y, d = project(frame[64+i*16:80+i*16], point)
        if abs(x) > 1 or abs(y) > 1 or not 0 <= d <= 1:
            return None
        return i, d, bias*frame[136+i], taps(.5+.5*x, .5-.5*y, size)

    a = layer(first)
    band = splits[first]*blend
    if first < 3 and band > 0 and z > splits[first]-band:
        b = layer(first+1)
        if b:
            t = min(1, (z-(splits[first]-band))/max(band, 1e-5))
            return ([(a, 1-t)] if a else []) + [(b, t)]
    return [(a, 1)] if a else []


def darkening(layers, values):
    """使用 N·L 在 [0,1] 两端的偏置，给出阴影遮挡系数范围，不预测显示码值。"""
    low = high = 0.
    for ((_, depth, bias, coords), weight), row in zip(layers, values, strict=True):
        if len(row) != 4 or not all(0 <= value <= 1 for value in row):
            raise ValueError("四个邻近纹素必须有有效深度")
        def shade(scale):
            lit = sum(w for (_, _, w), d in zip(coords, row, strict=True) if depth-bias*scale < d)
            return 1 - (lit + .5*lit*(1-lit))
        low += weight*shade(3)
        high += weight*shade(1)
    return low, high


def nearest_bounds(layers, values):
    """仅比较各层距离最近的纹素。等距时保留所有可能性，不假定设备如何舍入。"""
    low = high = 0.
    for ((_, depth, bias, coords), weight), row in zip(layers, values, strict=True):
        largest = max(w for _, _, w in coords)
        closest = [d for (_, _, w), d in zip(coords, row, strict=True) if w == largest]
        low += weight * (depth-3*bias >= max(closest))
        high += weight * (depth-bias >= min(closest))
    return low, high


def unpack(data):
    if len(data) != 1008:
        raise ValueError("光照帧参数长度不符")
    return struct.unpack_from("<144f", data)


def read_lines(path):
    return list(map(json.loads, path.read_text(encoding="utf8").splitlines()))


def extract(folder, previous, count, output):
    poses = json.loads((folder/"frames.json").read_text())
    recorded = json.loads((BASE/"root-slots"/f"poses-{count}.jsonl").read_text())
    if poses != dict(recorded, side=poses["side"], binary=poses["binary"]):
        raise ValueError("240 帧画面、相机、投射工作量或程序配置变化")
    proof = folder/"visibility.jsonl"
    center = BASE/"root-slots"/f"rays-{count}.jsonl"
    colors = BASE/"caster-depth"/f"images-{count}.jsonl"
    coast_turn.verify_visibility(proof, colors)
    coast_turn.wall_coverage(proof, center)
    geometry = read_lines(proof)
    images = read_lines(colors)
    cameras = [row["view_proj"] for row in geometry]

    @lru_cache(maxsize=6)
    def rgba(i, before):
        data = ((previous if before else folder)/f"turn-{i}.rgba").read_bytes()
        if (len(data) != WIDTH*HEIGHT*4
                or hashlib.sha256(data).hexdigest() != images[i]["before" if before else "after"]):
            raise ValueError("相邻帧颜色与实测摘要不符")
        return data

    def pixel(i, point):
        if not 0 <= i < len(cameras):
            return None
        x, y = screen(cameras[i], point)
        if not (0 <= x < WIDTH and 0 <= y < HEIGHT):
            return None
        j = (y*WIDTH+x)*4
        return [x, y, *[list(rgba(i, old)[j:j+3]) for old in (True, False)]]

    rows = [poses]
    for i, record in enumerate(geometry):
        row = dict(step=i, camera=cameras[i], points=[])
        if record["clear_wall"]:
            frame = (folder/f"wall-{i}.frame").read_bytes()
            depth = (folder/f"wall-{i}.depth").read_bytes()
            params = unpack(frame)
            if len(depth) != SIZE*SIZE*4*4:
                raise ValueError("需要四层完整的 Depth32Float 图")
            row.update(frame=frame.hex(), depth_sha256=hashlib.sha256(depth).hexdigest())
            for xy, point, total in record["clear_wall"]:
                samples = [pixel(k, point) for k in (i-1, i, i+1)]
                if not samples[1] or samples[1][:2] != xy:
                    raise ValueError(f"几何重投影未回到原像素 {i} {xy} {samples[1]}")
                depths = [[struct.unpack_from("<f", depth, ((layer*SIZE+y)*SIZE+x)*4)[0]
                           for x, y, _ in coords] for (layer, _, _, coords), _ in footprint(params, point)]
                row["points"].append(dict(world=point, delta=total, samples=samples, depths=depths))
        rows.append(row)
    analyze(rows, count)
    with output.open("x", encoding="utf8", newline="\n") as stream:
        for row in rows:
            print(json.dumps(row, allow_nan=False, separators=(",", ":")), file=stream)


def screen_delta(sample, camera, point):
    x, y = screen(camera, point)
    if not (0 <= x < WIDTH and 0 <= y < HEIGHT):
        if sample is not None:
            raise ValueError("画面外不应有颜色读数")
        return None
    if (not sample or sample[:2] != [x, y] or len(sample) != 4 or
            any(len(rgb) != 3 or any(type(c) is not int or not 0 <= c <= 255 for c in rgb)
                for rgb in sample[2:])):
        raise ValueError("位置或 RGB 取样无效")
    return [a-b for a, b in zip(*sample[2:], strict=True)]


def analyze(rows, count):
    poses, *records = rows
    reference = json.loads((BASE/"root-slots"/f"poses-{count}.jsonl").read_text())
    if poses != dict(reference, side=poses["side"], binary=poses["binary"]):
        raise ValueError("参考序列发生变化")
    geometry = read_lines(BASE/"root-slots"/f"rays-{count}.jsonl")
    if len(records) != 240:
        raise ValueError("转向序列必须包含 240 帧")
    result = []
    for i, (row, old) in enumerate(zip(records, geometry, strict=True)):
        amount = old["wall_counts"][1][0][0]
        if (row["step"] != i or old["step"] != i or len(row["points"]) != amount
                or sum(p["delta"] for p in row["points"]) != old["wall_energy"][1][0][0]
                or len(row["camera"]) != 16 or not all(map(math.isfinite, row["camera"]))):
            raise ValueError("墙面疑点数量、码值差、帧号或相机参数发生变化")
        if not amount:
            continue
        params = unpack(bytes.fromhex(row["frame"]))
        if (len(bytes.fromhex(row["depth_sha256"])) != 32
                or struct.pack("<16f", *row["camera"]) != struct.pack("<16f", *params[:16])):
            raise ValueError("场景相机与阴影回读帧不一致")
        unique = set()
        for record in row["points"]:
            point = record["world"]
            if len(point) != 3 or not all(map(math.isfinite, point)):
                raise ValueError("墙面坐标无效")
            deltas = []
            for j, sample in zip((i-1, i, i+1), record["samples"], strict=True):
                if 0 <= j < len(records):
                    deltas.append(screen_delta(sample, records[j]["camera"], point))
                elif sample is not None:
                    raise ValueError("超出转向序列的颜色读数")
                else:
                    deltas.append(None)
            xy = screen(row["camera"], point)
            if (xy in unique or not deltas[1] or min(deltas[1]) < 0
                    or not 0 < sum(deltas[1]) == record["delta"]):
                raise ValueError("中心像素重复或不符合变暗判据")
            unique.add(xy)
            layers = footprint(params, point)
            low, high = darkening(layers, record["depths"])
            nearest = nearest_bounds(layers, record["depths"])
            adjacent = [sum(abs(c) for c in d) for d in (deltas[0], deltas[2]) if d is not None]
            result.append(dict(step=i, xy=xy, delta=record["delta"], low=low, high=high,
                               nearest=nearest, layers=[l[0] for l, _ in layers], adjacent=adjacent))
    return result


def summary(data):
    isolated = [p for p in data if p["adjacent"] == [0, 0]]
    neighbors = [p for p in data if p["low"] > .01 and p["nearest"][1] == 0]
    full = [p for p in data if p["low"] >= 1-1e-9]
    return dict(pixels=len(data), frames=len({r["step"] for r in data}),
                lower_above_one_percent=sum(r["low"] > .01 for r in data),
                upper_at_most_one_percent=sum(r["high"] <= .01 for r in data),
                neighbors_only=len(neighbors), neighbors_delta=sum(r["delta"] for r in neighbors),
                nearest_blocked=sum(p["nearest"][0] > 0 for p in data),
                full=len(full), full_delta=sum(r["delta"] for r in full),
                median_low=median(r["low"] for r in data), median_high=median(r["high"] for r in data),
                isolated=len(isolated), isolated_delta=sum(r["delta"] for r in isolated))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--count", type=int, required=True, choices=(24336, 32768))
    parser.add_argument("--extract", type=Path, nargs=2, metavar=("CURRENT", "PREVIOUS"))
    args = parser.parse_args()
    if args.extract:
        extract(*args.extract, args.count, args.path)
    print(json.dumps(summary(analyze(read_lines(args.path), args.count)), ensure_ascii=False))
