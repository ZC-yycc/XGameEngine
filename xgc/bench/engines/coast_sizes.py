"""实窗逐轮轮换阴影档位。六种排列各一次，固定主视图、材质、模型、光向和机位。"""
import argparse
import json
import os
from hashlib import sha256
from pathlib import Path
from statistics import median

from PIL import Image, ImageChops

import stability
import window_shadows as win

SIZES = (1024, 2048, 4096)
ORDER = ((0, 1, 2), (2, 1, 0), (1, 2, 0), (0, 2, 1), (2, 0, 1), (1, 0, 2))


def capture(root, exe, count, surface):
    if os.environ.get("XGC_GRID_LAYOUT") not in ("turn", "interleaved"):
        raise ValueError("需要横移或转向")
    root.mkdir(parents=True)
    runs = [win._trials(root/str(size), [exe], count, True, len(ORDER), surface,
                        extent="1920x1080", shadow_size=size) for size in SIZES]
    path = root/"sizes.jsonl"
    with path.open("x", encoding="utf8", newline="\n") as out:
        for number, order in enumerate(ORDER, 1):
            for index in order:
                size = SIZES[index]
                batch, name, _, _ = next(runs[index])
                if (number, exe.stem) != (batch, name):
                    raise ValueError("计时批次错位")
                head, image, *rows = map(json.loads, (root/str(size)/"samples.jsonl").read_text().splitlines())
                if len(rows) != number:
                    raise ValueError("实窗记录行数错误")
                if number == 1:
                    print(json.dumps(dict(size=size, head=head, image=image), separators=(",", ":")), file=out)
                print(json.dumps(dict(size=size, run=rows[-1]), separators=(",", ":")), file=out, flush=True)
        for run in runs:
            if next(run, None) is not None:
                raise ValueError("多余轮次")
    return path


def analyze(path):
    source = iter(map(json.loads, path.read_text().splitlines()))
    rows = {n: [] for n in SIZES}
    hashes = {}
    reference = device = expected = None
    for number, order in enumerate(ORDER, 1):
        for index in order:
            size = SIZES[index]
            if number == 1:
                entry = next(source)
                head, image = entry["head"], entry["image"]
                count = head["bodies"]
                layout = head["layout"]
                if (layout not in ("interleaved", "turn") or count not in (24336, 32768)
                        or head["resolution"] != size or entry["size"] != size or len(head["binaries"]) != 1
                        or head["rounds"] != 6 or head["plan"] != win.plan(count, 100)
                        or head["extent"] != "1920x1080" or not head["surface_sha256"]
                        or [head[k] for k in ("threads","models","materials","cascades","receivers")] != [8,3,8,4,1]
                        or len(set(image["rgba_sha256"].values())) != 16):
                    raise ValueError("程序、画幅、投射或工作量不符")
                side, = head["binaries"]
                if (side != image["side"] or not head["identical"] or head["surface_all"]
                        or set(image["rgba_sha256"]) != {f"{s}-{p}" for s in win.SIZES for p in win.PHASES}):
                    raise ValueError("计时程序或参考相位不符")
                if reference is None:
                    reference = dict(head, resolution=1024), image
                elif reference != (dict(head, resolution=1024), image):
                    raise ValueError("不同档位固定参考图或程序不一致")
            entry = next(source)
            row = entry["run"]
            frames = row["frame_us"]
            if (entry["size"] != size or row["sample_size"] != size or row["round"] != number
                    or row["side"] != side or row["draws"] != 3 or not row["compile_us"]
                    or len(frames) != 100 or len(row["update_us"]) != 100 or any(t <= 0 for t in frames)
                    or any(v != row[k] for k,v in stability.frame_stats(frames).items())):
                raise ValueError("计时、绘制或档位次序不符")
            win.check_workers(f"{count}-3", row["workers"], 8, 100)
            win.check_cascades(layout, row["shadow_work"], count, 100)
            if layout == "turn":
                win.check_camera(row["camera_culled"], count, 100)
            if device is None:
                device = row["device"]
                expected = row.get("camera_culled")
            if (device != row["device"] or expected != row.get("camera_culled")
                    or (rows[size] and row["shadow_work"] != rows[size][0]["shadow_work"])
                    or (rows[1024] and row["shadow_work"][124:] != rows[1024][0]["shadow_work"][124:])):
                raise ValueError("设备、相机剔除或固定姿态工作量变化")
            sample = row["sample_rgba"]
            if (len(bytes.fromhex(sample)) != 32 or hashes.setdefault(size, sample) != sample
                    or image["rgba_sha256"].get(f"{size}-0", sample) != sample):
                raise ValueError("相位零颜色不符")
            rows[size].append(row)
    if next(source, None) is not None or len(set(hashes.values())) != 3:
        raise ValueError("多余轮次或重复档位")
    return rows


def capture_long(root, exe, count, surface):
    """在三档同画质短测之后独立验证 2048²，每次只启动一个进程。"""
    for _ in win._trials(root, [exe], count, True, 1, surface, long_run=True,
                         extent="1920x1080", shadow_size=2048):
        pass
    return root/"samples.jsonl"


