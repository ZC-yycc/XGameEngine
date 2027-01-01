"""连续镜头的方向光阴影误差。仅采集需要 NumPy，归档复算只用标准库。"""
import argparse
import hashlib
import json
import math
from pathlib import Path

WIDTH, HEIGHT, FRAMES = 320, 180, 313
PIXELS = WIDTH * HEIGHT
SIDES = ("before", "after")
SIZES = (512, 1024)
GROUPS = ("stable", "edge", "different", "outside")
KEYS = [f"{r}/{s}-{n}" for r in SIDES for s in SIDES for n in SIZES]


def geometry(np, matrix, boxes, visible):
    """逆投影当前像素中心，在相机近平面和远平面之间求最近的方盒表面。"""
    y, x = np.divmod(visible, WIDTH)
    clip = np.column_stack(((x + 0.5) * (2 / WIDTH) - 1, 1 - (y + 0.5) * (2 / HEIGHT),
                            np.zeros(len(x)), np.ones(len(x))))
    inv = np.linalg.inv(matrix)
    p = clip @ inv
    q = p + inv[2]
    origin = p[:, :3] / p[:, 3:]
    ray = q[:, :3] / q[:, 3:] - origin
    hit = np.full(len(x), np.inf)
    face = np.full(len(x), -1)
    # 平行轴只有在射线位于该轴区间内时才允许命中。
    parallel = np.abs(ray) < 1e-12
    scale = 1 / np.where(parallel, 1, ray)
    for i, (pos, dims) in enumerate(boxes):
        a = (pos - 0.5 * dims - origin) * scale
        b = (pos + 0.5 * dims - origin) * scale
        near = np.where(parallel, -np.inf, np.minimum(a, b))
        far = np.where(parallel, np.inf, np.maximum(a, b))
        t = near.max(axis=1)
        inside = (~parallel | ((a <= 0) & (b >= 0))).all(axis=1)
        take = inside & (t >= 0) & (t <= 1) & (t <= far.min(axis=1)) & (t < hit)
        idx = np.flatnonzero(take)
        axis = near[idx].argmax(axis=1)
        face[idx] = 6*i + 2*axis + (ray[idx, axis] > 0)
        hit[idx] = t[idx]
    # 光栅化边界经定点舍入后可能与解析结果相差少量像素。单列，不计入同面历史。
    xyz = origin + np.where(face >= 0, hit, 0)[:, None] * ray
    ids = np.full(PIXELS, -1)
    ids[visible] = face
    return ids, np.column_stack((xyz, np.ones(len(x))))


def reproject(np, points, visible, faces, history):
    """按上一帧投影取四邻域。四点全在同一物体同一面时才重用有符号残差。"""
    previous, old_faces = history
    clip = points @ previous
    uvz = clip[:, :3] / clip[:, 3:]
    x = (uvz[:, 0]+1) * WIDTH/2 - 0.5
    y = (1-uvz[:, 1]) * HEIGHT/2 - 0.5
    valid = ((clip[:, 3] > 0) & (uvz[:, 2] >= 0) & (uvz[:, 2] <= 1)
             & (x >= -0.5) & (x < WIDTH-0.5) & (y >= -0.5) & (y < HEIGHT-0.5))
    face = faces[visible]
    center = ((y+0.5).astype(int)*WIDTH + (x+0.5).astype(int)).clip(0, PIXELS-1)
    same = valid & (face >= 0) & (old_faces[center] == face)
    u, v = np.floor(x).astype(int), np.floor(y).astype(int)
    indices = ((v*WIDTH+u)[:, None] + [0, 1, WIDTH, WIDTH+1]).clip(0, PIXELS-1)
    interior = (u >= 0) & (u+1 < WIDTH) & (v >= 0) & (v+1 < HEIGHT)
    stable = same & interior & (old_faces[indices] == face[:, None]).all(axis=1)
    groups = [visible[mask] for mask in (stable, same & ~stable, valid & ~same, ~valid)]
    s, t = (x-u)[stable], (y-v)[stable]
    weights = np.column_stack(((1-s)*(1-t), s*(1-t), (1-s)*t, s*t))
    return groups, indices[stable], weights


def read_images(np, roots, frame):
    hashes, images = {}, {}
    for side, path in zip(SIDES, roots, strict=True):
        for size in (0, *SIZES, 2048):
            data = (path / f"{size}-{frame}.rgba").read_bytes()
            rgba = np.frombuffer(data, dtype=np.uint8).reshape(PIXELS, 4)
            if not (rgba[:, 3] == 255).all():
                raise ValueError("阴影夹具必须全不透明")
            hashes[f"{side}-{size}"] = hashlib.sha256(data).hexdigest()
            images[side, size] = rgba[:, :3].astype(np.int16)
    off = images["before", 0]
    if hashes["before-0"] != hashes["after-0"]:
        raise ValueError("无阴影画面变动")
    if any((img[~off.any(axis=1)] != 0).any() or (off[:, 0] - img[:, 0] >= 12).sum() <= 100
           for (_, size), img in images.items() if size):
        raise ValueError("背景改变或地面投影丢失")
    return hashes, images, np.flatnonzero(off.any(axis=1))


