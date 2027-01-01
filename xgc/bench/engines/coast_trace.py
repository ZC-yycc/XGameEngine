"""海岸实窗慢帧拆分。保留同一进程的帧时、窗口线程各段和矩阵上传量。"""
import argparse
import json
import os
from pathlib import Path
from statistics import median
from unittest.mock import patch

import frame_phases
import window_shadows
from parallel import digest


def differences(left, right, count):
    """两个进程的回读不相等时，保留实际变动的像素、通道和原值，仍按完整哈希判定。"""
    result = {}
    for size in window_shadows.SIZES:
        for phase in window_shadows.PHASES:
            paths = [folder / f"{count}-{size}-{phase}.rgba" for folder in (left, right)]
            hashes = list(map(digest, paths))
            if hashes[0] == hashes[1]:
                continue
            a, b = [p.read_bytes() for p in paths]
            if len(a) != 1280*720*4 or len(b) != len(a):
                raise ValueError("回读尺寸不符")
            changed = [[(i//4) % 1280, i//5120, "RGBA"[i % 4], x, y]
                       for i, (x, y) in enumerate(zip(a, b, strict=True)) if x != y]
            result[f"{size}-{phase}"] = dict(hashes=hashes, pixels=changed)
    return result


def capture(root, programs, surface, count):
    with patch.dict(os.environ, XGC_GRID_TRACE="1"):
        window_shadows.measure(root, programs, count, True, 5, surface, surface_all=True)
    key = f"{count}-3"
    with (root / "profile.jsonl").open("x", encoding="utf8", newline="\n") as out:
        for line in (root / "samples.jsonl").read_text(encoding="utf8").splitlines():
            row = json.loads(line)
            if "binaries" in row:
                row["phases"] = frame_phases.COMMON
            if "round" in row:
                path = root / f"{row['round']}-{row['side']}"
                row.update(case=key, phase_ns=frame_phases.read_points(
                    path / f"{key}.trace", key, len(row["frame_us"])),
                    upload_bytes=json.loads((path / f"{key}.uploads").read_text()))
            print(json.dumps(row, separators=(",", ":")), file=out)


def analyze(source):
    head, *rows = map(json.loads, source.read_text(encoding="utf8").splitlines())
    count = head["bodies"]
    labels = head["phases"]
    if labels != frame_phases.COMMON or head["plan"] != window_shadows.plan(count):
        raise ValueError("分段或预热计划不符")
    programs = list(head["binaries"])
    if len(programs) != 2 or not head["surface_all"] or not head["identical"]:
        raise ValueError("须为同材质、同画面的程序配对")
    order = [(i, p) for i in range(1, 6) for p in (programs if i % 2 else reversed(programs))]
    samples = {p: [] for p in programs}
    for (i, p), row in zip(order, (r for r in rows if "round" in r), strict=True):
        if (row["round"], row["side"], row["case"], len(row["frame_us"])) != (i, p, f"{count}-3", 100):
            raise ValueError("采样顺序或长度异常")
        frame_phases.validate(row)
        if row["upload_bytes"] != [(count+1)*96]*len(row["phase_ns"]):
            raise ValueError("混合刚体的主通道实例上传量变化")
        for frame, phases in zip(row["frame_us"], row["phase_ns"][frame_phases.WARM:], strict=True):
            samples[p].append((frame, phases))
    return samples


def report(samples):
    for side, data in samples.items():
        print(side, "阶段", frame_phases.COMMON)
        for late in (False, True):
            rows = [phases for us, phases in data if (us*60 > 1_000_000) == late]
            most = [max(range(len(r)), key=r.__getitem__) for r in rows]
            print("超期" if late else "按时", len(rows),
                  "中位 ms", [round(median(xs)/1e6, 4) for xs in zip(*rows, strict=True)],
                  "最耗时阶段次数", [most.count(i) for i in range(len(frame_phases.COMMON))])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--programs", type=Path, nargs=2)
    parser.add_argument("--count", type=int, default=20736, choices=window_shadows.GRIDS)
    parser.add_argument("--surface", type=Path)
    args = parser.parse_args()
    path = args.path
    if args.programs:
        capture(path, args.programs, args.surface, args.count)
        path = path / "profile.jsonl"
    report(analyze(path))
