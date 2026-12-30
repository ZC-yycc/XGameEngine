"""校验场景覆盖、保留各轮原始帧耗，汇总每档的轮间中位数和范围。"""
import argparse
import csv
import hashlib
import json
from itertools import combinations
from statistics import median

from PIL import Image, ImageChops

from run import OUT, metrics, plan


def mask(path):
    with Image.open(path) as image:
        if image.size != (1280, 720):
            raise ValueError(path)
        foreground = image.convert("L").point(lambda x: 255 * (x > 12))
    if not 400000 < foreground.histogram()[-1] < 700000:
        raise ValueError(f"覆盖量异常 {path}")
    return foreground


def summarize(samples):
    values = {}
    for field in ("fps", "p50", "p95", "p99", "worst", "updates", "setup"):
        data = [s[field] for s in samples]
        for suffix, fn in (("", median), ("_low", min), ("_high", max)):
            values[field + suffix] = round(fn(data), 4)
    for hz in (60, 30):
        values[f"pass_{hz}"] = sum(s["p95"] * hz <= 1000 for s in samples)
    return values


def analyze(batch):
    run = json.loads((batch / "run.json").read_text())
    opt = run["options"]
    engines = opt["engines"]
    cases = plan(opt["counts"], opt["warm"], opt["frames"])
    keys = ["-".join(line.split()[:2]) for line in cases.splitlines()]
    rows = {(k, e): [] for k in keys for e in engines}
    devices = {}
    raw = [run]
    for r in range(1, opt["rounds"] + 1):
        folders = {e: batch / f"{r}-{e}" for e in engines}
        for engine, folder in folders.items():
            if (folder / "plan.txt").read_text() != cases:
                raise ValueError(folder)
            report = json.loads((folder / "report.json").read_text())
            if list(report.pop("cases")) != keys:
                raise ValueError(folder)
            if report["device"] != devices.setdefault(engine, report["device"]):
                raise ValueError("轮间设备或引擎发生变化")
            raw.append(dict(round=r, engine=engine, **report))
        if "xgc" in devices:
            # XGC 设备行从显卡名称开始，另两方先记录播放器版本。
            gpu = devices["xgc"].lower().split(" vulkan ")[0]
            if not all(f"{gpu} vulkan " in s.lower() for s in devices.values()):
                raise ValueError(devices)
        for key in keys:
            images = {e: mask(f / (key + ".png")) for e, f in folders.items()}
            diff = max((ImageChops.difference(x, y).histogram()[-1]
                        for x, y in combinations(images.values(), 2)), default=0)
            if diff > 1280 * 720 * .01:
                raise ValueError(f"第 {r} 轮 {key} 前景差异 {diff} 像素")
            for engine, folder in folders.items():
                path = folder / (key + ".csv")
                metric = metrics(path)
                if metric["frames"] != opt["frames"]:
                    raise ValueError(path)
                rows[key, engine].append(metric)
                lines = [list(map(int, s.split(","))) for s in path.read_text().splitlines()]
                frame_us, update_us = zip(*lines[1:])
                raw.append(dict(round=r, engine=engine, case=key, setup_us=lines[0][0],
                                draws=lines[0][1], pixels=images[engine].histogram()[-1],
                                max_diff_px=diff, mask_sha256=hashlib.sha256(images[engine].tobytes()).hexdigest(),
                                frame_us=frame_us, update_us=update_us))
    with (batch / "samples.jsonl").open("w", encoding="utf-8", newline="\n") as f:
        for entry in raw:
            print(json.dumps(entry, separators=(",", ":")), file=f)
    results = [dict(case=k, engine=e, **summarize(v)) for (k, e), v in rows.items()]
    with (batch / "summary.csv").open("w", encoding="utf-8", newline="") as f:
        writer = csv.DictWriter(f, list(results[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(results)
    print("负载       引擎       FPS   p50    p95    p99   60/30 达标轮数")
    for row in results:
        print("{case:<10s} {engine:6s} {fps:7.1f} {p50:6.2f} {p95:6.2f} {p99:6.2f}"
              "  {pass_60} / {pass_30}".format(**row))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("batch")
    analyze(OUT / parser.parse_args().batch)
