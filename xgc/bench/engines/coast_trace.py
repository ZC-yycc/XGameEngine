"""海岸实窗慢帧拆分。保留同一进程的帧时、窗口线程各段和矩阵上传量。"""
import argparse
import json
import os
from pathlib import Path
from statistics import median
from unittest.mock import patch

import frame_phases
import town_shadow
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


def verify_replay(short, long_run):
    """长测只有一个进程，必须与同一程序的短测另做跨进程回读核验。"""
    def read(path):
        header, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
        captures = {r["side"]: r for r in rows if "rgba_sha256" in r}
        frames = [r for r in rows if "frame_us" in r]
        return header, captures, frames

    ref, captures, samples = read(short)
    meta, replay, data = read(long_run)
    count = ref["bodies"]
    config = ("threads", "bodies", "receivers", "models", "materials", "cascades",
              "resolution", "surface_sha256")
    if (any(ref[k] != meta[k] for k in config) or not ref["identical"] or not ref["surface_all"]
            or ref["rounds"] < 5 or ref["plan"] != window_shadows.plan(count)
            or meta["plan"] != window_shadows.plan(count, 6000) or meta["rounds"] != 1
            or len(meta["binaries"]) != 1 or not meta["identical"]):
        raise ValueError("长短测配置不符")
    side, binary = next(iter(meta["binaries"].items()))
    if ref["binaries"].get(side) != binary or side not in captures or set(replay) != {side}:
        raise ValueError("长短测程序不符")
    trials = [r for r in samples if r["side"] == side]
    if (len(data) != 1 or data[0]["side"] != side or data[0]["round"] != 1
            or len(data[0]["frame_us"]) != 6000
            or [r["round"] for r in trials] != list(range(1, ref["rounds"] + 1))
            or any(len(r["frame_us"]) != 100 or r["device"] != data[0]["device"] for r in trials)):
        raise ValueError("长短测设备或采样帧不符")
    before, after = captures[side], replay[side]
    keys = {f"{size}-{f}" for size in window_shadows.SIZES for f in window_shadows.PHASES}
    a, b = before["rgba_sha256"], after["rgba_sha256"]
    if set(a) != keys or set(b) != keys:
        raise ValueError("回读相位不完整")
    changed = sorted(k for k in keys if a[k] != b[k])
    if changed:
        raise ValueError(f"{len(changed)} 张长测回读与短测不一致，阴影尺寸和相位 {changed}")
    if before["errors"] != after["errors"]:
        raise ValueError("空间或帧间误差不符")
    frames = data[0]["frame_us"]
    return [sum(t*60 > 1_000_000 for t in frames[i:i+1000]) for i in range(0, len(frames), 1000)]


def capture(root, programs, surface, count, shadows=False):
    if len(programs) not in (1, 2) or not surface:
        raise ValueError("需要一份基线或一对程序和同一份海岸材质")
    with patch.dict(os.environ, XGC_GRID_TRACE="1"):
        window_shadows.measure(root, programs, count, True, 5, surface, surface_all=len(programs) == 2)
    key = f"{count}-3"
    with (root / "profile.jsonl").open("x", encoding="utf8", newline="\n") as out:
        for line in (root / "samples.jsonl").read_text(encoding="utf8").splitlines():
            row = json.loads(line)
            if "binaries" in row:
                row["phases"] = frame_phases.COMMON
                if shadows:
                    row["shadow_labels"] = town_shadow.LABELS
            if "round" in row:
                path = root / f"{row['round']}-{row['side']}"
                row.update(case=key, phase_ns=frame_phases.read_points(
                    path / f"{key}.trace", key, len(row["frame_us"])),
                    upload_bytes=json.loads((path / f"{key}.uploads").read_text()))
                if shadows:
                    labels, steps = json.loads((path / f"{key}.shadows").read_text())
                    if labels != town_shadow.LABELS:
                        raise ValueError("阴影阶段不符")
                    row["shadow_steps"] = steps
            print(json.dumps(row, separators=(",", ":")), file=out)


def analyze(source, *, shadows=False):
    head, *rows = map(json.loads, source.read_text(encoding="utf8").splitlines())
    count = head["bodies"]
    labels = head["phases"]
    if labels != frame_phases.COMMON or head["plan"] != window_shadows.plan(count):
        raise ValueError("分段或预热计划不符")
    if shadows and head.get("shadow_labels") != town_shadow.LABELS:
        raise ValueError("需要八段阴影计时")
    programs = list(head["binaries"])
    if (len(programs) not in (1, 2) or head["surface_all"] != (len(programs) == 2)
            or not head["identical"] or not head["surface_sha256"]):
        raise ValueError("须为单份基线或同材质、同画面的程序配对")
    order = [(i, p) for i in range(1, 6) for p in (programs if i % 2 else reversed(programs))]
    samples = {p: [] for p in programs}
    for (i, p), row in zip(order, (r for r in rows if "round" in r), strict=True):
        if (row["round"], row["side"], row["case"], len(row["frame_us"])) != (i, p, f"{count}-3", 100):
            raise ValueError("采样顺序或长度异常")
        frame_phases.validate(row)
        if row["upload_bytes"] != [(count+1)*96]*len(row["phase_ns"]):
            raise ValueError("混合刚体的主通道实例上传量变化")
        if "shadow_labels" in head:
            if head["shadow_labels"] != town_shadow.LABELS:
                raise ValueError("阴影阶段不符")
            for (times, size), phases in zip(row["shadow_steps"], row["phase_ns"], strict=True):
                if (len(times) != len(town_shadow.LABELS) or min(times) < 0
                        or sum(times) > phases[labels.index("shadows")] or size != (count+1)*64):
                    raise ValueError("阴影分段超出外层计时或投射体字节数不符")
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
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--programs", type=Path, nargs="+")
    mode.add_argument("--reference", type=Path, help="指定同材质短测记录，核对长测全部回读")
    parser.add_argument("--count", type=int, default=20736, choices=window_shadows.GRIDS)
    parser.add_argument("--surface", type=Path)
    parser.add_argument("--shadows", action="store_true", help="增加阴影内层计时和投射体字节核验")
    args = parser.parse_args()
    path = args.path
    if args.reference:
        late = verify_replay(args.reference, path)
        print("长短测 16 张回读、空间及帧间误差一致，每千帧超期数", late)
        raise SystemExit(0)
    if args.programs:
        capture(path, args.programs, args.surface, args.count, args.shadows)
        path = path / "profile.jsonl"
    report(analyze(path, shadows=args.shadows))
