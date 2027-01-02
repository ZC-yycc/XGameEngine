"""在独立进程中轮换引擎。结果写入新目录，失败时留下日志和已完成的档位。"""
import argparse
import ctypes
import hashlib
import json
import math
import os
import re
import statistics
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE / "results"
DEFAULT_EXTENT = "1280x720"
EXTENTS = {f"{w}x{h}": (w, h) for w, h in ((1280, 720), (1600, 900), (1920, 1080))}
PROGRAMS = {
    "xgc": HERE.parents[1] / "target/release/examples/grid_bench.exe",
    "unity": OUT / "unity/Player/Grid.exe",
    "godot": OUT / "Grid.exe",
}


def metrics(path):
    rows = [tuple(map(int, line.split(","))) for line in path.read_text().splitlines()]
    setup, calls = rows[0]
    dt, update = zip(*rows[1:])
    if not all(0 < x and 0 <= y <= x for x, y in rows[1:]):
        raise ValueError(path)
    ordered = sorted(dt)

    def pct(p):
        return ordered[math.ceil(len(dt) * p / 100) - 1] / 1000

    return dict(fps=1e6 / statistics.mean(dt), p50=pct(50), p95=pct(95), p99=pct(99),
                updates=statistics.median(update) / 1000, setup=setup / 1000, draws=calls,
                frames=len(dt), worst=max(dt) / 1000)


