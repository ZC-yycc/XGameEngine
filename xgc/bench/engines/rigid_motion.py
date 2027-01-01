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


def corners(source, target, old_images, new_images, report):
    """保留两版解析图不同的每个像素，坐标扣除移动条带位移，颜色取同帧对照。"""
    before = verify(source)
    after = verify(target, before)
    with report.open("x", encoding="utf8", newline="\n") as out:
        for a, b in zip(before[1], after[1], strict=True):
            def load(root, row, mode):
                image = (root / f"{row['frame']}-{mode}.rgba").read_bytes()
                if (len(image) != 128*128*4 or hashlib.sha256(image).hexdigest()
                        != row[("fresh", "taa")[mode]][0] or image[3::4] != b"\xff"*(128*128)):
                    raise ValueError("条带图像尺寸、透明度或摘要不符")
                return image

            fresh = load(new_images, b, 0)
            old, new = load(old_images, a, 1), load(new_images, b, 1)
            if old[64*128*4:] != new[64*128*4:]:
                raise ValueError("下半区静止条带发生变化")
            for j in range(0, 64*128*4, 4):
                if old[j:j+3] == new[j:j+3]:
                    continue
                y, col = divmod(j//4, 128)
                x = col - b["dx"]
                static = ((y+52)*128 + x)*4
                if not 0 <= x < 128 or fresh[j:j+3] != fresh[static:static+3]:
                    raise ValueError("零历史输入无法对齐")
                data = [a["frame"], x, y, *fresh[j:j+3], *old[j:j+3], *new[j:j+3], *new[static:static+3]]
                print(json.dumps(data, separators=(",", ":")), file=out)


def corner_errors(report):
    result = {False: [0, 0, 0], True: [0, 0, 0]}
    seen = set()
    for row in map(json.loads, report.read_text(encoding="utf8").splitlines()):
        i, x, y = row[:3]
        if (len(row) != 15 or not 0 <= i < FRAMES or (i, x, y) in seen or x not in (31, 32, 96, 97)
                or y not in (20, 55) or row[6:9] == row[9:12] or not all(0 <= c <= 255 for c in row[3:])):
            raise ValueError("条带差异超出角点或颜色异常")
        seen.add((i, x, y))
        group = result[any(row[3:6])]
        group[0] += 1
        for k in (1, 2):
            group[k] += sum(abs(row[3+3*k+j]-row[12+j]) for j in range(3))
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("records", type=Path, nargs="+")
    parser.add_argument("--capture", type=Path, nargs="+")
    parser.add_argument("--corners", type=Path, nargs=3, metavar=("OLD", "NEW", "OUT"),
                        help="改前和改后的原始图像目录、外轮廓差异记录路径")
    args = parser.parse_args()
    if args.capture:
        for src, dst in zip(args.capture, args.records, strict=True):
            capture(src, dst)
    if args.corners:
        if len(args.records) != 2:
            parser.error("外轮廓核对需要两版记录")
        corners(*args.records, *args.corners)
        print("按当前帧背景、前景统计角点差异数与两版相对静止条带的误差", corner_errors(args.corners[2]))
    baseline = None
    for path in args.records:
        record = verify(path, baseline)
        baseline = baseline or record
        rows = record[1]
        total = sum(r["taa"][3] for r in rows)
        print(path.stem, "有差帧、合计、峰值、平均通道差",
              sum(r["taa"][3] > 0 for r in rows), total, max(r["taa"][4] for r in rows),
              total / (FRAMES * 3 * PIXELS))
