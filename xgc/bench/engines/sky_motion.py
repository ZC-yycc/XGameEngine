"""比较同朝向的天空，在局部移动与跨区后分别检查当前帧、历史混合和时间残差。"""
import argparse
import hashlib
import json
from pathlib import Path

FRAMES, SIZE = 300, 128
SPEEDS = (0, 2, 128)
KEYS = [f"{v}-{m}" for v in SPEEDS for m in range(2)]
PIXELS = SIZE * SIZE


def capture(path, root, control):
    import numpy as np

    device = (root / "device.txt").read_text(encoding="utf8")
    if not device or device != (control / "device.txt").read_text(encoding="utf8"):
        raise ValueError("静止镜头对照设备不符")

    def load(folder, i, key):
        data = (folder / f"{i}-{key}.rgba").read_bytes()
        image = np.frombuffer(data, np.uint8).reshape(SIZE, SIZE, 4)
        if not (image[:, :, 3] == 255).all():
            raise ValueError("需要全不透明天空")
        return hashlib.sha256(data).hexdigest(), image[:, :, :3].astype(np.int16)

    previous = {}
    with path.open("x", encoding="utf8", newline="\n") as out:
        print(json.dumps(dict(device=device, size=SIZE, speeds=SPEEDS)), file=out)
        for i in range(FRAMES):
            row = {}
            still = [load(root, i, k) for k in KEYS[:2]]
            for j, key in enumerate(KEYS):
                if j < 2:
                    # 静止路线也要实测相对改前的差异，避免共同偏移掩盖画面变化。
                    sha, image = still[j]
                    ref, expected = load(control, i, key)
                else:
                    sha, image = load(root, i, key)
                    ref, expected = still[j % 2]
                delta = image - expected
                motion = delta - previous.get(key, delta)
                row[key] = [sha, ref, int(delta.any(axis=2).sum()), int(abs(delta).sum()),
                            int(abs(delta).max()), int(abs(motion).sum())]
                previous[key] = delta
            print(json.dumps(dict(frame=i, views=row), separators=(",", ":")), file=out)


def verify(path, control=None):
    header, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    if (len(rows) != FRAMES or not header["device"] or header["size"] != SIZE
            or header["speeds"] != list(SPEEDS) or (control and header != control[0])):
        raise ValueError("天空设备、尺寸或路线不符")
    anchor = control[1] if control else rows
    seen = set()
    for i, row in enumerate(rows):
        views = row["views"]
        if row["frame"] != i or set(views) != set(KEYS):
            raise ValueError("天空回读帧或路线不完整")
        seen.add(views["0-0"][0])
        for j, key in enumerate(KEYS):
            sha, ref, pixels, error, peak, motion = views[key]
            source = anchor[i]["views"] if j < 2 else views
            if (ref != source[KEYS[j % 2]][0] or len(bytes.fromhex(sha)) != 32
                    or not all(type(v) is int for v in (pixels, error, peak, motion))
                    or not 0 <= pixels <= PIXELS or not 0 <= peak <= 255
                    or not pixels <= error <= pixels * peak * 3 or peak > error
                    or (sha == ref) != (pixels == 0) or (peak == 0) != (pixels == 0)):
                raise ValueError("天空对照摘要或像素差不符")
            prior = rows[i-1]["views"][key][3] if i else error
            if not abs(error-prior) <= motion <= error+prior or (not i and motion):
                raise ValueError("天空时间残差不符")
        for speed in SPEEDS:
            if (views[f"{speed}-0"][0] == views[f"{speed}-1"][0]) != (i == 0):
                raise ValueError("首帧未直通或没有混合历史")
    if len(seen) < FRAMES // 2:
        raise ValueError("镜头运动样本不足")
    return header, rows


def summarize(rows):
    for key in KEYS:
        changes = [row["views"][key][2:] for row in rows]
        pixels, error, peak, motion = zip(*changes, strict=True)
        yield key, sum(v > 0 for v in pixels), sum(pixels), sum(error), max(peak), sum(motion)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("records", nargs="+", type=Path)
    parser.add_argument("--capture", nargs="+", type=Path, help="按相同顺序给出原始图目录，首组为改前")
    args = parser.parse_args()
    if args.capture:
        for dest, folder in zip(args.records, args.capture, strict=True):
            capture(dest, folder, args.capture[0])
    baseline = None
    for file in args.records:
        sample = verify(file, baseline)
        baseline = baseline or sample
        for line in summarize(sample[1]):
            print(file.stem, *line)