def plan(counts, warm, frames):
    lines = []
    for arg in counts:
        if not re.fullmatch(r"[0-9]+[sdb]?", arg):
            raise ValueError(arg)
        n = int(arg.rstrip("sdb"))
        # 显式独立静态档可测到 XGC 当前 128 MiB 单批边界，每条实例记录 96 B。
        limit = {"s": (128 << 20) // 96, "b": 3_000_000}.get(arg[-1], 800_000)
        if not 100 <= n <= limit:
            raise ValueError(arg)
        cols = math.ceil(math.sqrt(n * 16 / 9))
        rows = math.ceil(n / cols)
        for flag in {"s": [0], "d": [1], "b": [2]}.get(arg[-1], [0, 1]):
            lines.append(f"{n} {flag} {cols} {rows} {warm} {frames}\n")
    if len(set(lines)) != len(lines) or not lines or min(warm, frames) < 1:
        raise ValueError(lines)
    return "".join(lines)


def cpu_times(handle):
    # Windows 以 100 ns 为单位记录累计时间，系统内核时间包含空闲。
    system = (ctypes.c_ulonglong * 3)()
    process = (ctypes.c_ulonglong * 4)()
    kernel = ctypes.windll.kernel32
    if not kernel.GetSystemTimes(*(ctypes.byref(system, 8 * i) for i in range(3))):
        raise ctypes.WinError()
    if not kernel.GetProcessTimes(handle, *(ctypes.byref(process, 8 * i) for i in range(4))):
        raise ctypes.WinError()
    return system[1] + system[2], system[0], process[2] + process[3]


def run(folder, engine, cases, timeout, threads=None, *, surface=None, checkpoint_interval=None,
        extent=DEFAULT_EXTENT, turn_frames=False, turn_reference=None, wall_depth=False, wall_scan=None,
        shadow_size=None, grey_wall=None):
    if extent not in EXTENTS or (extent != DEFAULT_EXTENT and engine != "xgc"):
        raise ValueError("实窗分辨率不受支持")
    # 子进程在程序目录启动，计划、输出和日志不能相对它的工作目录解析。
    folder = folder.resolve()
    folder.mkdir(parents=True)
    (folder / "plan.txt").write_bytes(cases.encode())
    player = PROGRAMS[engine]
    args = [player]
    if surface is not None:
        if engine != "xgc":
            raise ValueError("只有 XGC 实窗夹具支持作者表面函数")
        args.append(surface.resolve(strict=True))
    if engine == "unity":
        args += ["-force-vulkan", "-screen-fullscreen", "0", "-screen-width", "1280",
                 "-screen-height", "720", "-logFile", folder / "player.log"]
    if engine == "godot":
        args += ["--rendering-driver", "vulkan", "--log-file", folder / "player.log"]
    begin = time.monotonic()
    print(folder.name, time.strftime("%H:%M:%S"), flush=True)
    env = dict(os.environ, GRID_DIR=str(folder))
    # 旧有对照固定 720p，不能意外继承上一个实窗进程的尺寸。
    env.pop("XGC_GRID_EXTENT", None)
    if engine == "xgc" and extent != DEFAULT_EXTENT:
        env["XGC_GRID_EXTENT"] = extent
    # 只有显式姿态复核可改变运动序列。不可从父进程带入正式性能测试。
    env.pop("XGC_GRID_CHECKPOINTS", None)
    env.pop("XGC_GRID_TURN_FRAMES", None)
    env.pop("XGC_GRID_TURN_REFERENCE", None)
    env.pop("XGC_GRID_WALL_DEPTH", None)
    env.pop("XGC_GRID_WALL_SCAN", None)
    env.pop("XGC_GRID_SHADOW_SIZE", None)
    env.pop("XGC_GRID_GREY_WALL", None)
    if grey_wall is not None:
        if (grey_wall not in (1024, 2048, 4096) or engine != "xgc" or not turn_frames
                or not surface or not surface.is_dir() or extent != "1920x1080"
                or env.get("XGC_GRID_LAYOUT") != "turn" or turn_reference is not None
                or wall_scan is not None or wall_depth or shadow_size is not None):
            raise ValueError("中灰墙只用于独立转向读回")
        env["XGC_GRID_GREY_WALL"] = str(grey_wall)
    if shadow_size is not None:
        if (shadow_size not in (1024, 2048, 4096) or engine != "xgc" or turn_frames
                or not surface or not surface.is_dir() or extent != "1920x1080"
                or env.get("XGC_GRID_LAYOUT") not in ("interleaved", "turn")
                or "XGC_GRID_TRACE" in env or "XGC_GRID_PROBE" in env):
            raise ValueError("只在 1080p 海岸独立计时中改变阴影尺寸")
        env["XGC_GRID_SHADOW_SIZE"] = str(shadow_size)
    if wall_scan is not None:
        if (turn_reference is not None or not turn_frames or extent != "1920x1080"
                or not surface or not surface.is_dir() or not wall_scan.is_file()):
            raise ValueError("反查纹素需要单独的 1080p 海岸读回和墙面记录")
        env["XGC_GRID_WALL_SCAN"] = str(wall_scan.resolve(strict=True))
    if wall_depth:
        if turn_reference is None:
            raise ValueError("墙面深度需要几何对照")
        env["XGC_GRID_WALL_DEPTH"] = "1"
    if turn_reference is not None:
        if not turn_frames or extent != "1920x1080" or not surface or not surface.is_dir():
            raise ValueError("几何对照只用于 1080p 项目材质转向逐帧读回")
        env["XGC_GRID_TURN_REFERENCE"] = str(turn_reference.resolve(strict=True))
    if turn_frames:
        fields = cases.split()
        if (engine != "xgc" or env.get("XGC_GRID_LAYOUT") != "turn" or checkpoint_interval is not None
                or len(cases.splitlines()) != 1 or len(fields) != 6
                or fields[1] != "3" or fields[-2:] != ["24", "240"]):
            raise ValueError("转向回读只接受一个 240 帧多模型场景")
        env["XGC_GRID_TURN_FRAMES"] = "1"
    if checkpoint_interval is not None:
        if engine != "xgc" or checkpoint_interval < 4 or "XGC_GRID_PROBE" not in env:
            raise ValueError("姿态复核需要 XGC 分层探针和至少四帧间隔")
        env["XGC_GRID_CHECKPOINTS"] = str(checkpoint_interval)
    if engine == "xgc":
        if threads is None:
            env.pop("XGC_THREADS", None)
        else:
            env["XGC_THREADS"] = str(threads)
    with (folder / "console.log").open("wb") as log:
        with subprocess.Popen(args, cwd=player.parent, env=env,
                              stdout=log, stderr=subprocess.STDOUT) as child:
            # 只读当前子进程的工作集峰值（跨档累计，包含初始化与回读）。
            handle = ctypes.c_void_p(int(child._handle))
            counters = (ctypes.c_size_t * 12)()
            initial = cpu_times(handle)
            previous = initial
            started = last = time.monotonic()
            intervals = []
            peak = 0
            while child.poll() is None:
                if ctypes.windll.psapi.GetProcessMemoryInfo(
                        handle, counters, ctypes.sizeof(counters)):
                    peak = max(peak, counters[1])
                now = time.monotonic()
                # 父进程约每秒读一次累计 CPU 时间，保留原始增量以便区分短时争用。
                if now - last >= 1:
                    current = cpu_times(handle)
                    intervals.append([round((now - started) * 1000),
                                      *(x - y for x, y in zip(current, previous, strict=True))])
                    previous, last = current, now
                if now - begin > timeout:
                    child.kill()
                    raise TimeoutError(folder)
                time.sleep(.1)
            if child.returncode:
                raise RuntimeError((folder, child.returncode))
            total, idle, active = (x - y for x, y in zip(cpu_times(handle), initial))
    device = (folder / "device.txt").read_text(encoding="utf-8-sig").strip()
    print(device, flush=True)
    if (not all(item in device.lower() for item in ("vulkan", "vsync=0"))
            or not re.search(rf"(?<![0-9]){extent}(?![0-9])", device.lower())):
        raise ValueError(device)
    if engine == "xgc" and f"threads={threads or 1}" not in device.split():
        raise ValueError(f"播放器未确认请求的 {threads or 1} 线程配置")
    if turn_frames:
        if list(folder.glob("*.csv")):
            raise ValueError("逐帧回读不能产生正式计时")
        return {"device": device}
    if checkpoint_interval is not None:
        print("读取固定姿态，排除计时", flush=True)
        return {"device": device, "checkpoint_interval": checkpoint_interval}
    report = {"device": device, "peak_mib": peak / 2**20, "cases": {},
              "cpu_pct": 100 * active / total, "other_pct": 100 * (total - idle - active) / total}
    if intervals:
        report["cpu_intervals"] = intervals
    for line in cases.splitlines():
        n, moving, _, _, _, frames = line.split()
        key = f"{n}-{moving}"
        result = metrics(folder / f"{key}.csv")
        if result["frames"] != int(frames) or not (folder / f"{key}.png").is_file():
            raise ValueError(key)
        report["cases"][key] = result
        print(f"{key:10s} fps {result['fps']:7.1f} p50/95/99 ms {result['p50']:6.2f} "
              f"{result['p95']:6.2f} {result['p99']:6.2f} update {result['updates']:6.2f} "
              f"draws {result['draws']} setup {result['setup']:.0f}", flush=True)
    (folder / "report.json").write_text(json.dumps(report, indent=2))
    return report


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("batch")
    ap.add_argument("counts", nargs="+", help="数量，s 静态，d 动态，b 批量静态，默认静态和动态")
    ap.add_argument("--engines", nargs="+", choices=PROGRAMS, default=list(PROGRAMS))
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--warm", type=int, default=48)
    ap.add_argument("--frames", type=int, default=180)
    ap.add_argument("--timeout", type=int, default=300)
    opt = ap.parse_args()
    if opt.rounds < 1 or opt.timeout < 1 or len(set(opt.engines)) != len(opt.engines):
        ap.error("轮数和超时必须大于零，引擎不能重复")
    batch = OUT / opt.batch
    cases = plan(opt.counts, opt.warm, opt.frames)
    batch.mkdir()
    binaries = {f"{e}/{PROGRAMS[e].name}": PROGRAMS[e] for e in opt.engines}
    if "godot" in opt.engines:
        binaries["godot/Grid.pck"] = OUT / "Grid.pck"
    if "unity" in opt.engines:
        for name in ("UnityPlayer.dll", "Grid_Data/Managed/Assembly-CSharp.dll"):
            binaries[f"unity/{name}"] = PROGRAMS["unity"].parent / name
    hashes = {name: hashlib.sha256(p.read_bytes()).hexdigest() for name, p in binaries.items()}
    (batch / "run.json").write_text(json.dumps(dict(options=vars(opt), binaries=hashes), indent=2))
    for r in range(opt.rounds):
        for i in range(len(opt.engines)):
            engine = opt.engines[(r + i) % len(opt.engines)]
            run(batch / f"{r + 1}-{engine}", engine, cases, opt.timeout)


if __name__ == "__main__":
    main()
