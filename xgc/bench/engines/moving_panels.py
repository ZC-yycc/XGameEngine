"""三种旋转网格的方向光求盒和整帧成本。固定图像、负载和设备，独进程交替复跑。"""
import argparse
import json
import os
from pathlib import Path
from statistics import median
import subprocess

from parallel import digest
from transform_queue import order


def capture(root, programs):
    files = {p.stem: p.resolve(strict=True) for p in programs}
    hashes = {k: digest(p) for k, p in files.items()}
    if not 1 <= len(programs) <= 2 or len(set(hashes.values())) != len(programs):
        raise ValueError("程序数量、名称或摘要不符")
    root.mkdir(parents=True)
    with (root/"samples.jsonl").open("x", encoding="utf8", newline="\n") as output:
        def write(**row):
            print(json.dumps(row, separators=(",", ":")), file=output, flush=True)

        write(binaries=hashes)
        for r, name in order(list(files)):
            folder = root/f"{name}-{r}"
            if digest(files[name]) != hashes[name]:
                raise ValueError("测量前程序变化")
            subprocess.run([files[name], "--exact", "shadow::panels::measure_moving_panels",
                            "--ignored", "--test-threads=1"],
                           env=dict(os.environ, XGC_PANEL_OUT=str(folder)), timeout=180, check=True)
            data = json.loads((folder/"report.json").read_text(encoding="utf8"))
            if digest(files[name]) != hashes[name]:
                raise ValueError("测量后程序变化")
            images = []
            for frame in (23, 73, 123):
                path = folder/f"{frame}.rgba"
                image = path.read_bytes()
                if len(image) != 1280*720*4:
                    raise ValueError("图像尺寸不符")
                # 首像素在三块网格之外，覆盖以不同于背景的像素计。
                pixels = memoryview(image).cast("I")
                background = pixels[0]
                coverage = sum(px != background for px in pixels)
                images.append([digest(path), coverage])
            write(round=r, side=name, images=images, **data)


def verify(path, reference=None):
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    hashes = head["binaries"]
    if (not 1 <= len(hashes) <= 2 or len(set(hashes.values())) != len(hashes)
            or any(len(bytes.fromhex(h)) != 32 for h in hashes.values())):
        raise ValueError("程序摘要不符")
    if reference and not reference[0]["binaries"].items() <= hashes.items():
        raise ValueError("基准程序变化")
    base = reference[1][0] if reference else rows[0]
    if (len(base["images"]) != 3 or len({h for h, _ in base["images"]}) != 3
            or any(len(bytes.fromhex(h)) != 32 or not 10000 < n < 1280*720 for h, n in base["images"])
            or base["geometry"] != [[(n+1)**2, n*n*6] for n in (128, 256, 512)]
            or "Vulkan" not in base["device"]):
        raise ValueError("图像、几何或设备不符")
    for row, (r, name) in zip(rows, order(list(hashes)), strict=True):
        if (row["round"] != r or row["side"] != name or len(row["frames"]) != 100
                or len(row["device_ns"]) != 100 or min(row["device_ns"]) <= 0
                or any(row[k] != base[k] for k in ("geometry", "device", "images"))):
            raise ValueError("顺序、输入、输出或设备计时不符")
        for sample, expected in zip(row["frames"], base["frames"], strict=True):
            bounds, submitted, wall, calls = sample
            if not 0 <= bounds <= submitted <= wall or submitted <= 0 or calls != expected[3] or calls <= 0:
                raise ValueError("求盒、提交、整帧或投射不符")
    return head, rows


def summary(record):
    head, rows = record
    for name in head["binaries"]:
        metrics = []
        for row in rows:
            if row["side"] == name:
                bounds, submitted, wall, _ = zip(*row["frames"], strict=True)
                metrics.append([v for seq in (bounds, submitted, wall, row["device_ns"])
                                for v in (median(seq), sorted(seq)[98])])
        yield name, [median(seq) for seq in zip(*metrics, strict=True)]


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    p.add_argument("--programs", type=Path, nargs="+")
    p.add_argument("--baseline", type=Path)
    args = p.parse_args()
    if args.programs:
        capture(args.path, args.programs)
        args.path = args.path/"samples.jsonl"
    for key, values in summary(verify(args.path, verify(args.baseline) if args.baseline else None)):
        print(key, "求盒、提交、同步整帧、GPU 区间的中位/P99 ns", *values)