def check_long(path, short):
    """用短测的实测分辨率、相位零、16 幅参考图和重合帧工作量核验长测。"""
    rows = analyze(short)
    header, images, row = map(json.loads, path.read_text().splitlines())
    with short.open() as source:
        ref = json.loads(next(source))
    n = header["bodies"]
    expect = dict(ref["head"], resolution=2048, rounds=1, plan=win.plan(n, 6000))
    if header != expect or ref["image"] != images:
        raise ValueError("长短测场景或参考图不同")
    first = rows[2048][0]
    for key in ("sample_size", "sample_rgba", "device", "draws", "side"):
        if row[key] != first[key]:
            raise ValueError("长短测实测档位、画面或设备不符")
    dt = row["frame_us"]
    if (row["round"] != 1 or len(dt) != 6000 or len(row["update_us"]) != len(dt)
            or any(row[k] != v for k,v in stability.frame_stats(dt).items())):
        raise ValueError("长测帧时不符")
    win.check_workers(f"{n}-3", row["workers"], 8, 6000)
    win.check_cascades(header["layout"], row["shadow_work"], n, 6000)
    if header["layout"] == "turn":
        win.check_camera(row["camera_culled"], n, 6000)
    for key in ("camera_culled", "shadow_work"):
        if key in first and row[key][:124] + row[key][-16:] != first[key]:
            raise ValueError("长短测重合帧工作量不符")
    return row

def compare_images(path, rows):
    """仅读回计时结束后的相位零。归档每像素最大通道差和全 RGB 绝对差的直方图。"""
    with path.open() as f:
        first = json.loads(next(f))
    head = first["head"]
    count = head["bodies"]
    dimensions = win.EXTENTS[head["extent"]]
    images = {}
    hashes = {}
    for size, group in rows.items():
        row = group[0]
        source = path.parent/str(size)/f"1-{row['side']}"/f"{count}-3.sample"
        raw = source.read_bytes()
        hashes[str(size)] = row["sample_rgba"]
        if len(raw) != dimensions[0]*dimensions[1]*4 or sha256(raw).hexdigest() != hashes[str(size)]:
            raise ValueError("相位零原图错误")
        images[size] = Image.frombytes("RGBA", dimensions, raw).convert("RGB")
    record = dict(layout=head["layout"], count=count, hashes=hashes, hist={})
    for size in SIZES[:-1]:
        diff = ImageChops.difference(images[size], images[4096])
        red, green, blue = diff.split()
        largest = ImageChops.lighter(ImageChops.lighter(red, green), blue)
        hist = diff.histogram()
        peak = largest.getextrema()[1]
        position = largest.tobytes().index(bytes([peak]))
        xy = (position % dimensions[0], position // dimensions[0])
        record["hist"][str(size)] = dict(
            first_xy=xy, colors=[images[s].getpixel(xy) for s in SIZES],
            max_rgb=largest.histogram(),
            channels=[sum(hist[i::256]) for i in range(256)])
    return record


def image_totals(record, first, rows):
    """以 4096² 同姿态为参照。像素变化数、最大单通道差、绝对差和、平方差和。"""
    head = first["head"]
    if (record["layout"] != head["layout"] or record["count"] != head["bodies"]
            or record["hashes"] != {str(s): group[0]["sample_rgba"] for s,group in rows.items()}):
        raise ValueError("场景或图像摘要不符")
    w, h = win.EXTENTS[head["extent"]]
    result = {}
    for size in SIZES[:-1]:
        entry = record["hist"][str(size)]
        peaks, rgb = entry["max_rgb"], entry["channels"]
        if (len(peaks) != 256 or len(rgb) != 256 or sum(peaks) != w*h or sum(rgb) != w*h*3
                or any(type(v) is not int or v < 0 for v in peaks + rgb)
                or any(a > b for a,b in zip(peaks, rgb, strict=True))):
            raise ValueError("颜色差直方图不符")
        sums = [sum(v*i**power for i,v in enumerate(rgb)) for power in (1,2)]
        if size == 1024 and sums != first["image"]["errors"]["1024-0"]:
            raise ValueError("相位零全图差异与独立参考不符")
        x, y = entry["first_xy"]
        colors = entry["colors"]
        peak = max(i for i,n in enumerate(peaks) if n)
        if (not 0 <= x < w or not 0 <= y < h or len(colors) != len(SIZES)
                or any(len(rgb) != 3 or any(type(v) is not int or not 0 <= v <= 255 for v in rgb)
                       for rgb in colors)
                or max(abs(a-b) for a,b in zip(colors[SIZES.index(size)], colors[-1], strict=True)) != peak):
            raise ValueError("峰值坐标或颜色不符")
        result[size] = [w*h-peaks[0], peak, *sums]
    return result

def summary(rows):
    def compare(size, key):
        return median((b[key]/a[key]-1)*100 for a,b in zip(rows[1024],rows[size],strict=True))
    for size, group in rows.items():
        print(size, "P99 μs", [x["p99_us"] for x in group],
              "超期", sum(x["late"] for x in group),
              "P50/P99 配对变化 %", [round(compare(size,key),2) for key in ("p50_us","p99_us")])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--program", type=Path)
    parser.add_argument("--count", type=int, choices=(24336,32768))
    parser.add_argument("--surface", type=Path)
    parser.add_argument("--images", type=Path, help="从采集目录的原图写入相位零差异，需新路径")
    parser.add_argument("--long-2048", type=Path, metavar="SIZES", help="独立长测，传入同场三档短测 sizes.jsonl")
    args = parser.parse_args()
    if args.long_2048 and args.images:
        parser.error("长测和三档画面对照须分开运行")
    path = args.path
    if args.program:
        if not args.count or not args.surface:
            parser.error("采集需给出数量和项目材质")
        collect = capture_long if args.long_2048 else capture
        path = collect(path, args.program, args.count, args.surface)
    if args.long_2048:
        print(stability.frame_stats(check_long(path, args.long_2048)["frame_us"]))
        raise SystemExit()
    rows = analyze(path)
    summary(rows)
    if args.images:
        report = compare_images(path, rows)
        with path.open() as handle:
            print(image_totals(report, json.loads(next(handle)), rows))
        with args.images.open("x", encoding="utf8", newline="\n") as handle:
            print(json.dumps(report, separators=(",", ":")), file=handle)
