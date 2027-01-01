"""同一球体网格的五种经纬遍历顺序。用实测时间戳和关键帧核对，保持三角形集合不变。"""
import argparse
import json
import os
from pathlib import Path
from statistics import median
import subprocess

from parallel import digest


ORDERS = ((32, 1), (4, 4), (8, 4), (8, 8), (16, 4))


def capture(folder, path, program):
    binary = digest(program)
    subprocess.run([program.resolve(strict=True), "--exact", "mesh::tiles::measure_sphere_orders",
                    "--ignored", "--test-threads=1"], env=dict(os.environ, XGC_TILE_OUT=str(folder)),
                   check=True, timeout=360)
    if digest(program) != binary:
        raise ValueError("程序摘要改变")
    head, *records = map(json.loads, (folder/"timings.jsonl").read_text(encoding="utf8").splitlines())
    head["binary"] = binary
    with path.open("x", encoding="utf8", newline="\n") as out:
        print(json.dumps(head, separators=(",", ":")), file=out)
        for row in records:
            images = []
            for f in (11, 31, 51):
                img = folder / f"{row['round']}-{row['turn']}-{f}.rgba"
                if img.stat().st_size != 1280*720*4:
                    raise ValueError("输出图像尺寸改变")
                images.append(digest(img))
            print(json.dumps(dict(row, images=images), separators=(",", ":")), file=out)


def verify(path):
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    if ("Vulkan" not in head["device"] or len(bytes.fromhex(head["binary"])) != 32
            or (head["count"], head["vertices"], head["indices"]) != (8192, 825, 4608)
            or tuple(map(tuple, head["orders"])) != ORDERS or len(rows) != 25):
        raise ValueError("设备、几何或档位不符")
    results = {size: [] for size in ORDERS}
    for i, row in enumerate(rows):
        r, turn = divmod(i, 5)
        tile = ORDERS[(turn + r*2) % 5]
        if ((row["round"], row["turn"], tuple(row["tile"])) != (r, turn, tile)
                or len(row["work"]) != 40 or row["work"] != rows[0]["work"]
                or any(not (1 <= calls <= 4 and 0 <= hidden < 4*8192) for calls, hidden in row["work"])
                or len(row["gpu"]) != 40 or len(set(row["images"])) != 3 or len(row["images"]) != 3
                or any(len(bytes.fromhex(h)) != 32 for h in row["images"])):
            raise ValueError("运行顺序、投影量或记录缺失")
        frames = []
        for span, times in row["gpu"]:
            if len(times) != 6 or min(times) <= 0 or span < max(times):
                raise ValueError("通道时间戳缺失")
            frames.append([span, sum(times[:4]), times[4]])
        results[tile].append(([median(c) for c in zip(*frames, strict=True)], row["images"]))
    return results


def summarize(results):
    base = results[ORDERS[0]]
    for tile, cases in results.items():
        samples = [s for s, _ in cases]
        costs = [round(median(seq)/1e6, 5) for seq in zip(*samples, strict=True)]
        changes = [100*(s[0]/ref[0]-1) for (s, _), (ref, _) in zip(cases, base, strict=True)]
        matches = sum(a == b for _, images in cases
                      for a, b in zip(images, base[0][1], strict=True))
        yield tile, costs, round(median(changes), 2), sum(x < 0 for x in changes), matches


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("record", type=Path)
    parser.add_argument("--capture", type=Path)
    parser.add_argument("--program", type=Path)
    args = parser.parse_args()
    if bool(args.capture) != bool(args.program):
        parser.error("采集时同时指定输出目录和程序")
    if args.capture:
        capture(args.capture, args.record, args.program)
    print("宽高、设备区间与阴影和主绘制中位 ms、区间同轮变化 %、下降轮数、相同图数")
    for line in summarize(verify(args.record)):
        print(*line)
