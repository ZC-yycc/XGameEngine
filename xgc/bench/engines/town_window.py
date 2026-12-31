"""独立包的实窗回放，区分重绘返回、时间推进以及新贴图列进入的那次重绘。"""
import argparse
from math import ceil
import json
import os
from pathlib import Path
import re
from statistics import median
import subprocess

from cell_town import digest
import town_devices


def play(exe, archive, home, profile=False, devices=False, *, cadence=None):
    home.mkdir()
    env = dict(os.environ, XGC_TOWN=str(archive), XGC_TOWN_HOME=str(home),
               LOCALAPPDATA=str(home), APPDATA=str(home), XGC_THREADS="1", RUST_TEST_THREADS="1")
    name = "devices_town" if devices else "profile_town" if profile else "presented_town"
    if cadence is not None:
        name = {"normal": "cadence_town", "delay": "delayed_town"}[cadence]
    cmd = [exe, "window::display::save_window::" + name, "--ignored", "--exact", "--nocapture"]
    p = subprocess.run(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=75)
    (home / "window.log").write_bytes(p.stdout)
    if p.returncode or b"1 passed" not in p.stdout:
        raise RuntimeError(p.stdout.decode("utf8", errors="replace")[-1200:])
    line, = re.findall(rb"town=(\{.+\})", p.stdout)
    run = json.loads(line)
    if cadence is not None and run["cadence"]["delayed"] != (cadence == "delay"):
        raise ValueError("实窗延迟注入状态不符")
    if (profile or devices) != ("scene_parts" in run) or devices != ("devices" in run):
        raise ValueError("测试入口与分段选项不一致")
    return run


def capture(exe, archive, root, profile=False, devices=False):
    root.mkdir()
    snapshots = [digest(exe), digest(archive)]
    runs = []
    for i in range(5):
        run = play(exe, archive, root / str(i), profile, devices)
        runs.append(run)
        print(i + 1, summary(run), flush=True)
    if snapshots != [digest(exe), digest(archive)]:
        raise ValueError("程序或独立包改变")
    return dict(sha256=snapshots, runs=runs)


def summary(run):
    if run["gpu"][2:] != [1280, 720] or run["gpu"][1] != "Vulkan":
        raise ValueError("窗口或后端不符")
    cells = run["cells"]
    if [cells[k] for k in ("activated", "unloaded", "jobs", "failures")] != [243, 234, 243, 0] or (
        run["builds"], run["texture_bytes"], run["models"]) != (1, 2097144, 7):
        raise ValueError("装卸、模型、材质或管线工作量不符")
    gaps, steps, calls, segments = [], [], [], []
    last, previous, moved, catchup, repeated = 0, 0, 0, 0, 0
    crossing = None
    for (start, end, a, b, *flags), parts in zip(run["frames"], run["stages"], strict=True):
        if not (last <= start < end and a == previous and a < 1249 and 0 <= b - a <= 4 and not any(flags)):
            raise ValueError("模拟步、保存或呈现顺序异常")
        if len(parts) != 5 or min(parts) < 0 or sum(parts) > end-start:
            raise ValueError("重绘分项错误")
        if last:
            gaps.append(end-last)
            segments.append(parts)
            calls.append(end-start)
            repeated += a == b
            catchup += b > a+1
        if b > a:
            if moved:
                steps.append(end-moved)
            moved = end
        if a < 25 <= b:
            crossing = len(gaps)
        previous, last = b, end
    if previous < 1249 or crossing is None:
        raise ValueError("未走完路线")
    def p99(rows):
        return round(sorted(rows)[ceil(len(rows)*.99)-1]/1e6, 4)
    result = dict(draws=len(gaps)+1, repeat=repeated, catchup=catchup,
                first_ms=round(run["frames"][0][1]/1e6, 3),
                p99_ms=[p99(r) for r in (gaps, steps, calls, *zip(*segments))],
                max_ms=round(max(gaps)/1e6, 4), late=sum(g*60 > 10**9 for g in gaps),
                crossing_ms=[round(d/1e6, 4) for d in (gaps[crossing-1], run["stages"][crossing][2])])
    # 先选相邻返回最慢的 1%，再看同一批重绘的组成，避免误把不同帧的 P99 相加。
    tail = sorted(range(1, len(gaps)+1), key=lambda i: -gaps[i-1])[:ceil(len(gaps)/100)]
    frames = run["frames"]
    # 重复画面是否紧接在一次长取图之后。按重绘逐行关联，不从两个分位数推断。
    slow = [i for i in range(1, len(frames)) if run["stages"][i][0] > 10_000_000]
    result["acquire_over_10ms"] = len(slow)
    result["repeat_after_acquire_over_10ms"] = sum(
        i+1 < len(frames) and frames[i+1][2] == frames[i+1][3] for i in slow)
    result["tail_count"] = len(tail)
    result["tail_acquire_over_10ms"] = sum(segments[i-1][0] > 10_000_000 for i in tail)
    result["tail_median_ms"] = [round(median(column)/1e6, 4) for column in zip(*(
        (frames[i][0]-frames[i-1][1], frames[i][0]-frames[i-1][0], calls[i-1], segments[i-1][2])
        for i in tail))]
    if "scene_parts" in run:
        parts = run["scene_parts"]
        for stages, times in zip(run["stages"], parts, strict=True):
            if len(times) != 7 or min(times) < 0 or sum(times) != stages[2]:
                raise ValueError("七段之和未还原外层场景计时")
        result["scene_p99_ms"] = [p99(stage) for stage in zip(*parts[1:])]
        result["crossing_scene_ms"] = [round(ns/1e6, 4) for ns in parts[crossing]]
        result["tail_scene_ns"] = [sum(column) for column in zip(*(parts[i] for i in tail))]
    if "devices" in run:
        if "scene_parts" not in run:
            raise ValueError("设备计时缺少 CPU 分段")
        result["devices"] = town_devices.measure(run, tail, crossing)
    return result


def verify(data):
    runs = data["runs"]
    if len(runs) != 5 or len({r["frames"][0][1] for r in runs}) != 5:
        raise ValueError("应为五个独立进程")
    for run in runs:
        if any((k in run) != (k in runs[0]) for k in ["scene_parts", "devices"]):
            raise ValueError("同组实窗计时模式不同")
        if run["gpu"] != runs[0]["gpu"] or run["state"] != runs[0]["state"]:
            raise ValueError("实窗回访状态或设备不一致")
    return [summary(r) for r in runs]


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("output", type=Path)
    p.add_argument("--exe", type=Path)
    p.add_argument("--archive", type=Path)
    mode = p.add_mutually_exclusive_group()
    mode.add_argument("--profile", action="store_true")
    mode.add_argument("--devices", action="store_true")
    args = p.parse_args()
    if args.exe:
        result = capture(args.exe.resolve(), args.archive.resolve(),
                         args.output.resolve().with_suffix(".work"), args.profile, args.devices)
        with args.output.open("x", encoding="utf8") as out:
            out.write(json.dumps(result, separators=(",", ":"))+"\n")
    for row in verify(json.loads(args.output.read_text(encoding="utf8"))):
        print(row)
