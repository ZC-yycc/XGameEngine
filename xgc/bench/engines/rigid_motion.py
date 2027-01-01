"""刚体横移的等深材质对照，每帧对齐运动条带与静止条带，保留当前帧和历史输出。"""
import argparse
import hashlib
import json
from pathlib import Path

FRAMES = 96
PIXELS = 28 * 58


def capture(root, path):
    def band(data, x, y):
        return b"".join(data[(row*128+x)*4:(row*128+x+58)*4] for row in range(y, y+28))

    def digest(data):
        return hashlib.sha256(data).hexdigest()

    with path.open("x", encoding="utf8", newline="\n") as out:
        print(json.dumps(dict(device=(root/"device.txt").read_text(encoding="utf8"))), file=out)
        for frame in range(FRAMES):
            dx = (abs(frame % 32 - 16) - 8)*2
            row = dict(frame=frame, dx=dx)
            for i, mode in enumerate(("fresh", "taa")):
                image = (root/f"{frame}-{i}.rgba").read_bytes()
                if len(image) != 128*128*4:
                    raise ValueError("图像尺寸不符")
                still = band(image, 35, 76)
                moving = band(image, 35+dx, 24)
                if len(set(still[::4])) < 2 or still[3::4] != moving[3::4]:
                    raise ValueError("条带颜色或覆盖不符")
                delta = [abs(a-b) for a, b in zip(still, moving, strict=True)]
                row[mode] = [digest(image), digest(still), digest(moving), sum(delta), max(delta)]
            print(json.dumps(row, separators=(",", ":")), file=out)


def verify(path, control=None):
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    if not head["device"] or len(rows) != FRAMES or (control and head != control[0]):
        raise ValueError("设备或采样长度不符")
    for i, row in enumerate(rows):
        if row["frame"] != i or row["dx"] != (abs(i % 32 - 16)-8)*2:
            raise ValueError("运动帧序不符")
        for name in ("fresh", "taa"):
            image, still, moving, error, peak = row[name]
            if (not all(len(bytes.fromhex(h)) == 32 for h in (image, still, moving))
                    or not 0 <= peak <= 255 or not peak <= error <= peak * PIXELS * 3
                    or (still == moving) != (error == 0)):
                raise ValueError("条带误差不符")
        if row["fresh"][3] or (not i and row["fresh"] != row["taa"]):
            raise ValueError("零历史对照或首帧不符")
        if control:
            old = control[1][i]
            if row["fresh"] != old["fresh"] or row["taa"][1] != old["taa"][1]:
                raise ValueError("当前帧或静止区改变")
    if sum(r["fresh"][1] != r["taa"][1] for r in rows) < FRAMES // 2:
        raise ValueError("历史混合不足")
    return head, rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("records", type=Path, nargs="+")
    parser.add_argument("--capture", type=Path, nargs="+")
    args = parser.parse_args()
    if args.capture:
        for src, dst in zip(args.capture, args.records, strict=True):
            capture(src, dst)
    baseline = None
    for path in args.records:
        record = verify(path, baseline)
        baseline = baseline or record
        rows = record[1]
        total = sum(r["taa"][3] for r in rows)
        print(path.stem, "有差帧、合计、峰值、平均通道差",
              sum(r["taa"][3] > 0 for r in rows), total, max(r["taa"][4] for r in rows),
              total / (FRAMES * 3 * PIXELS))
