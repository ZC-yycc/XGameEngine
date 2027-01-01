"""把旋转斜边刚露出的背景按上一帧重投影的四个深度采样点分组。只在采集时依赖 NumPy。"""
import argparse
import hashlib
import json
import math
from pathlib import Path

import taa_edges as edges


def phase(i):
    def sample(base):
        n, shift, value = i % 8 + 1, 1, 0
        while n:
            shift /= base
            n, digit = divmod(n, base)
            value += shift * digit
        return round((value - .5) * 256) / 256
    return sample(2), -sample(3)


def capture(path, images, out):
    import numpy as np

    _, rows = edges.read(path)
    half = edges.SIZE // 2

    def frame(row):
        def rgb(name, n):
            data = (images / f"{row['frame']}-{name}.rgba").read_bytes()
            if hashlib.sha256(data).hexdigest() != row["hashes"][name]:
                raise ValueError("原始像素和斜边记录不符")
            return np.frombuffer(data, dtype=np.uint8).reshape(n, n, 4)[:n//2, :, :3]

        ref = rgb("reference", edges.SIZE * edges.SCALE)
        covered = ref.reshape(half, edges.SCALE, edges.SIZE, edges.SCALE, 3).any(axis=(1, 3, 4))
        return covered, rgb("fresh", edges.SIZE).any(axis=2), rgb("taa", edges.SIZE)

    previous, occupancy, _ = frame(rows[edges.WARM - 1])
    with out.open("x", encoding="utf8", newline="\n") as file:
        for row in rows[edges.WARM:]:
            ref, fresh, output = frame(row)
            i = row["frame"]
            exposed = previous & ~ref
            # 黑色背景和固定相机。沿用 taa.wgsl 的前后帧抖动差，枚举 gather 的四点。
            dx, dy = [math.floor(x-y) for x, y in zip(phase(i - 1), phase(i), strict=True)]
            padded = np.pad(occupancy, 1)
            near = np.logical_or.reduce([padded[y:y+half, x:x+edges.SIZE]
                                         for x in (1+dx, 2+dx) for y in (1+dy, 2+dy)])
            bins = []
            for mask in (~near, near):
                values = output[exposed & mask]
                bins.append([len(values), int(values.any(axis=1).sum()), int(values.sum())])
            print(json.dumps(dict(frame=i, bins=bins), separators=(",", ":")), file=file)
            previous, occupancy = ref, fresh


def verify(path, report):
    _, rows = edges.read(path)
    total = [[0]*3 for _ in range(2)]
    detail = map(json.loads, report.read_text(encoding="utf8").splitlines())
    for row, entry in zip(rows[edges.WARM:], detail, strict=True):
        band, bins = row["moving"], entry["bins"]
        if (row["frame"] != entry["frame"] or len(bins) != 2
                or sum(s[0] for s in bins) != band["vacated"]
                or sum(s[2] for s in bins) * edges.UNITS != band["taa"][2]):
            raise ValueError("显露面积、帧号或颜色总误差不符")
        for sums, (n, ghost, error) in zip(total, bins, strict=True):
            if not 0 <= ghost <= n or not ghost <= error <= ghost * 765:
                raise ValueError("残影像素数或颜色和不符")
            sums[0] += n
            sums[1] += ghost
            sums[2] += error
    return total


if __name__ == "__main__":
    arg = argparse.ArgumentParser(description=__doc__)
    arg.add_argument("edges", type=Path)
    arg.add_argument("report", type=Path)
    arg.add_argument("--capture", type=Path)
    args = arg.parse_args()
    if args.capture:
        capture(args.edges, args.capture, args.report)
    print("上一帧四点无前景、有前景两组的显露数、非黑数、RGB 总和", verify(args.edges, args.report))
