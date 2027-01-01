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


def load_batch(path):
    header, *rows = map(json.loads, path.read_text(encoding="utf-8").splitlines())
    rows = [row for row in rows if "round" in row]
    rounds = header["rounds"]
    names = list(header["binaries"])
    if len(rows) != rounds * len(names):
        raise ValueError("进程数与计划不符")
    grouped = {name: [] for name in names}
    for i, row in enumerate(rows):
        r, slot = divmod(i, len(names))
        name = (names[::-1] if r % 2 else names)[slot]
        if (row["round"], row["side"]) != (r + 1, name):
            raise ValueError("运行顺序异常")
        stats = frame_stats(row["frame_us"])
        if any(row[k] != v for k, v in stats.items()):
            raise ValueError("帧时复算不符")
        grouped[name].append(row)
    return header, grouped


def merge_batches(path, *repeats, balanced=False):
    header, grouped = load_batch(path)
    names = list(grouped)
    # 复测保留每批内部的进程次序，不能拆开重配或拼接不等价的工作量。
    devices = {row["device"] for items in grouped.values() for row in items}
    if balanced and (len(names) != 2 or len(set(header["binaries"].values())) != 2
                     or not repeats or len(devices) != 1):
        raise ValueError("平衡复测需要两份不同的程序和同机的多批采样")
    if len({file.resolve() for file in (path, *repeats)}) != len(repeats) + 1:
        raise ValueError("不能重复计入同一份记录")
    # 只允许整批反转起测顺序。每批内部仍须逐轮换序，配对始终按程序名对齐。
    lead = header["rounds"] % 2
    for repeat in repeats:
        other, batch = load_batch(repeat)
        reversed_order = list(batch) == names[::-1]
        if (other != header or len(names) != 2
                or (list(batch) != names and not (balanced and reversed_order))
                or len(devices) != 1
                or any(row["device"] not in devices for items in batch.values() for row in items)):
            raise ValueError("复测程序、设备或采集计划不一致")
        lead += (-1 if reversed_order else 1) * (other["rounds"] % 2)
        for name in names:
            grouped[name].extend(batch[name])
    if balanced and lead:
        raise ValueError("两份程序先启动的轮数不相等")
    return grouped


def report(path, *repeats, balanced=False):
    grouped = merge_batches(path, *repeats, balanced=balanced)
    names = list(grouped)
    rounds = len(grouped[names[0]])
    print(" + ".join(file.name for file in (path, *repeats)))
    for name, items in grouped.items():
        for row in items:
            if len(row["frame_us"]) == 6000:
                print(name, "6000 frames", long_stats(row["frame_us"]))
        print(name, "fps", round(median(row["fps"] for row in items), 2),
              "passed", sum(row["passed"] for row in items), "/", rounds,
              "late", sum(row["late"] for row in items),
              "worst", max(row["worst_us"] for row in items) / 1000)
        for field in ("p50_us", "p95_us", "p99_us", "compile_us", "ready_us", "map_bytes", "other_pct", "peak_mib"):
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
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--combine", action="store_true", help="将同条件的多批双程序复测按整对汇总")
    mode.add_argument("--balanced", action="store_true", help="按首批程序顺序汇总，两版先启动的总轮数必须相同")
    args = parser.parse_args()
    if args.combine or args.balanced:
        report(*args.files, balanced=args.balanced)
    else:
        for file in args.files:
            report(file)
