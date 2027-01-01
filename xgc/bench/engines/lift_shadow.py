"""比较相同姿态的模型动画和场景骨骼，关闭阴影逐帧排除基础几何差异。"""
import argparse
import json
from pathlib import Path

from parallel import digest

NAMES = ("reference", "clip", "off", "clipoff")


def capture(path, root, program):
    import numpy as np

    head = dict(device=(root / "device.txt").read_text(encoding="utf8"),
                program=program.name, sha256=digest(program), size=[320, 180])
    with path.open("x", encoding="utf8", newline="\n") as out:
        print(json.dumps(head), file=out)
        for frame in range(24):
            files = {k: root/f"{k}-{frame}.rgba" for k in NAMES}
            images = {k: np.fromfile(f, dtype=np.uint8).reshape(180, 320, 4) for k, f in files.items()}

            def error(a, b):
                d = np.abs(images[a][:, :, :3].astype(np.int16) - images[b][:, :, :3])
                return [int(np.count_nonzero(d.any(axis=2))), int(d.sum()), int(d.max())]

            row = dict(frame=frame, hashes={k: digest(v) for k, v in files.items()},
                       shadow=error("reference", "off"), animated=error("clip", "clipoff"),
                       error=error("reference", "clip"))
            print(json.dumps(row, separators=(",", ":")), file=out)


def verify(path):
    head, *frames = map(json.loads, path.read_text(encoding="utf8").splitlines())
    if ("Vulkan" not in head["device"] or head["size"] != [320, 180]
            or len(bytes.fromhex(head["sha256"])) != 32 or not head["program"]):
        raise ValueError("平台对照设备或程序摘要有误")
    if len(frames) != 24 or len({row["hashes"]["reference"] for row in frames}) < 20:
        raise ValueError("平台未完成有效动作")
    for f, row in enumerate(frames):
        values = row["hashes"]
        if (row["frame"] != f or tuple(values) != NAMES or values["off"] != values["clipoff"]
                or any(len(bytes.fromhex(h)) != 32 for h in values.values())):
            raise ValueError("无阴影几何或帧序不同")
        for name, a, b in (("shadow", "reference", "off"), ("animated", "clip", "clipoff"),
                           ("error", "reference", "clip")):
            n, total, peak = row[name]
            if (not 0 <= n <= 320*180 or not 0 <= peak <= 255 or not max(n, peak) <= total <= 3*n*peak
                    or (n == 0) != (values[a] == values[b])):
                raise ValueError("平台像素误差和画面摘要不一致")
        if row["error"][0] == 0 and row["shadow"] != row["animated"]:
            raise ValueError("相同帧的阴影强度不同")
    if sum(r["shadow"][0] > 40 for r in frames) < 20:
        raise ValueError("平台缺少可辨别的参考阴影")
    return head, frames


def compare(before, after):
    h, old = verify(before)
    k, new = verify(after)
    if h["device"] != k["device"] or h["sha256"] == k["sha256"]:
        raise ValueError("必须是同一设备的两个程序")
    for a, b in zip(old, new, strict=True):
        if any(a["hashes"][key] != b["hashes"][key] for key in ("reference", "off", "clipoff")):
            raise ValueError("参考投影或无阴影几何发生改变")
    return [(sum(r["error"][0] > 0 for r in frames),
             sum(r["error"][0] for r in frames), sum(r["error"][1] for r in frames))
            for frames in (old, new)]


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("out", type=Path)
    p.add_argument("--capture", type=Path)
    p.add_argument("--program", type=Path)
    p.add_argument("--before", type=Path)
    args = p.parse_args()
    if args.capture:
        if not args.program:
            p.error("采集时需要原测试程序")
        capture(args.out, args.capture, args.program)
    if args.before:
        print("不同帧、不同像素、RGB 通道绝对差", compare(args.before, args.out))
    else:
        _, data = verify(args.out)
        print("逐帧不同像素", [r["error"][0] for r in data])
