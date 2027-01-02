"""从同一运动相位的实窗回读提取阴影变化区域，按区域拆分原有全图误差。"""
import argparse
import json
from math import ceil
from pathlib import Path

from PIL import ImageChops

from parallel import digest
import window_shadows as shots

THRESHOLD = 8
REGIONS = ("shadow", "rest")


def mask(reference, off):
    """只用参考和关灯图划区，避免候选自身改变统计范围。"""
    r, g, b = ImageChops.difference(reference, off).split()
    peak = ImageChops.lighter(r, ImageChops.lighter(g, b))
    return peak.point([255 * int(i >= THRESHOLD) for i in range(256)])


def histogram(a, b, region):
    # 按 RGB 通道分别计数后合并。保留全部 256 档，供复算分位和全图绝对差、平方差。
    hist = ImageChops.difference(a, b).histogram(region)
    return [hist[i] + hist[i+256] + hist[i+512] for i in range(256)]


def moment(hist, order=1):
    return sum(i ** order * n for i, n in enumerate(hist))


def measure(test, reference, area, previous):
    current = shots.residual(test, reference)
    result = {}
    for name, region in zip(REGIONS, (area, ImageChops.invert(area)), strict=True):
        entry = dict(rgb=histogram(test, reference, region))
        if previous is not None:
            # 正负部的绝对差相加保留跨零的变化，避免截断大于 255 的帧差。
            prior, prior_area = previous
            union = ImageChops.lighter(area, prior_area)
            active = union if name == "shadow" else ImageChops.invert(union)
            entry["channels"] = active.histogram()[255] * 3
            entry["change"] = sum(moment(histogram(a, b, active))
                                  for a, b in zip(current, prior, strict=True))
        result[name] = entry
    return result, (current, area)


def inputs(pair, side=None):
    head, *rows = map(json.loads, pair.read_text(encoding="utf8").splitlines())
    side = side or list(head["binaries"])[-1]
    images = next(r for r in rows if "errors" in r and r["side"] == side)
    return head, images


def capture(pair, folder, side=None, reference=None):
    head, images = inputs(pair, side)
    ref_folder, ref_images = (folder, images) if reference is None else reference
    count = head["bodies"]
    records = {}
    for size in (512, 1024):
        previous = None
        for phase in shots.PHASES:
            frames = []
            for res in (4096, 0, size):
                key = f"{res}-{phase}"
                source, row = (ref_folder, ref_images) if res == 4096 else (folder, images)
                path = source / f"{count}-{key}.rgba"
                if digest(path) != row["rgba_sha256"][key]:
                    raise ValueError(f"{key} 与正式回读不符")
                frames.append(shots.image(source, count, res, phase, head.get("extent", shots.DEFAULT_EXTENT)))
            ref, off, candidate = frames
            records[f"{size}-{phase}"], previous = measure(candidate, ref, mask(ref, off), previous)
    return dict(layout=head["layout"], threshold=THRESHOLD, program=images["side"],
                sha256=head["binaries"][images["side"]], rgba_sha256=images["rgba_sha256"],
                records=records)


def percentile(hist, p):
    target = ceil(sum(hist) * p / 100)
    for i, n in enumerate(hist):
        target -= n
        if target <= 0:
            return i
    raise ValueError("误差直方图为空")


def verify(pair, data, side=None, scores=None):
    head, images = inputs(pair, side)
    width, height = shots.EXTENTS[head.get("extent", shots.DEFAULT_EXTENT)]
    rgb_channels = width * height * 3
    if scores is None:
        scores = images.get("own_errors", images["errors"])
    if (data["layout"] != head["layout"] or data["threshold"] != THRESHOLD
            or data["program"] != images["side"] or data["sha256"] != head["binaries"][images["side"]]
            or data["rgba_sha256"] != images["rgba_sha256"]
            or set(data["records"]) != set(images["errors"])):
        raise ValueError("阴影区域与正式测量不符")
    result = {}
    for size in (512, 1024):
        rows = []
        for phase in shots.PHASES:
            key = f"{size}-{phase}"
            row = data["records"][key]
            hist = [row[r]["rgb"] for r in REGIONS]
            if (any(len(h) != 256 or not sum(h) or any(type(n) is not int or n < 0 for n in h)
                    or sum(h) % 3 for h in hist) or sum(map(sum, hist)) != rgb_channels):
                raise ValueError("区域像素计数异常")
            expected = [sum(moment(h, power) for h in hist) for power in (1, 2)]
            if phase:
                a, b = sum(rows[-1]["shadow"]["rgb"]), sum(hist[0])
                if (not max(a, b) <= row["shadow"]["channels"] <= a+b
                        or sum(row[r]["channels"] for r in REGIONS) != rgb_channels
                        or any(row[r]["channels"] <= 0 or row[r]["channels"] % 3
                               or not 0 <= row[r]["change"] <= 510 * row[r]["channels"]
                               for r in REGIONS)):
                    raise ValueError("相邻帧区域计数异常")
                expected.append(sum(row[r]["change"] for r in REGIONS))
            if expected != scores[key]:
                raise ValueError("分区和无法还原全图误差")
            if size == 1024:
                other = data["records"][f"512-{phase}"]["shadow"]
                if (sum(hist[0]) != sum(other["rgb"])
                        or row["shadow"].get("channels") != other.get("channels")):
                    raise ValueError("不同阴影分辨率使用了不同参考区")
            rows.append(row)
        for name in REGIONS:
            hist = [sum(col) for col in zip(*(r[name]["rgb"] for r in rows), strict=True)]
            change = sum(r[name]["change"] for r in rows[1:])
            channels = sum(r[name]["channels"] for r in rows[1:])
            result[size, name] = dict(coverage=sum(hist) / (len(rows) * rgb_channels),
                                      mae=moment(hist) / sum(hist), p95=percentile(hist, 95),
                                      p99=percentile(hist, 99), motion=change / channels)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pair", type=Path, help="正式实窗配对的 samples.jsonl")
    parser.add_argument("path", type=Path, help="区域直方图 JSON")
    parser.add_argument("--frames", type=Path, help="候选回读目录，省略时只复验")
    args = parser.parse_args()
    record = (capture(args.pair, args.frames) if args.frames
              else json.loads(args.path.read_text(encoding="utf8")))
    values = verify(args.pair, record)
    if args.frames:
        with args.path.open("x", encoding="utf8", newline="\n") as out:
            print(json.dumps(record, separators=(",", ":")), file=out)
    for key, stats in values.items():
        print(key, {name: round(v, 5) for name, v in stats.items()})
