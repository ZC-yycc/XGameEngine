"""以同一台 GPU 的高分辨率回读比较相机偏航时的级间阴影。"""
import argparse
import hashlib
import json
from pathlib import Path

from PIL import Image

from mixed import error
from window_shadows import residual

PIXELS = 320 * 180
FRAMES = 25
SIZES = (512, 1024)


def collect(before, after, destination):
    device = (before / "device.txt").read_text()
    if device != (after / "device.txt").read_text():
        raise ValueError("GPU 不同")
    with destination.open("x", encoding="utf-8", newline="\n") as log:
        def write(**fields):
            print(json.dumps(fields, separators=(",", ":")), file=log)

        write(device=device, frames=FRAMES, width=320, height=180)
        previous = {}
        for frame in range(FRAMES):
            images, hashes = {}, {}
            for name, root in [("before", before), ("after", after)]:
                for size in (0, *SIZES, 2048):
                    data = (root / f"{size}-{frame}.rgba").read_bytes()
                    if len(data) != PIXELS * 4:
                        raise ValueError((frame, size))
                    images[name, size] = Image.frombytes("RGBA", (320, 180), data).convert("RGB")
                    hashes[f"{name}-{size}"] = hashlib.sha256(data).hexdigest()
            if hashes["before-0"] != hashes["after-0"]:
                raise ValueError(f"相位 {frame} 无影图变化")
            # 分别以两版 2048 作共同参考，避免评价偏向任一拟合算法。
            scores = {}
            for (name, size), image in images.items():
                if size not in SIZES:
                    continue
                if error(image, images[name, 0])[0] < PIXELS:
                    raise ValueError((frame, size, name))
                for ref_name in ["before", "after"]:
                    key = f"{ref_name}/{name}-{size}"
                    ref = images[ref_name, 2048]
                    values = error(image, ref)
                    current = residual(image, ref)
                    if frame:
                        values.append(sum(error(a, b)[0]
                                          for a, b in zip(current, previous[key], strict=True)))
                    previous[key] = current
                    scores[key] = values
            write(frame=frame, hashes=hashes, scores=scores)


def summarize(path):
    header, *rows = map(json.loads, path.read_text().splitlines())
    if (header["width"], header["height"], header["frames"], len(rows)) != (320, 180, FRAMES, FRAMES):
        raise ValueError("尺寸或帧数不符")
    return {key: [sum(row["scores"][key][i] for row in rows[int(i == 2):])
                  / (3 * PIXELS * (FRAMES - int(i == 2))) for i in range(3)]
            for key in rows[0]["scores"]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for arg in ["before", "after", "destination"]:
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    collect(args.before, args.after, args.destination)
    for name, scores in summarize(args.destination).items():
        print(name, *(round(x, 5) for x in scores))