def collect(roots, destination):
    import numpy as np

    def shared(name):
        data = (roots[0] / name).read_bytes()
        if data != (roots[1] / name).read_bytes():
            raise ValueError(f"相机、几何或 GPU 不同 {name}")
        return data

    track = json.loads(shared("track.json"))
    device = shared("device.txt").decode()
    boxes = np.asarray(track["boxes"])
    previous = {}
    history = None
    with destination.open("x", encoding="utf8", newline="\n") as out:
        def write(**row):
            print(json.dumps(row, separators=(",", ":")), file=out)

        write(device=device, **track)
        for i, pose in enumerate(track["matrices"]):
            hashes, images, visible = read_images(np, roots, i)
            # Rust 以列为主，本处对行向量右乘，直接 reshape。
            matrix = np.asarray(pose).reshape(4, 4)
            faces, points = geometry(np, matrix, boxes, visible)
            if history:
                groups, indices, weights = reproject(np, points, visible, faces, history)
            else:
                groups = []
            scores = {}
            for ref in SIDES:
                for side in SIDES:
                    for size in SIZES:
                        key = f"{ref}/{side}-{size}"
                        residual = images[side, size] - images[ref, 2048]
                        diff = np.abs(residual)
                        values = [int(diff.sum())]
                        if history:
                            prior = np.einsum("ij,ijk->ik", weights, previous[key][indices])
                            delta = np.abs(residual[groups[0]] - prior)
                            values.extend(int(diff[g].sum()) for g in groups)
                            values.append(round(float(delta.sum()), 6))
                            values.append(int(np.abs(residual - previous[key]).sum()))
                        previous[key] = residual
                        scores[key] = values
            history = matrix, faces
            write(frame=i, hashes=hashes, visible=len(visible), missed=int((faces[visible] < 0).sum()),
                  counts=list(map(len, groups)), scores=scores)


def summarize(path):
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    if (not head["device"] or (head["width"], head["height"]) != (WIDTH, HEIGHT)
            or len(rows) != FRAMES or len(head["boxes"]) != 25 or len(head["matrices"]) != FRAMES
            or len({tuple(m) for m in head["matrices"]}) != FRAMES
            or any(len(m) != 16 or not all(map(math.isfinite, m)) for m in head["matrices"])):
        raise ValueError("镜头或场景不完整")
    shots = {f"{s}-{n}" for s in SIDES for n in (0, *SIZES, 2048)}
    for i, row in enumerate(rows):
        hashes, counts = row["hashes"], row["counts"]
        if (row["frame"] != i or set(hashes) != shots or set(row["scores"]) != set(KEYS)
                or hashes["before-0"] != hashes["after-0"]
                or any(len(bytes.fromhex(h)) != 32 for h in hashes.values())
                or not 0 < row["visible"] <= PIXELS or not 0 <= row["missed"] <= row["visible"] * 0.001
                or len(counts) != (4 if i else 0) or any(type(n) is not int or n < 0 for n in counts)
                or i and (sum(counts) != row["visible"] or counts[0] < row["visible"] * 0.8)):
            raise ValueError(f"镜头 {i} 的画面、配对或重投影覆盖率异常")
        for values in row["scores"].values():
            if (len(values) != (7 if i else 1) or not 0 <= values[0] <= 765*row["visible"]
                    or i and (sum(values[1:5]) != values[0]
                              or any(not 0 <= err <= n*765 for err, n in zip(values[1:5], counts, strict=True))
                              or not 0 <= values[5] <= counts[0]*1530
                              or not 0 <= values[6] <= PIXELS*1530)):
                raise ValueError("空间分区与全图误差或时间残差不符")
    counts = [sum(v) for v in zip(*(r["counts"] for r in rows[1:]), strict=True)]
    if min(counts[:3]) <= 0:
        raise ValueError("缺少运动边界")
    results = {}
    for key in KEYS:
        sums = [sum(r["scores"][key][j] for r in rows[int(j > 0):]) for j in range(7)]
        denominators = [PIXELS*FRAMES, *counts, counts[0], PIXELS*(FRAMES-1)]
        results[key] = {name: value/(3*n) if n else None for name, value, n in
                        zip(("mae", *GROUPS, "reprojected", "screen"), sums, denominators, strict=True)}
        # 每帧按同面覆盖归一再取近秩分位，补充整段平均看不到的尖峰。
        errors = [r["scores"][key][5] / (3*r["counts"][0]) for r in rows[1:]]
        results[key].update(p99=sorted(errors)[math.ceil(0.99*len(errors))-1],
                            peak=max(errors), peak_frame=1+errors.index(max(errors)))
    return counts, results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("result", type=Path)
    parser.add_argument("--capture", nargs=2, type=Path, metavar=("BEFORE", "AFTER"))
    args = parser.parse_args()
    if args.capture:
        collect(args.capture, args.result)
    totals, stats = summarize(args.result)
    print(dict(zip(GROUPS, totals, strict=True)))
    for name, values in stats.items():
        print(name, {k: None if v is None else round(v, 5) for k, v in values.items()})
