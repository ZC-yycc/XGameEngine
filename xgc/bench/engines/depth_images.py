"""按存档摘要复核两路阴影逐帧颜色，原始 RGBA 只留本机。"""
import argparse
import hashlib
import json
from pathlib import Path

import receiver


def read_frames(folder, turn, slot):
    """转向每帧一份文件，湿墙每步的各路图像在同一文件中连续写出。"""
    if turn:
        record = json.loads((folder/"frames.json").read_text())
        if record["extent"] != "1920x1080":
            raise ValueError("转向画幅不符")
        for i, expected in enumerate(record["images"]):
            yield expected, (folder/f"turn-{i}.rgba").read_bytes()
    else:
        size = receiver.PIXELS * 4
        head, *rows = map(json.loads, (folder/"samples.jsonl").read_text().splitlines())
        if head["extent"] != [receiver.WIDTH, receiver.HEIGHT]:
            raise ValueError("湿墙画幅不符")
        with (folder/"receiver.rgba").open("rb") as stream:
            for row in rows:
                block = stream.read(size*len(receiver.CASES))
                if len(block) != size*len(receiver.CASES):
                    raise ValueError("接收面缺少图像")
                yield row["rgba"][slot], block[slot*size:(slot+1)*size]
            if stream.read(1):
                raise ValueError("接收面存在多余帧")


def capture(a, b, target, view):
    import numpy as np
    turn = view == "turn"
    slot = None if turn else receiver.CASES.index(view)
    inputs = [read_frames(path, turn, slot) for path in (a, b)]
    size = 1920*1080 if turn else receiver.PIXELS
    previous = None
    data = []
    for i, pair in enumerate(zip(*inputs, strict=True)):
        for name, raw in pair:
            if len(raw) != size*4 or hashlib.sha256(raw).hexdigest() != name:
                raise ValueError(f"第 {i} 帧大小或摘要不符")
        (before, left), (after, right) = pair
        rgb = np.frombuffer(right, np.uint8).astype(np.int16)
        rgb -= np.frombuffer(left, np.uint8)
        rgba = rgb.reshape(size, 4)
        if rgba[:, 3].any():
            raise ValueError("透明度变化")
        diff = np.abs(rgba[:, :3])
        motion = 0 if previous is None else int(np.abs(rgb-previous).sum())
        data.append(dict(step=i, before=before, after=after, changed=int(diff.any(axis=1).sum()),
                         total=int(diff.sum()), peak=int(diff.max()), motion=motion))
        previous = rgb
    if len(data) != (240 if turn else receiver.FRAMES):
        raise ValueError("帧数不完整")
    with target.open("x", encoding="utf8", newline="\n") as out:
        for row in data:
            print(json.dumps(row, separators=(",", ":")), file=out)


def verify(path, before, after, turn=False):
    """原始帧未入库。逐帧核对两份来源和差分的必要约束，不从摘要反推像素。"""
    rows = list(map(json.loads, path.read_text().splitlines()))
    size = 1920*1080 if turn else receiver.PIXELS
    if len(rows) != (240 if turn else receiver.FRAMES):
        raise ValueError("差分记录缺帧")
    prior = 0
    for i, (row, left, right) in enumerate(zip(rows, before, after, strict=True)):
        count, total, peak, motion = [row[k] for k in ("changed", "total", "peak", "motion")]
        if (not all(type(x) is int for x in (row["step"], count, total, peak, motion))
                or row["step"] != i or row["before"] != left or row["after"] != right
                or any(len(bytes.fromhex(digest)) != 32 for digest in (left, right))
                or (count == 0) != (left == right) or not 0 <= count <= size
                or not 0 <= peak <= 255 or not max(count, peak) <= total <= count*3*peak
                or (motion != 0 if i == 0 else not abs(total-prior) <= motion <= total+prior)):
            raise ValueError(f"第 {i} 帧差分记录无效")
        prior = total
    return dict(frames=sum(r["changed"] > 0 for r in rows),
                peak=max(r["peak"] for r in rows),
                **{k: sum(r[k] for r in rows) for k in ("changed", "total", "motion")})



def fixed_references(before, after, target):
    """保留双方自身参考和交叉参考。改变深度拟合时，高分辨率参考图本身也可能变化。"""
    import window_shadows as win
    from parallel import digest
    trials = []
    for folder in (before, after):
        head, image, *data = map(json.loads, (folder/"samples.jsonl").read_text().splitlines())
        side = image["side"]
        count = head["bodies"]
        if (list(head["binaries"]) != [side] or head["extent"] != "1920x1080"
                or head["rounds"] != 5 or len(data) != 5 or not head["identical"]):
            raise ValueError("需要独立的实窗短测")
        raw = folder/f"1-{side}"
        hashes = {f"{s}-{i}": digest(raw/f"{count}-{s}-{i}.rgba")
                  for s in win.SIZES for i in win.PHASES}
        if hashes != image["rgba_sha256"]:
            raise ValueError("固定相位图与原记录不符")
        trials.append((head, image, raw))
    (h, a, x), (k, b, y) = trials
    if h != dict(k, binaries=h["binaries"]) or h["binaries"] == k["binaries"]:
        raise ValueError("对照版本或场景不符")
    with target.open("x", encoding="utf8", newline="\n") as out:
        for src, ref, left, right in ((a, b, x, y), (b, a, y, x)):
            errors = win.score(left, right, count, h["extent"])
            print(json.dumps(dict(side=src["side"], reference=ref["side"],
                                  images=src["rgba_sha256"], errors=errors), separators=(",", ":")), file=out)

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("report", type=Path)
    parser.add_argument("view", choices=("north", "empty", "turn", "fixed"))
    args = parser.parse_args()
    if args.view == "fixed":
        fixed_references(args.before, args.after, args.report)
    else:
        capture(args.before, args.after, args.report, args.view)
