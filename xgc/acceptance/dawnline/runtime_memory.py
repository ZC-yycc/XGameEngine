"""Windows 正式游戏起始场景，固定窗口与存档，基线包含首屏 HUD、声音和持续运行。"""
import argparse
import ctypes as C
from ctypes import wintypes as W
import json
from pathlib import Path
import statistics
import time

from PIL import Image
from native_window import U, capture_client, require, snapshot, test_window


# 仅用于这两款起始场景的同机回归，依据与实测范围见决策记录。
PEAK_LIMIT_MIB = 180


class Counters(C.Structure):
    # PROCESS_MEMORY_COUNTERS_EX2。旧版系统缺字段时拒绝以 0 通过。
    _fields_ = [("cb", W.DWORD), ("faults", W.DWORD)] + [
        (k, C.c_size_t) for k in ("peak", "ws", "pp", "p", "pn", "n", "page",
                                  "maxpage", "commit", "private_ws", "shared")]


memory = C.windll.psapi.GetProcessMemoryInfo
memory.argtypes = [W.HANDLE, C.POINTER(Counters), W.DWORD]
times = C.windll.kernel32.GetProcessTimes
times.argtypes = [W.HANDLE] + [C.POINTER(C.c_uint64)] * 4


def read_process(proc, hwnd, guard):
    guard()
    rect = W.RECT()
    require(U.GetClientRect(hwnd, C.byref(rect)) and
            (rect.right, rect.bottom) == (1280, 720), "窗口尺寸发生变化")
    m = Counters()
    m.cb = C.sizeof(m)
    t = [C.c_uint64() for _ in range(4)]
    handle = int(proc._handle)
    require(memory(handle, C.byref(m), m.cb) and 0 < m.private_ws <= m.ws
            and times(handle, *(C.byref(v) for v in t)), "无法读取专用工作集或 CPU 时间")
    return dict(private_mib=m.private_ws / 2**20, total_mib=m.ws / 2**20,
                commit_mib=m.commit / 2**20, cpu_ms=(t[2].value + t[3].value) / 10000)


def run(game, out):
    require(not out.is_relative_to(game), "证据目录不能放进游戏")
    names = [name for name in ("Dawnline", "XGame") if (game / (name + ".exe")).is_file()]
    require(len(names) == 1, "需要一份独立成品")
    name = names[0]
    before = snapshot(game)
    out.mkdir(parents=True)
    samples = []
    with test_window(game / (name + ".exe"), out, caption=name) as (proc, hwnd, guard, post, _):
        time.sleep(5)
        start = time.monotonic()
        while True:
            row = read_process(proc, hwnd, guard)
            elapsed = time.monotonic() - start
            samples.append(dict(seconds=elapsed, **row))
            if elapsed >= 12:
                break
            time.sleep(.1)
        path = out / "game.png"
        capture_client(hwnd, guard, path)
        with Image.open(path) as im:
            colors = im.convert("RGB").resize((64, 36)).getcolors(2304)
            require(im.size == (1280, 720) and len(colors) > 32, "画面为空")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "退出异常")
    require(snapshot(game) == before, "运行改写安装目录")
    require(len(samples) >= 100, "采样频率不足")
    stats = {k: statistics.median(s[k] for s in samples)
             for k in ("private_mib", "total_mib", "commit_mib")}
    stats["peak"] = max(s["private_mib"] for s in samples)
    stats["cpu_ms_per_s"] = (samples[-1]["cpu_ms"] - samples[0]["cpu_ms"]) / elapsed
    report = dict(game=name, stats=stats, samples=samples)
    (out / "results.json").write_text(json.dumps(report, indent=2), encoding="utf8")
    print(name, {k: round(v, 2) for k, v in stats.items()})
    require(stats["peak"] <= PEAK_LIMIT_MIB, f"初始场景私有工作集超过 {PEAK_LIMIT_MIB} MiB")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    run(args.game.resolve(), args.out.resolve())
