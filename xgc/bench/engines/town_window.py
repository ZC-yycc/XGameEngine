"""独立包的实窗回放，区分重绘返回、时间推进以及新贴图列进入的那次重绘。"""
import argparse
from math import ceil
import json
import os
from pathlib import Path
import re
import subprocess

from cell_town import digest


def capture(exe, archive, root):
    root.mkdir()
    snapshots = [digest(exe), digest(archive)]
    runs = []
    for i in range(5):
        home = root / str(i)
        home.mkdir()
        env = dict(os.environ, XGC_TOWN=str(archive), XGC_TOWN_HOME=str(home),
                   LOCALAPPDATA=str(home), APPDATA=str(home), XGC_THREADS="1", RUST_TEST_THREADS="1")
        cmd = [exe, "window::display::save_window::presented_town", "--ignored", "--exact", "--nocapture"]
        p = subprocess.run(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=75)
        (home / "window.log").write_bytes(p.stdout)
        if p.returncode or b"1 passed" not in p.stdout:
            raise RuntimeError(p.stdout.decode("utf8", errors="replace")[-1200:])
        line, = re.findall(rb"town=(\{.+\})", p.stdout)
        run = json.loads(line)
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
            crossing = (end-last, parts[2])
        previous, last = b, end
    if previous < 1249 or crossing is None:
        raise ValueError("未走完路线")
    def p99(rows):
        return round(sorted(rows)[ceil(len(rows)*.99)-1]/1e6, 4)
    return dict(draws=len(gaps)+1, repeat=repeated, catchup=catchup,
                first_ms=round(run["frames"][0][1]/1e6, 3),
                p99_ms=[p99(r) for r in (gaps, steps, calls, *zip(*segments))],
                max_ms=round(max(gaps)/1e6, 4), late=sum(g*60 > 10**9 for g in gaps),
                crossing_ms=[round(d/1e6, 4) for d in crossing])


def verify(data):
    runs = data["runs"]
    if len(runs) != 5 or len({r["frames"][0][1] for r in runs}) != 5:
        raise ValueError("应为五个独立进程")
    for run in runs:
        if run["gpu"] != runs[0]["gpu"] or run["state"] != runs[0]["state"]:
            raise ValueError("实窗回访状态或设备不一致")
    return [summary(r) for r in runs]


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("output", type=Path)
    p.add_argument("--exe", type=Path)
    p.add_argument("--archive", type=Path)
    args = p.parse_args()
    if args.exe:
        result = capture(args.exe.resolve(), args.archive.resolve(), args.output.resolve().with_suffix(".work"))
        with args.output.open("x", encoding="utf8") as out:
            out.write(json.dumps(result, separators=(",", ":"))+"\n")
    for row in verify(json.loads(args.output.read_text(encoding="utf8"))):
        print(row)
