"""把诊断版海岸程序同一绘制的两个整型附件与帧号、线性场景和窗口颜色绑定。"""
import argparse
import json
import math
from pathlib import Path
import re
import struct

import coast_probe
from parallel import digest

# 位于已复现的投影外蓝色跳变处。坐标原点在左上，另对整幅逐通道比较。
WATCH = {24336: [(719, 150)], 32768: [(1176, 455), (974, 658)]}
FIELDS = ("vertex", "material", "cosine", "visibility", "ambient_b", "light_b")
VIEW_FIELDS = ("surface", "view_x", "view_y", "view_z", "n_dot_v", "light_b")


def sample(raw, x, y, fields):
    pos = y * 1280 + x
    data = struct.unpack_from("<Ifff" if fields == VIEW_FIELDS else "<IIff", raw[0], pos*16)
    values = dict(zip(fields, (*data, *struct.unpack_from("<ff", raw[1], pos*8)), strict=True))
    if not all(map(math.isfinite, values.values())):
        raise ValueError("片元观察点含无效光照")
    if fields == VIEW_FIELDS:
        length = sum(values[k]**2 for k in ("view_x", "view_y", "view_z"))
        if abs(length-1) > 1e-5 or not 0 < values["n_dot_v"] < 1.00001:
            raise ValueError("观察点视线向量或点积不符")
    elif not 0 <= values["visibility"] <= 1:
        raise ValueError("阴影可见性不符")
    return dict(x=x, y=y, **values,
                hdr_b=struct.unpack_from("<H", raw[2], pos*8+4)[0], blue=raw[3][pos*4+2])


def diff_counts(a, b, channels):
    if len(a) != len(b) or len(a) != 1280*720*channels*4:
        raise ValueError("片元附件大小不匹配")
    # 输入按 32 位原字逐个比较，包括原始浮点位型。先跳过完全一致的块。
    totals = [0]*channels
    for start in range(0, len(a), 4096):
        if a[start:start+4096] != b[start:start+4096]:
            for i in range(start, start+4096, 4):
                if a[i:i+4] != b[i:i+4]:
                    totals[i//4 % channels] += 1
    return totals


def blue_changes(first, current, fields):
    """只记录蓝色通道，其他两色没有同一绘制的 f32 附件。"""
    result = []
    for i in range(0, len(first[2]), 4096):
        if (first[2][i:i+4096] == current[2][i:i+4096]
                and first[3][i//2:i//2+2048] == current[3][i//2:i//2+2048]):
            continue
        for pos in range(i, i+4096, 8):
            if (first[2][pos+4:pos+6] == current[2][pos+4:pos+6]
                    and first[3][pos//2+2] == current[3][pos//2+2]):
                continue
            y, x = divmod(pos//8, 1280)
            result.append([sample(raw, x, y, fields) for raw in (first, current)])
    return result


def collect(folder, row, fields):
    count = int(row["plan"].split()[0])
    points = row["checkpoints"]
    coast_probe.checkpoint_changes(row)
    actual, paths = coast_probe.timeline(folder, row, points["interval"])
    if actual != points:
        raise ValueError("片元采样与原始帧不匹配")
    lines = (folder/"fragments.txt").read_text(encoding="utf8").splitlines()
    seen = {}
    states = {}
    for line, tick in zip(lines, points["samples"], strict=True):
        pair = line.split()
        for name, tag in zip(pair, ("inputs", "lighting"), strict=True):
            if not re.fullmatch(r"[a-f0-9]{64}\."+tag, name):
                raise ValueError("附件文件名不符")
            if name not in seen:
                seen[name] = digest(folder/name)
                paths[seen[name]] = folder/name
        key = (*(seen[k] for k in pair), tick["hashes"]["hdr"], tick["hashes"]["rgba"])
        states.setdefault(key, []).append(tick["frame"])
    reference = None
    result = []
    for key, frames in states.items():
        raw = [paths[k].read_bytes() for k in key]
        if reference is None:
            reference = raw
        totals = diff_counts(reference[0], raw[0], 4) + diff_counts(reference[1], raw[1], 2)
        watched = [sample(raw, x, y, fields) for x, y in WATCH[count]]
        result.append(dict(hashes=key, frames=frames, changes=dict(zip(fields, totals, strict=True)),
                           watched=watched, blue_changes=blue_changes(reference, raw, fields)))
    return dict(program=row["sha256"], plan=row["plan"], key=row["key"], states=result)


def capture(source, *, view=False):
    for i, row in enumerate(map(json.loads, source.read_text(encoding="utf8").splitlines())):
        threads = int(row["device"].split("threads=")[-1])
        folder = source.parent / f'{i}-{row["program"]}-{row["plan"].split()[-1]}-{threads}'
        yield collect(folder, row, VIEW_FIELDS if view else FIELDS)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("probe", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--view", action="store_true", help="读取单独记录视线与法线点积的附件")
    args = parser.parse_args()
    with args.output.open("x", encoding="utf8", newline="\n") as out:
        for record in capture(args.probe, view=args.view):
            print(json.dumps(record, separators=(",", ":"), allow_nan=False), file=out)
