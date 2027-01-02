"""将同次绘制的法线、视线和乘积绑定到经深度测试保留的片元，并核对点积。"""
import argparse
from fractions import Fraction
from itertools import permutations
import json
import math
from pathlib import Path
import re
import struct

import coast_fragments as fragments
import coast_probe
from parallel import digest


def bits(x):
    return struct.unpack("<I", struct.pack("<f", x))[0]


def value(raw):
    return struct.unpack("<f", struct.pack("<I", raw))[0]


def nearest(exact):
    """用有理数比较相邻单精度候选，等距时选偶数。仅处理本场景的有限单位向量。"""
    if not exact:
        return 0
    x = abs(exact)
    guess = bits(float(x))
    candidates = range(max(0, guess-1), guess+2)
    result = min(candidates, key=lambda b: (abs(Fraction(value(b))-x), b & 1))
    return result | (int(exact < 0) << 31)


def reference(point):
    """枚举三项乘积的顺序，每次加法前独立选择是否将下一项先舍入。"""
    normal, view = (list(map(value, point[key])) for key in ("normal", "view"))
    if any(not math.isfinite(q) for q in (*normal, *view)) or any(
            abs(sum(q*q for q in v)-1) > 1e-5 for v in (normal, view)):
        raise ValueError("观察点的法线或视线不是单位向量")
    terms = [Fraction(a)*Fraction(b) for a, b in zip(normal, view, strict=True)]
    # 有理数不区分正负零，乘积为精确零时保留操作数的符号异或。
    products = [nearest(v) if v else (a ^ b) & 0x80000000
                for v, a, b in zip(terms, point["normal"], point["view"], strict=True)]
    if products != point["product"]:
        raise ValueError("三项乘积与原始操作数不匹配")
    rounded = [Fraction(value(v)) for v in products]
    floor = bits(1e-4)

    def clamp(raw):
        return raw if value(raw) > value(floor) else floor

    paths = {}
    for a, b, c in permutations(range(3)):
        order = "".join("xyz"[i] for i in (a, b, c))
        for left, t in [("r", rounded), ("f", terms)]:
            acc = Fraction(value(nearest(rounded[a]+t[b])))
            for right, u in [("r", rounded), ("f", terms)]:
                paths[order+"-"+left+right] = clamp(nearest(acc+u[c]))
    return dict(ideal=clamp(nearest(sum(terms))), matching=[k for k, v in paths.items() if v == point["dot"]])


def observe(x, y, normal, lighting, detail, hdr, rgba):
    pos = y*1280+x
    if len(detail) != 16400:
        raise ValueError("片元记录长度错误")
    slot, blue = struct.unpack_from("<II", lighting, 8*pos)
    size, = struct.unpack_from("<I", detail)
    if not 1 <= slot <= size <= 256:
        raise ValueError("片元记录越界或溢出")
    record = struct.unpack_from("<16I", detail, 16+(slot-1)*64)
    surface = struct.unpack_from("<4I", normal, 16*pos)
    if record[:2] != (x, y) or record[3] != blue or record[4:8] != surface or record[11] or record[15]:
        raise ValueError("片元与通过深度测试的附件不符")
    point = dict(x=x, y=y, depth=record[2], normal=list(surface[:3]), dot=surface[3],
                 view=list(record[8:11]), product=list(record[12:15]), light_b=blue,
                 hdr_b=struct.unpack_from("<H", hdr, 8*pos+4)[0], blue=rgba[4*pos+2])
    return dict(**point, **reference(point))


def collect(folder, row):
    count = int(row["plan"].split()[0])
    coast_probe.checkpoint_changes(row)
    actual, files = coast_probe.timeline(folder, row, row["checkpoints"]["interval"])
    if actual != row["checkpoints"]:
        raise ValueError("采样序列与实窗原始读回不符")
    lines = (folder/"fragments.txt").read_text(encoding="utf8").splitlines()
    seen = {}
    results, states = [], []
    records = {}
    first = None
    for line, sample in zip(lines, actual["samples"], strict=True):
        names = line.split()
        for name, tag, size in zip(names, ("inputs", "lighting", "dot"),
                                   (1280*720*16, 1280*720*8, 16400), strict=True):
            if not re.fullmatch(r"[a-f0-9]{64}\."+tag, name) or (folder/name).stat().st_size != size:
                raise ValueError("片元附件名称或尺寸错误")
            if name not in seen:
                seen[name] = digest(folder/name)
                files[seen[name]] = folder/name
        key = (*(seen[n] for n in names), sample["hashes"]["hdr"], sample["hashes"]["rgba"])
        if key not in records:
            planes = [files[h].read_bytes() for h in key]
            if first is None:
                first = planes
            points = [observe(x, y, *planes) for x, y in fragments.WATCH[count]]
            changes = fragments.diff_counts(first[0], planes[0], 4)
            # 原子计数器的槽号可能随调度变化。只比较同一附件第二个字的蓝色。
            changes.append(fragments.diff_counts(first[1], planes[1], 2)[1])
            records[key] = len(states)
            states.append(dict(hashes=key, changes=changes, points=points))
        results.append([sample["frame"], records[key]])
    return dict(plan=row["plan"], program=row["sha256"], series=results, states=states)


def capture(source):
    for i, row in enumerate(map(json.loads, source.read_text(encoding="utf8").splitlines())):
        threads = int(row["device"].split("threads=")[-1])
        folder = source.parent / f'{i}-{row["program"]}-{row["plan"].split()[-1]}-{threads}'
        yield collect(folder, row)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("probe", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    with args.output.open("x", encoding="utf8", newline="\n") as out:
        for row in capture(args.probe):
            print(json.dumps(row, separators=(",", ":"), allow_nan=False), file=out)
