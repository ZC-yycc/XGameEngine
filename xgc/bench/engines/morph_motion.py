"""相同几何分别用刚体和形变目标驱动，核对零历史、历史输出及两条内部色带。"""
import argparse
import hashlib
import json
from pathlib import Path


def capture(images, path):
    import numpy as np

    with path.open("x", encoding="utf8", newline="\n") as out:
        print(json.dumps({"device": (images/"device.txt").read_text(encoding="utf8")}), file=out)
        for i in range(96):
            dx = (abs(i % 32 - 16) - 8)*2
            pixels, hashes = [], []
            for j in range(4):
                raw = (images/f"{i}-{j}.rgba").read_bytes()
                frame = np.frombuffer(raw, np.uint8).reshape(128, 128, 4)
                if (frame[:, :, 3] != 255).any() or (frame[:, :, 0] > 128).sum() < 1024:
                    raise ValueError("形变画面不透明度或覆盖错误")
                pixels.append(frame[:, :, :3].astype(np.int32))
                hashes.append(hashlib.sha256(raw).hexdigest())
            delta = np.abs(pixels[2]-pixels[3])
            bands = [int(delta[y:y+28, 35+x:93+x].sum()) for y, x in ((24, dx), (76, -dx))]
            print(json.dumps(dict(frame=i, dx=dx, images=hashes, bands=bands,
                                  full=int(delta.sum()), peak=int(delta.max())),
                             separators=(",", ":")), file=out)


def verify(path, control=None):
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    if not head["device"] or len(rows) != 96 or control and control[0] != head:
        raise ValueError("设备或帧数不同")
    for i, row in enumerate(rows):
        h = row["images"]
        if (row["frame"] != i or row["dx"] != (abs(i % 32 - 16) - 8)*2
                or len(h) != 4 or any(len(bytes.fromhex(d)) != 32 for d in h) or h[0] != h[1]
                or (not i and len(set(h)) != 1)
                or (control and control[1][i]["images"][:3] != h[:3])):
            raise ValueError("形变步进、两份零历史或刚体对照不同")
        if (len(row["bands"]) != 2 or not 0 <= row["peak"] <= 255
                or not row["peak"] <= row["full"] <= row["peak"]*128*128*3
                or sum(row["bands"]) > row["full"]
                or not all(0 <= t <= row["peak"]*58*28*3 for t in row["bands"])
                or (row["full"] == 0) != (h[2] == h[3])):
            raise ValueError("形变内部与整幅误差不符")
    if (len({row["images"][0] for row in rows}) < 17
            or sum(row["images"][0] != row["images"][2] for row in rows) < 48):
        raise ValueError("没有实际移动或历史混合不足")
    return head, rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("record", type=Path)
    parser.add_argument("--capture", type=Path)
    parser.add_argument("--reference", type=Path)
    args = parser.parse_args()
    if args.capture:
        capture(args.capture, args.record)
    _, frames = verify(args.record, verify(args.reference) if args.reference else None)
    print("整图不同帧、上排和下排误差、整幅误差、峰值",
          sum(bool(r["full"]) for r in frames),
          [sum(r["bands"][k] for r in frames) for k in (0, 1)],
          sum(r["full"] for r in frames), max(r["peak"] for r in frames))
