"""以两版各自的 4096 回读为公共参照，复算硬阴影在固定区域内外的误差。"""
import argparse
import json
from pathlib import Path

import shadow_regions as regions
import window_shadows as shots


def inputs(pair):
    head, *rows = map(json.loads, pair.read_text(encoding="utf8").splitlines())
    samples = {r["side"]: r for r in rows if "rgba_sha256" in r}
    if (not shots.filter_pair(head) or set(samples) != set(head["binaries"])
            or len(set(head["binaries"].values())) != 2):
        raise ValueError("须为两种阴影过滤的实窗配对")
    keys = {f"{size}-{p}" for size in shots.SIZES for p in shots.PHASES}
    if (any(set(r["rgba_sha256"]) != keys for r in samples.values())
            or any(len({r["rgba_sha256"][k] for r in samples.values()}) !=
                   (1 if k.startswith("0-") else 2) for k in keys)):
        raise ValueError("缺图、无阴影变化或过滤未生效")
    return head, samples


def capture(pair):
    head, samples = inputs(pair)
    folders = {name: pair.parent / f"1-{name}" for name in samples}
    result = {}
    for ref, folder in folders.items():
        result[ref] = {}
        for side, source in folders.items():
            data = regions.capture(pair, source, side, (folder, samples[ref]))
            data["scores"] = shots.score(source, folder, head["bodies"])
            result[ref][side] = data
    return result


def verify(pair, data):
    head, samples = inputs(pair)
    before, after = head["binaries"]
    if set(data) != set(samples) or any(set(row) != set(samples) for row in data.values()):
        raise ValueError("两份参考必须分别评价两版")
    values = {}
    for ref, row in data.items():
        for side, item in row.items():
            scores = item["scores"]
            if ((ref == before and scores != samples[side]["errors"])
                    or (ref == side and scores != samples[side]["own_errors"])):
                raise ValueError("固定参考或自身误差与实测不符")
            values[ref, side] = regions.verify(pair, item, side, scores)
        for key, record in row[before]["records"].items():
            a, b = record["shadow"], row[after]["records"][key]["shadow"]
            if sum(a["rgb"]) != sum(b["rgb"]) or a.get("channels") != b.get("channels"):
                raise ValueError("两版统计区域不同")
    return values


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pair", type=Path)
    parser.add_argument("result", type=Path)
    parser.add_argument("--capture", action="store_true", help="从实窗配对首轮原始 RGBA 采集")
    args = parser.parse_args()
    measurements = capture(args.pair) if args.capture else json.loads(args.result.read_text())
    stats = verify(args.pair, measurements)
    if args.capture:
        with args.result.open("x", encoding="utf8", newline="\n") as out:
            print(json.dumps(measurements, separators=(",", ":")), file=out)
    for (reference, program), results in stats.items():
        for key, values in results.items():
            print(reference, program, *key, *(round(values[k], 5) for k in ("mae", "motion")))
