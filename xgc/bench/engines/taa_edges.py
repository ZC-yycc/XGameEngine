"""实测移动斜边和静止斜边的 TAA。离线读取 RGBA 时需要 NumPy，复核记录只需标准库。"""
import argparse
import hashlib
import json
from pathlib import Path

SIZE, SCALE, FRAMES, WARM = 128, 8, 64, 8
BANDS = ("moving", "still")
VIEWS = ("fresh", "taa")
AREA = SIZE * SIZE // 2
UNITS = SCALE * SCALE


def capture(root, path):
    import numpy as np

    previous = {}
    with path.open("x", encoding="utf8", newline="\n") as out:
        def write(**data):
            print(json.dumps(data, separators=(",", ":")), file=out)

        write(device=(root / "device.txt").read_text(encoding="utf8"), size=SIZE, scale=SCALE)
        for i in range(FRAMES):
            hashes = {}

            def image(name, size):
                data = (root / f"{i}-{name}.rgba").read_bytes()
                hashes[name] = hashlib.sha256(data).hexdigest()
                rgba = np.frombuffer(data, np.uint8).reshape(size, size, 4)
                if not (rgba[:, :, 3] == 255).all():
                    raise ValueError("需要全不透明输出")
                return rgba[:, :, :3]

            # 先对显示结果的 8×8 子像素求和。差值在整数域保留 1/64 级精度。
            ref = image("reference", SIZE*SCALE)
            ref = ref.reshape(2, SIZE//2, SCALE, SIZE, SCALE, 3).sum(axis=(2, 4), dtype=np.int32)
            views = {k: image(k, SIZE).astype(np.int32).reshape(ref.shape) * UNITS for k in VIEWS}
            scores = {}
            for b, band in enumerate(BANDS):
                target = ref[b]
                last = previous.get(band, target)
                vacated = (target == 0).all(axis=2) & (last != 0).any(axis=2)
                metrics = dict(target=hashlib.sha256(target.astype("<i4").tobytes()).hexdigest(),
                               covered=int(target.any(axis=2).sum()), vacated=int(vacated.sum()))
                for name, pixels in views.items():
                    residual = pixels[b] - target
                    delta = residual - previous.get((band, name), residual)
                    metrics[name] = [int(np.abs(residual).sum()), int(np.abs(delta).sum()),
                                     int(np.abs(residual[vacated]).sum())]
                    previous[band, name] = residual
                scores[band] = metrics
                previous[band] = target
            write(frame=i, hashes=hashes, **scores)


def read(path):
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    if (not head["device"] or head["size"] != SIZE or head["scale"] != SCALE
            or len(rows) != FRAMES):
        raise ValueError("设备、尺寸或帧数不符")
    last = rows[0]
    for i, row in enumerate(rows):
        h = row["hashes"]
        if (row["frame"] != i or set(h) != {"reference", *VIEWS}
                or any(len(bytes.fromhex(x)) != 32 for x in h.values())
                or (h["fresh"] == h["taa"]) != (i == 0)):
            raise ValueError("抖动首帧、历史混合或回读不符")
        for band in BANDS:
            m = row[band]
            if (not 0 < m["covered"] < AREA or len(bytes.fromhex(m["target"])) != 32
                    or not 0 <= m["vacated"] <= min(last[band]["covered"], AREA - m["covered"])
                    or (m["target"] != last[band]["target"]) != (band == "moving" and i > 0)
                    or m["vacated"] and (not i or band == "still")):
                raise ValueError("静止区、运动区或显露覆盖不符")
            for view in VIEWS:
                error, motion, trail = m[view]
                if (not 0 <= error <= AREA*765*UNITS or not 0 <= trail <= min(error, m["vacated"]*765*UNITS)
                        or not 0 <= motion <= (error + last[band][view][0] if i else 0)
                        or not i and m[view] != m["fresh"]):
                    raise ValueError("单帧时空误差不符")
        last = row
    if not any(r["moving"]["vacated"] for r in rows[WARM:]):
        raise ValueError("没有刚显露的背景")
    return head, rows


def compare(paths):
    base, reference = read(paths[0])
    for path in paths:
        head, rows = read(path)
        if base != head:
            raise ValueError("采集设备或尺寸不同")
        for old, new in zip(reference, rows, strict=True):
            for band in BANDS:
                if (any(old["hashes"][k] != new["hashes"][k] for k in ("fresh", "reference"))
                        or any(old[band][k] != new[band][k] for k in ("target", "covered", "vacated", "fresh"))):
                    raise ValueError("控制帧或参考画面变化")
        for band in BANDS:
            measured = [r[band] for r in rows[WARM:]]
            exposed = sum(m["vacated"] for m in measured)
            for name in VIEWS:
                errors = [sum(m[name][i] for m in measured) for i in range(3)]
                samples = [AREA*len(measured)]*2 + [exposed]
                means = [v / (n*3*UNITS) if n else None for v, n in zip(errors, samples, strict=True)]
                yield path.stem, band, name, exposed, *means


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("records", type=Path, nargs="+")
    p.add_argument("--capture", type=Path)
    args = p.parse_args()
    if args.capture:
        if len(args.records) != 1:
            p.error("一次只写一份记录")
        capture(args.capture, args.records[0])
    for result in compare(args.records):
        print(*result)
