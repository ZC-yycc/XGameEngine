"""用同一相机和世界反查墙面疑点。光栅化实际深度与未施加斜率偏置的几何结果分别统计。"""
import argparse
from collections import Counter
from math import isfinite
from pathlib import Path
from statistics import median
import struct

import wall_filter as wf


def rgb_delta(a, b):
    if len(b) != 3 or any(type(x) is not int or not 0 <= x <= 255 for x in b):
        raise ValueError("读回颜色无效")
    return sum(abs(x-y) for x, y in zip(a, b, strict=True))


def surface(hit, n):
    if hit is None:
        return "sky"
    key = hit["id"]
    center, point = hit["center"], hit["position"]
    if (not 0 <= key <= n+1 or key == 1 or hit["wall"] != (key == 0)
            or len(point) != 3 or len(center) != 3 or not all(map(isfinite, center+point))):
        raise ValueError("几何命中身份异常")
    if hit["wall"]:
        if center != [0, 0, -4] or hit["model"] != 0 or abs(point[2]+4) > .10001:
            raise ValueError("墙面命中不符")
        return "wall"
    rows, cols = {24336: (117, 208), 32768: (128, 256)}[n]
    slot = key-2
    i = (slot % rows)*cols + slot//rows
    if (i % 3 != hit["model"] or (i < 284) != (center[2] > 1)
            or max(abs(a-b) for a, b in zip(center, point)) > .63):
        raise ValueError("反查动态体、模型或位置不符")
    return ("terrace" if i < 284 else "grid") + ("Cube", "Cylinder", "Sphere")[i % 3]


def tap_check(tap, coord, matrix, size, n):
    x, y = tap["uv"]
    if (x, y) != coord[:2] or not 0 <= tap["depth"] <= 1:
        raise ValueError("光空间纹素或深度不符")
    hit = tap["hit"]
    name = surface(hit, n)
    if hit:
        u, v, depth = wf.project(matrix, hit["position"])
        error = max(abs((u+1)*size/2-x-.5), abs((1-v)*size/2-y-.5))
        if not error < .01 or not abs(depth-hit["depth"]) < 1e-6:
            raise ValueError(f"光射线未落在纹素中心 {size} {error}")
    return name


def inspect(point, record, params, size, n):
    if point["xy"] != record["samples"][1][:2]:
        raise ValueError("采样位置变化")
    layers = wf.footprint(params, record["world"], size)
    if len(layers) != 1 or layers[0][0][0] != 3:
        raise ValueError("需要单独处于第四级投影的墙面")
    (_, _, _, coords), _ = layers[0]
    depths = [[tap["depth"] for tap in point["taps"]]]
    if size == 1024 and (depths != record["depths"] or point["rgb"] != record["samples"][1][3]):
        raise ValueError("1024 深度或颜色与实测不符")
    names = [tap_check(tap, coord, params[112:128], size, n)
             for tap, coord in zip(point["taps"], coords, strict=True)]
    weights = [c[2] for c in coords]
    nearest = weights.index(max(weights))
    candidates = [j for j, w in enumerate(weights) if w == weights[nearest]]
    who = names[nearest] if len(candidates) == 1 else "tie"
    low, high = wf.darkening(layers, depths)
    return dict(caster=who, nearest=wf.nearest_bounds(layers, depths), low=low, high=high,
                rgb=point["rgb"],
                difference=rgb_delta(record["samples"][1][2], point["rgb"]),
                change=rgb_delta(record["samples"][1][3], point["rgb"]))


def analyze(data, count):
    previous = wf.read_lines(wf.BASE/"coast-device-long"/f"wall-{count}.jsonl")
    wf.analyze(previous, count)
    source, *steps = previous
    head, *records = data
    if head != dict(source, binary=head["binary"], side=head["side"]):
        raise ValueError("画面或工作量变化")
    visible = {}
    rows = iter(records)
    points = []
    for i, step in enumerate(steps):
        expected = [(j, k, r) for j in range(max(0, i-1), min(240, i+2))
                    for k, r in enumerate(steps[j]["points"])]
        if not expected:
            continue
        image = next(rows, {})
        if image.get("step") != i or image["camera"] != step["camera"]:
            raise ValueError("相机或转向步号变化")
        for v, (j, k, r) in zip(image["views"], expected, strict=True):
            sample = r["samples"][i-j+1]
            if v["source"] != j or v["xy"] != sample[:2] or v["rgb"] != sample[3]:
                raise ValueError("相邻帧回读不符")
            name = surface(v["hit"], count)
            if i == j and (name != "wall" or v["hit"]["position"] != r["world"]):
                raise ValueError("没有命中原墙面交点")
            visible.setdefault((j,k), []).append(name)
        if not step["points"]:
            continue
        group = [next(rows, {}) for _ in range(3)]
        results = []
        for row, size in zip(group, (1024, 2048, 4096), strict=True):
            if (row.get("step") != i or row.get("size") != size or
                    any(len(bytes.fromhex(row[k])) != 32 for k in ("casters", "instances", "pixels"))):
                raise ValueError("读回帧号或级联尺寸不符")
            raw = bytes(row["frame"])
            if size == 1024 and raw != bytes.fromhex(step["frame"])[:576]:
                raise ValueError("原始投影或视图变化")
            if any(row[k] != group[0][k] for k in ("casters", "instances")):
                raise ValueError("三档投射或可见实例不一致")
            if raw[:256] != bytes(group[0]["frame"][:256]):
                raise ValueError("相机或光源发生变化")
            params = struct.unpack("<144f", raw)
            results.append([inspect(p, r, params, size, count)
                            for p, r in zip(row["points"], step["points"], strict=True)])
        for k, (a, mid, b, rec) in enumerate(zip(*results, step["points"], strict=True)):
            isolated = all(x[2] == x[3] for x in rec["samples"][::2])
            points.append(dict(step=i, index=k, xy=rec["samples"][1][:2],
                               small=a, middle=mid, large=b, isolated=isolated))
    if next(rows, None) is not None:
        raise ValueError("转向结束后存在额外样本")
    for q in points:
        identity = visible[q["step"],q["index"]]
        if len(identity) != 3:
            raise ValueError("必须复核前后帧")
        q["wall"] = identity == ["wall"]*3
    return points


def summary(items):
    same_wall = [p for p in items if p["wall"]]
    report = dict(pixels=len(items), visible=len(same_wall), isolated=sum(q["isolated"] for q in same_wall))
    for mode in ("small", "middle", "large"):
        values = [p[mode] for p in items]
        report[mode] = dict(geometry=dict(Counter(v["caster"] for v in values)),
                            blocked=sum(v["nearest"][0] > 0 for v in values),
                            full=sum(v["low"] >= 1-1e-9 for v in values),
                            white=sum(v["rgb"] == [255, 255, 255] for v in values),
                            clear=sum(v["high"] <= .01 for v in values),
                            median_low=median(v["low"] for v in values),
                            median_high=median(v["high"] for v in values),
                            difference=sum(v["difference"] for v in values),
                            to_4096=sum(rgb_delta(q[mode]["rgb"], q["large"]["rgb"]) for q in items))
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--count", type=int, choices=(24336, 32768), required=True)
    args = parser.parse_args()
    print(summary(analyze(wf.read_lines(args.path), args.count)))
