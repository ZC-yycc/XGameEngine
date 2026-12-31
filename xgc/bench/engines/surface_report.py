"""复算实窗表面函数的帧时和不确定性。抽样单位是完整的一对独立进程。"""
import argparse
import json
import math
from pathlib import Path
from random import Random
from statistics import median

from stability import frame_stats


def compare(pairs):
    changes = [100 * (v / u - 1) for u, v in pairs]
    rng = Random(5752)
    samples = sorted(median(rng.choices(changes, k=len(changes))) for _ in range(10000))
    return median(changes), samples[249], samples[9749]


def long_stats(dt):
    """完整长测另报连续慢帧、局部 P99 和最近秩 P99.9，不把分段当成独立轮次。"""
    if len(dt) != 6000:
        raise ValueError("长测需要 6,000 帧")
    longest = streak = 0
    for value in dt:
        streak = streak + 1 if value * 60 > 1_000_000 else 0
        longest = max(longest, streak)
    blocks = [frame_stats(dt[i:i + 100]) for i in range(0, len(dt), 100)]
    return dict(p999_us=sorted(dt)[5993], max_streak=longest,
                late_blocks=sum(block["late"] > 0 for block in blocks),
                over_p99_blocks=sum(block["p99_us"] * 60 > 1_000_000 for block in blocks))


def report(path):
    header, *rows = map(json.loads, path.read_text(encoding="utf-8").splitlines())
    rows = [row for row in rows if "round" in row]
    rounds = header["rounds"]
    names = list(header["binaries"])
    if len(rows) != rounds * len(names):
        raise ValueError("进程数与计划不符")
    print(path.name)
    grouped = {name: [] for name in names}
    for i, row in enumerate(rows):
        r, slot = divmod(i, len(names))
        name = (names[::-1] if r % 2 else names)[slot]
        if (row["round"], row["side"]) != (r + 1, name):
            raise ValueError("运行顺序异常")
        stats = frame_stats(row["frame_us"])
        if any(row[k] != v for k, v in stats.items()):
            raise ValueError("帧时复算不符")
        if len(row["frame_us"]) == 6000:
            print(name, "6000 frames", long_stats(row["frame_us"]))
        grouped[name].append(row)
    for name, items in grouped.items():
        print(name, "fps", round(median(row["fps"] for row in items), 2),
              "passed", sum(row["passed"] for row in items), "/", rounds,
              "late", sum(row["late"] for row in items),
              "worst", max(row["worst_us"] for row in items) / 1000)
        for field in ("p50_us", "p95_us", "p99_us", "compile_us", "other_pct", "peak_mib"):
            if field not in items[0]:
                continue
            values = sorted(row[field] / (1000 if field.endswith("_us") else 1) for row in items)
            print(field.replace("_us", "_ms"), "min/median/max",
                  *(round(v, 4) for v in (values[0], median(values), values[-1])))
            if field == "compile_us":
                print("compile_p95_ms", values[math.ceil(0.95 * rounds) - 1])
    if len(names) > 1:
        for field in ("p50_us", "p95_us", "p99_us"):
            pairs = [(a[field], b[field]) for a, b in
                     zip(grouped[names[0]], grouped[names[-1]], strict=True)]
            print(field, "delta % [95%]", *(round(v, 3) for v in compare(pairs)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("files", type=Path, nargs="+")
    for file in parser.parse_args().files:
        report(file)
