"""Windows Release 菜单交互回归。只操作新启动的独立游戏，固定物理尺寸和指针轨迹。"""
import argparse
import ctypes as C
from ctypes import wintypes as W
import json
from pathlib import Path
import time

from PIL import Image
from native_window import U, capture_client, require, snapshot, test_window


class Counters(C.Structure):
    # PROCESS_MEMORY_COUNTERS_EX2。旧版系统缺字段时拒绝以 0 通过。
    _fields_ = [("cb", W.DWORD), ("faults", W.DWORD)] + [
        (k, C.c_size_t) for k in ("peak", "ws", "pp", "p", "pn", "n", "page",
                                  "maxpage", "commit", "private_ws", "shared")]


memory = C.windll.psapi.GetProcessMemoryInfo
memory.argtypes = [W.HANDLE, C.POINTER(Counters), W.DWORD]
times = C.windll.kernel32.GetProcessTimes
times.argtypes = [W.HANDLE] + [C.POINTER(C.c_uint64)] * 4


def measure(game, out, rounds):
    require(rounds >= 3, "至少需要三轮，才能比较首次和重复交互")
    require(not out.is_relative_to(game), "证据目录不能放进游戏")
    out.mkdir(parents=True)
    before = snapshot(game)
    samples = []
    start = time.monotonic()
    with test_window(game / "Dawnline.exe", out, caption="Dawnline") as (proc, hwnd, guard, post, _):
        def sample(stage):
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
            samples.append(dict(stage=stage, seconds=time.monotonic() - start,
                                cpu_ms=(t[2].value + t[3].value) / 10000,
                                private_mib=m.private_ws / 2**20, commit_mib=m.commit / 2**20))

        def phase(stage, seconds, move=False):
            sample(stage)
            for step in range(seconds * 100):
                if move:
                    xy = 400 + step % 480 + (210 << 16)
                    require(U.PostMessageW(hwnd, 0x200, 0, xy), "移动消息投递失败")
                time.sleep(.01)
                if step % 10 == 9:
                    sample(stage)

        def escape():
            guard()
            scan = 1 | (U.MapVirtualKeyW(27, 0) << 16)
            require(U.PostMessageW(hwnd, 0x100, 27, scan)
                    and U.PostMessageW(hwnd, 0x101, 27, scan | 0xc0000000), "按键投递失败")

        def visible(label, opened):
            path = out / (label + ".png")
            capture_client(hwnd, guard, path)
            with Image.open(path) as image:
                # 设置面板左侧的纯色内边距。避免菜单根本没出现却通过预算。
                rgb = image.getpixel((321, 130))[:3]
                panel = all(abs(x - y) < 5 for x, y in zip(rgb, (31, 43, 57)))
                require(panel == opened, "菜单可见性不符 " + label)

        phase("warm", 6)
        phase("play", 14, True)
        phase("base", 6)
        for i in range(rounds):
            escape()
            phase(f"open{i}", 6 if not i else 1)
            visible(f"menu{i}", True)
            phase(f"move{i}", 20, True)
            escape()
            phase(f"close{i}", 3)
            visible(f"game{i}", False)
        post(0x10)
        require(proc.wait(timeout=10) == 0, "退出异常")
    require(snapshot(game) == before, "运行改写安装目录")
    rows = {}
    for s in samples:
        rows.setdefault(s["stage"], []).append(s)
    stats = {k: dict(peak=max(v["private_mib"] for v in vs),
                     commit=max(v["commit_mib"] for v in vs),
                     cpu_ms=vs[-1]["cpu_ms"] - vs[0]["cpu_ms"],
                     wall_s=vs[-1]["seconds"] - vs[0]["seconds"]) for k, vs in rows.items()}
    menu = [s for k, s in stats.items() if k.startswith(("open", "move", "close"))]
    baseline = rows["base"][-1]
    delta = max(s["peak"] for s in menu) - baseline["private_mib"]
    commit_delta = max(s["commit"] for s in menu) - baseline["commit_mib"]
    growth = stats[f"close{rounds-1}"]["peak"] - stats["close0"]["peak"]
    cpu_ms = sum(stats[f"move{i}"]["cpu_ms"] for i in range(rounds))
    report = dict(rounds=rounds, delta_mib=delta, growth_mib=growth,
                  commit_delta_mib=commit_delta, move_cpu_ms=cpu_ms, stats=stats, samples=samples)
    (out / "results.json").write_text(json.dumps(report, indent=2), encoding="utf8")
    print(f"rounds={rounds}, peak delta={delta:.2f} MiB, repeat growth={growth:.2f} MiB, "
          f"peak commit delta={commit_delta:.2f} MiB, move CPU={cpu_ms:.2f} ms")
    require(delta <= 50 and growth <= 10, "菜单额外驻留超过 50 MiB 或重复增长超过 10 MiB")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--rounds", type=int, default=3, help="完整开关轮数，至少三轮")
    args = parser.parse_args()
    measure(args.game.resolve(), args.out.resolve(), args.rounds)
