"""海岸实窗慢帧拆分。保留同一进程的帧时、窗口线程各段和矩阵上传量。"""
import argparse
import json
import os
from math import ceil, isfinite
from pathlib import Path
from statistics import StatisticsError, correlation, median
from unittest.mock import patch

import frame_phases
import town_shadow
import window_shadows
from parallel import digest
from run import DEFAULT_EXTENT, EXTENTS


def differences(left, right, count, extent=DEFAULT_EXTENT):
    """两个进程的回读不相等时，保留实际变动的像素、通道和原值，仍按完整哈希判定。"""
    result = {}
    width, height = EXTENTS[extent]
    for size in window_shadows.SIZES:
        for phase in window_shadows.PHASES:
            paths = [folder / f"{count}-{size}-{phase}.rgba" for folder in (left, right)]
            hashes = list(map(digest, paths))
            if hashes[0] == hashes[1]:
                continue
            a, b = [p.read_bytes() for p in paths]
            if len(a) != width*height*4 or len(b) != len(a):
                raise ValueError("回读尺寸不符")
            changed = [[(i//4) % width, i//(width*4), "RGBA"[i % 4], x, y]
                       for i, (x, y) in enumerate(zip(a, b, strict=True)) if x != y]
            result[f"{size}-{phase}"] = dict(hashes=hashes, pixels=changed)
    return result


def check_extent(header, samples):
    extent = header.get("extent", DEFAULT_EXTENT)
    if extent not in EXTENTS or any(extent not in s["device"].split() for s in samples):
        raise ValueError("客户区与实际设备记录不符")


def verify_replay(short, long_run):
    """长测只有一个进程，必须与同一程序的短测另做跨进程回读核验。"""
    def read(path):
        header, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
        captures = {r["side"]: r for r in rows if "rgba_sha256" in r}
        frames = [r for r in rows if "frame_us" in r]
        check_extent(header, frames)
        return header, captures, frames

    ref, captures, samples = read(short)
    meta, replay, data = read(long_run)
    count = ref["bodies"]
    short_count = window_shadows.short_frames(ref)
    config = ("threads", "bodies", "receivers", "models", "materials", "cascades",
              "resolution", "surface_sha256")
    # 单程序短测与长测一样只给末项装载材质。双程序必须两侧都显式启用。
    single = len(ref["binaries"]) == 1 and not ref["surface_all"] and ref["surface_sha256"]
    if (ref.get("layout") != meta.get("layout")
            or ref.get("extent", DEFAULT_EXTENT) != meta.get("extent", DEFAULT_EXTENT)
            or any(ref[k] != meta[k] for k in config) or not (single or ref["surface_all"])
            or not (ref["identical"] or window_shadows.filter_pair(ref))
            or ref["rounds"] < 5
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
            or any(len(r["frame_us"]) != short_count or r["device"] != data[0]["device"] for r in trials)):
        raise ValueError("长短测设备或采样帧不符")
    if "layout" in ref:
        # 开头的预热和短测采样帧相同。计时结束后重放固定四相位，不依赖采了多少帧。
        steps = data[0]["shadow_work"]
        window_shadows.check_cascades(meta["layout"], steps, count, 6000)
        shots = len(window_shadows.SIZES) * len(window_shadows.PHASES)
        overlap = steps[:frame_phases.WARM+short_count] + steps[-shots:]
        if any(r["shadow_work"] != overlap for r in trials):
            raise ValueError("长短测相同帧的投影绘制或剔除量不符")
    if ref.get("layout") == "turn":
        skipped = data[0]["camera_culled"]
        window_shadows.check_camera(skipped, count, 6000)
        if any(r["camera_culled"] != skipped[:frame_phases.WARM+short_count] + skipped[-shots:] for r in trials):
            raise ValueError("长短测相同帧的主视角剔除量不符")
    before, after = captures[side], replay[side]
    keys = {f"{size}-{f}" for size in window_shadows.SIZES for f in window_shadows.PHASES}
    a, b = before["rgba_sha256"], after["rgba_sha256"]
    if set(a) != keys or set(b) != keys:
        raise ValueError("回读相位不完整")
    changed = sorted(k for k in keys if a[k] != b[k])
    if changed:
        raise ValueError(f"{len(changed)} 张长测回读与短测不一致，阴影尺寸和相位 {changed}")
    key = "own_errors" if window_shadows.filter_pair(ref) else "errors"
    if before[key] != after["errors"]:
        raise ValueError("空间或帧间误差不符")
    frames = data[0]["frame_us"]
    return [sum(t*60 > 1_000_000 for t in frames[i:i+1000]) for i in range(0, len(frames), 1000)]


def capture(root, programs, surface, count, shadows=False, device=False, long_run=False, packing=False,
            shadow_filter=False, thread=False, task_clock=False, extent=DEFAULT_EXTENT, *, lighting_pair=False, cycle=False):
    # 设备提交时长以对应 CPU 阶段为上界，直接调用采集函数也必须保存阴影内层。
    shadows |= device
    if len(programs) not in (1, 2) or not surface:
        raise ValueError("需要一份基线或一对程序和同一份海岸材质")
    if long_run and len(programs) != 1:
        raise ValueError("长测只支持单程序连续采集")
    with patch.dict(os.environ, XGC_GRID_TRACE="1"):
        os.environ.pop("XGC_GRID_TASK_CLOCK", None)
        if task_clock:
            os.environ["XGC_GRID_TASK_CLOCK"] = "1"
            thread = packing = True
        os.environ.pop("XGC_GRID_THREAD", None)
        if thread:
            os.environ["XGC_GRID_THREAD"] = "1"
            shadows = True
        os.environ.pop("XGC_GRID_PROBE", None)
        os.environ.pop("XGC_GRID_LAYERS", None)
        os.environ.pop("XGC_GRID_DEVICE", None)
        os.environ.pop("XGC_GRID_PACK", None)
        if packing:
            os.environ["XGC_GRID_PACK"] = "1"
            shadows = True
        if device:
            os.environ["XGC_GRID_DEVICE"] = "1"
        if lighting_pair:
            if len(programs) != 2 or shadow_filter or cycle:
                raise ValueError("照明对照要求两个独立程序，各用自己的参考")
            window_shadows.paired_lighting(root, *programs, count, surface, extent)
        else:
            window_shadows.measure(root, programs, count, not shadow_filter, 1 if long_run else 5, surface,
                                   long_run=long_run, surface_all=len(programs) == 2,
                                   shadow_filter=shadow_filter, extent=extent, cycle=cycle)
    for folder in ([root/p.stem for p in programs] if lighting_pair else [root]):
        write_profile(folder, count, shadows, packing, device, thread)


def write_profile(root, count, shadows, packing, device, thread):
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
                row.update(case=key, **frame_phases.read_points(
                    path / f"{key}.trace", key, len(row["frame_us"])),
                    upload_bytes=json.loads((path / f"{key}.uploads").read_text()))
                if shadows:
                    labels, steps = json.loads((path / f"{key}.shadows").read_text())
                    if labels != town_shadow.LABELS:
                        raise ValueError("阴影阶段不符")
                    row["shadow_steps"] = steps
                if packing:
                    row["packing"] = json.loads((path / f"{key}.packing").read_text())
                if device:
                    row["gpu"] = json.loads((path / f"{key}.device").read_text())
                if thread:
                    row["thread"] = json.loads((path / f"{key}.thread").read_text())
            print(json.dumps(row, separators=(",", ":")), file=out)


def device_steps(row):
    """各帧在同一设备时钟内的跨度，四级可以重叠，不能直接累加。"""
    record = row["gpu"]
    if not isfinite(record["period_ns"]) or record["period_ns"] <= 0:
        raise ValueError("时间戳周期无效")
    passes, submits = record["passes"], record["submissions"]
    labels = ["xgc-shadow-pass"] * 4 + ["xgc-instanced-pass", "xgc-tone-map-pass"]
    result = []
    previous = -1
    for i, (end, cpu, (shadow, _)) in enumerate(zip(
            record["boundaries"], row["phase_ns"], row["shadow_steps"], strict=True)):
        block = passes[i*6:i*6+6]
        calls = submits[i*3:i*3+3]
        if (end != [(i+1)*6, (i+1)*3] or [p[0] for p in block] != labels
                or [c[0] for c in calls] != ["shadows", "main", "tone_map"]):
            raise ValueError("设备通道、提交或帧边界不符")
        limits = [shadow[-1], *(cpu[frame_phases.COMMON.index(k)] for k in ("main", "finish"))]
        if "pre_acquire_ns" in row:
            limits[-1] -= row["pre_acquire_ns"][i]
        if any(not 0 <= ns <= stage for (_, ns), stage in zip(calls, limits, strict=True)):
            raise ValueError("队列提交超出调用线程阶段")
        start = min(a for _, a, b in block)
        if start <= previous or any(b <= a for _, a, b in block):
            raise ValueError("GPU 帧或通道时间戳逆序")
        previous = start
        result.append([*(b-a for _, a, b in block[:4]),
                       max(b for _, a, b in block) - start,
                       max(b for _, a, b in block[:4]) - min(a for _, a, b in block[:4]),
                       *(b-a for _, a, b in block[4:])])
    if len(passes) != len(result)*6 or len(submits) != len(result)*3:
        raise ValueError("存在帧外的设备时间戳或队列提交")
    return result


def analyze(source, *, shadows=False, device=False):
    shadows |= device
    head, *rows = map(json.loads, source.read_text(encoding="utf8").splitlines())
    count = head["bodies"]
    check_extent(head, (r for r in rows if "frame_us" in r))
    labels = head["phases"]
    rounds = head["rounds"]
    frames = 6000 if rounds == 1 else window_shadows.short_frames(head)
    if rounds == 1 and len(head["binaries"]) != 1:
        raise ValueError("长测应为单程序连续采集")
    if (rounds not in (1, 5) or labels != frame_phases.COMMON
            or head["plan"] != window_shadows.plan(count, frames)):
        raise ValueError("分段或预热计划不符")
    if shadows and head.get("shadow_labels") != town_shadow.LABELS:
        raise ValueError("需要八段阴影计时")
    programs = list(head["binaries"])
    if (len(programs) not in (1, 2) or head["surface_all"] != (len(programs) == 2)
            or not (head["identical"] or window_shadows.filter_pair(head)) or not head["surface_sha256"]):
        raise ValueError("须为单份基线或同材质、同画面的程序配对")
    order = [(i, p) for i in range(1, rounds+1) for p in (programs if i % 2 else reversed(programs))]
    samples = {p: [] for p in programs}
    for (i, p), row in zip(order, (r for r in rows if "round" in r), strict=True):
        if (row["round"], row["side"], row["case"], len(row["frame_us"])) != (i, p, f"{count}-3", frames):
            raise ValueError("采样顺序或长度异常")
        frame_phases.validate(row)
        if "layout" in head:
            window_shadows.check_cascades(head["layout"], row["shadow_work"], count, frames)
        if row["upload_bytes"] != [(count+1)*96]*len(row["phase_ns"]):
            raise ValueError("混合刚体的主通道实例上传量变化")
        if "shadow_labels" in head:
            if head["shadow_labels"] != town_shadow.LABELS:
                raise ValueError("阴影阶段不符")
            for (times, size), phases in zip(row["shadow_steps"], row["phase_ns"], strict=True):
                if (len(times) != len(town_shadow.LABELS) or min(times) < 0
                        or sum(times) > phases[labels.index("shadows")] or size != (count+1)*64):
                    raise ValueError("阴影分段超出外层计时或投射体字节数不符")
        if device and "gpu" not in row:
            raise ValueError("缺少设备时间戳")
        gpu = device_steps(row) if "gpu" in row else None
        for i, frame in enumerate(row["frame_us"], frame_phases.WARM):
            phases = row["phase_ns"][i]
            if shadows:
                phases = phases + row["shadow_steps"][i][0]
            if device:
                phases += gpu[i]
            samples[p].append((frame, phases))
    return samples


THREAD_PARTS = ("update", "hierarchy", "acquire", "render", "present")


def thread_samples(source):
    """按阶段对齐累计读数。取帧前后的两段渲染分别差分后相加。独立核对 CPU 分段、帧号和调用线程单调性。"""
    analyze(source, shadows=True)
    header, *trials = map(json.loads, source.read_text(encoding="utf8").splitlines())
    result = {side: [] for side in header["binaries"]}
    for row in trials:
        if "round" not in row:
            continue
        for j, us, segments in frame_phases.thread_spans(row):
            result[row["side"]].append((row["round"], j, us, segments))
    return result


def report_thread(records):
    for side, data in records.items():
        print(side, "阶段", THREAD_PARTS, "每段为墙钟中位 ms、线程周期中位千次、内核和用户累计 ms")
        for late in (False, True):
            sample = [segments for _, _, us, segments in data if (us * 60 > 10**6) == late]
            if not sample:
                continue
            values = []
            for interval in zip(*sample, strict=True):
                ns, cycles, kernel, user = zip(*interval, strict=True)
                values.append([round(median(ns)/1e6, 4), round(median(cycles)/1000, 2),
                               sum(kernel)/10000, sum(user)/10000])
            print("超期" if late else "按时", len(sample), values)


def neighbors(source):
    """六个设备通道的结束间隔与调用线程的前后帧，保留进程边界和两个时钟。"""
    # analyze 逐行核验预热、各帧的六通道顺序、边界和设备时间戳。
    analyze(source, device=True)
    header, *trials = map(json.loads, source.read_text(encoding="utf8").splitlines())
    result = {side: [] for side in header["binaries"]}
    for row in trials:
        if "round" not in row:
            continue
        passes = row["gpu"]["passes"]
        ends = [max(end for _, _, end in passes[i:i+6]) for i in range(0, len(passes), 6)]
        times = row["frame_us"]
        for j, us in enumerate(times):
            i = j + frame_phases.WARM
            interval = ends[i] - ends[i-1]
            if interval <= 0:
                raise ValueError("设备通道结束时间未递增")
            following = None
            if j + 1 < len(times):
                following = (times[j+1], row["phase_ns"][i+1])
            result[row["side"]].append((us, interval, row["phase_ns"][i], following))
    return result


def camera_cycles(cpu):
    """按相机的 240 步周期分组。横移每组四次往返。物体独立旋转，不保证姿态重复。"""
    if len(cpu) != 6000 or any(type(t) is not int or t <= 0 for t in cpu):
        raise ValueError("相机周期对照需要连续 6000 帧的正整数微秒")
    groups = [cpu[i:i+240] for i in range(0, len(cpu), 240)]
    # 固定比较最初四组与最后四组，同一相机相位相减，不按耗时选取区间。
    changes = [b-a for a, b in zip(cpu[:960], cpu[-960:], strict=True)]
    return dict(late=[sum(t*60 > 10**6 for t in g) for g in groups],
                first_us=median(cpu[:960]), last_us=median(cpu[-960:]),
                delta_us=median(changes), slower=sum(t > 0 for t in changes))


def long_device_summary(source):
    """同一进程逐帧对齐。仅按帧号配对，绝不把设备时钟当作调用线程时钟。"""
    traces = neighbors(source)
    if len(traces) != 1:
        raise ValueError("长测需要单程序连续采集")
    name, frames = next(iter(traces.items()))
    if len(frames) != 6000 or any(row[3] is None for row in frames[:-1]):
        raise ValueError("必须是一个连续的 6000 帧进程")
    cpu = [us for us, _, _, _ in frames]
    gaps = [ns for _, ns, _, _ in frames]
    late = {i for i, t in enumerate(cpu) if t*60 > 10**6}
    slow_gpu = {i for i, t in enumerate(gaps) if t*60 > 10**9}

    def counts(indices):
        groups = [0]*6
        burst = longest = 0
        for i in range(len(frames)):
            if i in indices:
                groups[i//1000] += 1
                burst += 1
                longest = max(burst, longest)
            else:
                burst = 0
        return groups, longest

    # 每个偏移只统计存在的配对帧。负数代表设备帧号较小。设备可流水执行，重合不等于因果。
    overlap = []
    for shift in range(-8, 9):
        paired = [j + shift for j in late if 0 <= j + shift < len(frames)]
        overlap.append((shift, len(paired), sum(i in slow_gpu for i in paired)))
    # 分半检查相邻帧的耗时变化。各偏移使用同一批整帧，首尾各留八帧，禁止跨半段配对。
    def changes(values):
        return [b-a for a, b in zip(values, values[1:])]

    by_half = []
    for start in (0, 3000):
        host = changes(cpu[start+8:start+2992])
        coefficients = []
        for shift, _, _ in overlap:
            device = changes(gaps[start+8+shift:start+2992+shift])
            try:
                coefficients.append(correlation(host, device))
            except StatisticsError:  # 任意一侧变化量恒定时，相关系数无定义。
                coefficients.append(None)
        by_half.append(coefficients)
    return dict(side=name, cpu=counts(late), gpu=counts(slow_gpu), overlap=overlap,
                camera_cycles=camera_cycles(cpu),
                delta_correlation=by_half, frame_p99_us=sorted(cpu)[5939],
                interval_p99_ns=sorted(gaps)[5939])


def report_neighbors(records):
    keys = ("update", "hierarchy", "acquire", "shadows")
    columns = [frame_phases.COMMON.index(k) for k in keys]

    def medians(rows):
        return [round(median(r[k] for r in rows) / 1e6, 4) for k in columns] if rows else []

    for side, data in records.items():
        print(side, "设备末通道结束间隔超期", sum(ns*60 > 10**9 for _, ns, _, _ in data),
              "/", len(data), "调用线程各阶段中位 ms", keys)
        for late in (False, True):
            group = [row for row in data if (row[0]*60 > 10**6) == late]
            if not group:
                continue
            following = [r[3] for r in group if r[3] is not None]
            print("超期" if late else "按时", len(group), "设备结束间隔中位 ms",
                  round(median(r[1] for r in group) / 1e6, 4), "本帧", medians([r[2] for r in group]),
                  "同轮下一帧", len(following), medians([r[1] for r in following]),
                  "下一帧超期", sum(t*60 > 10**6 for t, _ in following))


def report(samples):
    for side, data in samples.items():
        print(side, "阶段", frame_phases.COMMON)
        n = len(frame_phases.COMMON)
        if len(data[0][1]) > n + len(town_shadow.LABELS):
            times = [t[-8:] for _, t in data]
            p99 = ceil(len(times) * 0.99) - 1
            print("后八列为四个级联各自耗时、GPU 通道跨度、四级跨度、主绘制及显示转换，中位和 P99 ms",
                  [(round(median(xs)/1e6, 4), round(sorted(xs)[p99]/1e6, 4)) for xs in zip(*times)],
                  "设备跨度超期", sum(row[-4]*60 > 10**9 for row in times))
        if len(data[0][1]) > n:
            print("阴影内层", town_shadow.LABELS, "范围与矩阵写入合计的每轮中位 ms",
                  [round(median(t[n] + t[n+4] for _, t in data[i:i+100])/1e6, 4)
                   for i in range(0, len(data), 100)])
        for late in (False, True):
            rows = [phases for us, phases in data if (us*60 > 1_000_000) == late]
            most = [max(range(n), key=r.__getitem__) for r in rows]
            print("超期" if late else "按时", len(rows),
                  "中位 ms", [round(median(xs)/1e6, 4) for xs in zip(*rows, strict=True)],
                  "最耗时阶段次数", [most.count(i) for i in range(n)])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--programs", type=Path, nargs="+")
    mode.add_argument("--reference", type=Path, help="指定同材质短测记录，核对长测全部回读")
    parser.add_argument("--count", type=int, default=20736, choices=window_shadows.GRIDS)
    parser.add_argument("--surface", type=Path)
    parser.add_argument("--shadows", action="store_true", help="增加阴影内层计时和投射体字节核验")
    parser.add_argument("--device", action="store_true", help="同时记录 GPU 时间戳和队列提交")
    parser.add_argument("--thread", action="store_true", help="Windows 调用线程累计周期和内核、用户时间")
    parser.add_argument("--task-clock", action="store_true", help="同时采集分组刚体任务所在工作线程的累计计数")
    mode.add_argument("--neighbors", action="store_true", help="复核已有设备记录的相邻帧间隔")
    mode.add_argument("--timeline", action="store_true", help="核对 6000 帧设备结束间隔、连续超期与邻帧重合")
    parser.add_argument("--packing", action="store_true", help="跟踪分组刚体缓冲和工作线程任务")
    parser.add_argument("--shadow-filter", action="store_true", help="同材质过滤改动的配对分段")
    parser.add_argument("--cycle", action="store_true", help="采集完整转向的 240 帧短测")
    parser.add_argument("--long", action="store_true", help="单程序连续采集 6,000 帧，可同时启用设备计时")
    parser.add_argument("--extent", default=DEFAULT_EXTENT, choices=EXTENTS)
    parser.add_argument("--lighting-pair", action="store_true", help="两版交替，各自用独立的受光参考图")
    args = parser.parse_args()
    if args.cycle and (not args.programs or args.long or args.lighting_pair):
        parser.error("--cycle 仅用于转向短测采集")
    if args.lighting_pair and (not args.programs or len(args.programs) != 2 or not args.surface
                               or args.shadow_filter or args.long):
        parser.error("--lighting-pair 需指定两份程序和同一材质，只可采集独立参考短测")
    if args.task_clock:
        args.thread = args.packing = True
    if args.thread and (args.reference or args.neighbors or (args.programs and os.name != "nt")):
        parser.error("--thread 仅用于 Windows 采集或独立复核已有记录")
    if args.long and not args.programs:
        parser.error("--long 仅用于采集")
    path = args.path
    if args.timeline:
        print(json.dumps(long_device_summary(path), ensure_ascii=False))
        raise SystemExit(0)
    if args.neighbors:
        report_neighbors(neighbors(path))
        raise SystemExit(0)
    if args.reference:
        late = verify_replay(args.reference, path)
        print("长短测 16 张回读、空间及帧间误差一致，每千帧超期数", late)
        raise SystemExit(0)
    paths = [path]
    if args.programs:
        capture(path, args.programs, args.surface, args.count, args.shadows,
                args.device, args.long, args.packing, args.shadow_filter, args.thread, args.task_clock, args.extent,
                lighting_pair=args.lighting_pair, cycle=args.cycle)
        folders = [path/p.stem for p in args.programs] if args.lighting_pair else [path]
        paths = [folder / "profile.jsonl" for folder in folders]
    for profile in paths:
        report(analyze(profile, shadows=args.shadows or args.packing, device=args.device))
        if args.packing:
            import rigid_packing
            rigid_packing.report(profile)
        if args.thread:
            report_thread(thread_samples(profile))
        if args.task_clock:
            rigid_packing.report_task_clocks(profile)
