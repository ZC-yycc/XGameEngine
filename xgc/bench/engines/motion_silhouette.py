"""同深度色带的外轮廓。随物体对齐，在显示空间对照每像素 8×8 个实际子采样。"""
import argparse
import hashlib
import json
from pathlib import Path

import rigid_motion

# 两对横坐标分别跨过 32.25、96.25 两条边。覆盖零、3/4、1/4、零。
COLUMNS = (31, 32, 96, 97)
COVERAGE = (0, 48, 16, 0)
HEIGHT = 36
WARM = 8


def capture(images, record, output):
    import numpy as np

    _, rows = rigid_motion.verify(record)
    with output.open("x", encoding="utf8", newline="\n") as out:
        for row in rows:
            def pixels(tag, size):
                data = (images / f"{row['frame']}-{tag}.rgba").read_bytes()
                digest = hashlib.sha256(data).hexdigest()
                rgba = np.frombuffer(data, np.uint8).reshape(size, size, 4)
                if (rgba[:, :, 3] != 255).any():
                    raise ValueError("外轮廓颜色包含透明像素")
                return rgba[:, :, :3], digest

            ref, sha = pixels("reference", 1024)
            sample = ref.reshape(128, 8, 128, 8, 3)
            x = np.array(COLUMNS) + row["dx"]
            # 先裁行再按列选取，保持 y、x、颜色的统一顺序。
            top = sample[20:56][:, :, x]
            bottom = sample[72:108][:, :, COLUMNS]
            if not np.array_equal(top, bottom):
                raise ValueError("超采样参考上下两排颜色不一致")
            coverage = top.any(axis=4).sum(axis=(1, 3))
            if not (coverage == np.array(COVERAGE)).all():
                raise ValueError("超采样参考的几何覆盖改变")
            bands = dict(frame=row["frame"], reference=sha,
                         sums=top.sum(axis=(1, 3)).reshape(-1).tolist())
            for mode, name in enumerate(("fresh", "taa")):
                data, digest = pixels(mode, 128)
                if digest != row[name][0]:
                    raise ValueError("小图与整帧摘要不符")
                moving = data[20:56][:, x]
                still = data[72:108][:, COLUMNS]
                if not mode and not np.array_equal(moving, still):
                    raise ValueError("无历史对照上下两排不匹配")
                bands[name] = moving.tobytes().hex()
                if mode:
                    bands["still"] = still.tobytes().hex()
            print(json.dumps(bands, separators=(",", ":")), file=out)


def verify(path, control=None):
    rows = list(map(json.loads, path.read_text(encoding="utf8").splitlines()))
    if len(rows) != rigid_motion.FRAMES:
        raise ValueError("条带参考帧数不符")
    for i, row in enumerate(rows):
        if (row["frame"] != i or len(bytes.fromhex(row["reference"])) != 32
                or len(row["sums"]) != HEIGHT * len(COLUMNS) * 3
                or any(len(bytes.fromhex(row[k])) != len(row["sums"]) for k in ("fresh", "taa", "still"))
                or (i == 0 and not row["taa"] == row["fresh"] == row["still"])):
            raise ValueError("外轮廓帧号、首帧或图像尺寸错误")
        for j, v in enumerate(row["sums"]):
            occupied = COVERAGE[(j // 3) % 4]
            if type(v) is not int or not occupied <= v <= 255*occupied:
                raise ValueError("超采样覆盖或通道和错误")
        if control and any(row[k] != control[i][k] for k in ("reference", "sums", "fresh", "still")):
            raise ValueError("参考、无历史或静止轮廓发生变化")
    return rows


def summarize(rows):
    """返回逐通道平均绝对误差、误差的帧间绝对差、静止条带对齐误差和最大绝对误差。"""
    for name in ("fresh", "still", "taa"):
        previous = None
        totals = {k: [0, 0, 0, 0, 0] for k in ("all", "corners", "partial", "background")}
        for row in rows:
            data = bytes.fromhex(row[name])
            residual = [64*c-ref for c, ref in zip(data, row["sums"], strict=True)]
            if row["frame"] >= WARM:
                for j, (d, static) in enumerate(zip(residual, bytes.fromhex(row["still"]), strict=True)):
                    y, x = divmod(j//3, len(COLUMNS))
                    groups = ["all", "partial" if COVERAGE[x] else "background"]
                    if y in (0, HEIGHT-1):
                        groups.append("corners")
                    for key in groups:
                        t = totals[key]
                        t[0] += 1
                        t[1] += abs(d)
                        t[2] += abs(d - previous[j])
                        t[3] += abs(data[j]-static)
                        t[4] = max(t[4], abs(d))
            previous = residual
        for group, (n, err, diff, aligned, peak) in totals.items():
            yield name, group, err/(n*64), diff/(n*64), aligned/n, peak/64


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", type=Path, nargs="+")
    parser.add_argument("--capture", nargs=2, type=Path, metavar=("IMAGES", "RECORD"))
    args = parser.parse_args()
    if args.capture:
        if len(args.paths) != 1:
            parser.error("一次只写一份记录")
        capture(*args.capture, args.paths[0])
    old = None
    for path in args.paths:
        checked = verify(path, old)
        old = old or checked
        for name, group, *scores in summarize(checked):
            print(path.stem, name, group, *[round(x, 6) for x in scores])
