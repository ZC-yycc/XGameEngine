"""UI14 双屏验收。仅给本批自己的窗口投递消息，显式保存后重新启动。"""
import argparse
import json
import math
import os
from pathlib import Path
import re
import subprocess
import time

from floating_display import check_restart, check_windows, prepared, verify_prepared
from verify_input import callback, ct, owner, user, win

user.MonitorFromWindow.argtypes = [win.HWND, win.DWORD]
user.MonitorFromWindow.restype = win.HANDLE
user.GetDpiForWindow.argtypes = [win.HWND]
user.GetWindowRect.argtypes = [win.HWND, ct.POINTER(win.RECT)]
user.GetClientRect.argtypes = [win.HWND, ct.POINTER(win.RECT)]
user.SetWindowPos.argtypes = [win.HWND, win.HWND, ct.c_int, ct.c_int, ct.c_int, ct.c_int, win.UINT]
user.SetThreadDpiAwarenessContext.argtypes = [win.HANDLE]
user.SetThreadDpiAwarenessContext.restype = win.HANDLE


class MonitorInfo(ct.Structure):
    _fields_ = [("size", win.DWORD), ("bounds", win.RECT), ("work", win.RECT),
                ("flags", win.DWORD), ("name", win.WCHAR * 32)]


user.GetMonitorInfoW.argtypes = [win.HANDLE, ct.POINTER(MonitorInfo)]
user.IsWindowVisible.argtypes = user.IsIconic.argtypes = [win.HWND]


def run(exe, out, width, mode, missing=False, recovery=False, resized=False):
    path = out / f"{mode}.log"
    layout = out / "XGC/Editor/layout.json"
    restart = mode == "restart"
    if restart:
        saved = layout.read_bytes()
    # 保存的主窗必须覆盖不同的启动尺寸，不能靠重复传入相同参数通过。
    initial = width
    if restart and not recovery:
        initial = "1440" if width == "1280" else "1280"
    with path.open("xb") as log:
        proc = subprocess.Popen([str(exe), initial, mode], stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT,
                                env=dict(os.environ, LOCALAPPDATA=str(out), XDG_STATE_HOME=str(out),
                                         APPDATA=str(out), XGC_WINDOWS_OUTPUT=str(out)),
                                creationflags=subprocess.CREATE_NO_WINDOW)

    def wait(pattern):
        stop = time.monotonic() + 32
        while time.monotonic() < stop:
            output = path.read_text(encoding="utf8", errors="replace")
            match = re.search(pattern, output)
            if match:
                return tuple(map(int, match.groups()))
            if proc.poll() is not None:
                break
            time.sleep(0.03)
        raise RuntimeError(f"未收到 {pattern}\n{output}")

    def window(title):
        found = []

        @callback
        def visit(hwnd, unused):
            if owner(hwnd) == proc.pid:
                text = ct.create_unicode_buffer(96)
                if user.GetWindowTextW(hwnd, text, len(text)) and text.value == title:
                    found.append(hwnd)
            return True

        if not user.EnumWindows(visit, 0):
            raise ct.WinError(ct.get_last_error())
        return found[0] if len(found) == 1 else None

    def send(hwnd, message, key=0, pos=0):
        if not hwnd or proc.poll() is not None or owner(hwnd) != proc.pid:
            raise RuntimeError("浮窗已经关闭或进程发生变化")
        if not user.PostMessageW(hwnd, message, key, pos):
            raise ct.WinError(ct.get_last_error())

    def screen(hwnd, point=(0, 0)):
        p = win.POINT(*point)
        if not user.ClientToScreen(hwnd, ct.byref(p)):
            raise ct.WinError(ct.get_last_error())
        return p.x, p.y

    def geometry(hwnd):
        info, size = MonitorInfo(), win.RECT()
        info.size = ct.sizeof(info)
        if (not hwnd or owner(hwnd) != proc.pid or proc.poll() is not None
                or not user.IsWindowVisible(hwnd) or user.IsIconic(hwnd)):
            raise RuntimeError("窗口关闭、隐藏或已最小化")
        if (not user.GetMonitorInfoW(user.MonitorFromWindow(hwnd, 0), ct.byref(info))
                or not user.GetClientRect(hwnd, ct.byref(size))):
            raise ct.WinError(ct.get_last_error())
        r = info.bounds
        return dict(display=info.name, bounds=[r.left, r.top, r.right, r.bottom],
                    origin=list(screen(hwnd)), client=[size.right, size.bottom],
                    dpi=user.GetDpiForWindow(hwnd))

    def position(hwnd, origin):
        # 仅移动自己的窗口，不激活、不改变层级或手动设置大小。
        if not hwnd or owner(hwnd) != proc.pid or proc.poll() is not None:
            raise RuntimeError("无法确认窗口归属")
        if not user.SetWindowPos(hwnd, None, *origin, 0, 0, 0x15):
            raise ct.WinError(ct.get_last_error())

    def move(hwnd, origin, monitor, dpi):
        position(hwnd, origin)
        size = win.RECT()
        stop = time.monotonic() + 8
        while time.monotonic() < stop:
            if (user.MonitorFromWindow(hwnd, 0) == monitor and user.GetDpiForWindow(hwnd) == dpi
                    and user.GetClientRect(hwnd, ct.byref(size))
                    and abs(size.right * 96 / dpi - 520) <= 1
                    and abs(size.bottom * 96 / dpi - 560) <= 1):
                print(f"moved origin={origin} dpi={dpi} client={size.right}x{size.bottom}")
                return
            time.sleep(0.05)
        raise RuntimeError("跨屏移动后的客户区或缩放不符合预期")

    batch = 0

    def mouse(hwnd, point, end=None, *, leave=False, cancel=False):
        nonlocal batch

        def encode(x, y):
            if not (-32768 <= x < 32768 and -32768 <= y < 32768):
                raise RuntimeError("鼠标坐标越界")
            return ((y & 65535) << 16) | (x & 65535)
        start = last = encode(*point)
        if end:
            x, y = screen(hwnd)
            last = encode(end[0] - x, end[1] - y)
        # 真实光标可能在窗口外。先排好一组消息，避免系统跟踪的离窗事件插进按下与松开之间。
        batch += 1
        proc.stdin.write(b"begin\n")
        proc.stdin.flush()
        wait(rf"queue={batch}\b")
        try:
            if leave:
                send(hwnd, 0x2A3)
            send(hwnd, 0x200, 0, start)
            send(hwnd, 0x201, 1, start)
            if end:
                send(hwnd, 0x200, 1, last)
            if cancel:
                send(hwnd, 0x2A3)
            send(hwnd, 0x202, 0, last)
        finally:
            proc.stdin.write(b"end\n")
            proc.stdin.flush()

    def drag_resized(main, floating, tab):
        # 改变测试浮窗的客户区。之后只投递页签拖动，窗口的位置和跨屏尺寸由编辑器决定。
        source = geometry(floating)
        outer = win.RECT()
        if not user.GetWindowRect(floating, ct.byref(outer)):
            raise ct.WinError(ct.get_last_error())
        pixels = [round(d * source["dpi"] / 96) for d in (712, 656)]
        width = outer.right - outer.left + pixels[0] - source["client"][0]
        height = outer.bottom - outer.top + pixels[1] - source["client"][1]
        if not user.SetWindowPos(floating, None, 0, 0, width, height, 0x16):
            raise ct.WinError(ct.get_last_error())
        stop = time.monotonic() + 8
        while geometry(floating)["client"] != pixels:
            if time.monotonic() >= stop:
                raise RuntimeError("浮窗未达到测试尺寸")
            time.sleep(0.03)
        home = geometry(main)
        # 主窗覆盖整屏时右下角会触发停靠，改为只在副屏验证独立移动。
        targets = [source]
        if any(x + d < edge - 8 for x, d, edge in zip(home["origin"], home["client"], home["bounds"][2:])):
            targets.insert(0, home)
        for target in targets:
            before = geometry(floating)
            # 小屏允许缩小到能容纳标题栏和任务栏的最大客户区。返回时保留当前大小。
            scale = target["dpi"] / 96
            allowance = [math.ceil(d * scale) for d in (24, 96)]
            bounds = target["bounds"]
            expected = [min(d * target["dpi"] / before["dpi"], bounds[i + 2] - bounds[i] - allowance[i])
                        for i, d in enumerate(before["client"])]
            end = tuple(v - 8 for v in bounds[2:])
            start = tuple(round(v * before["dpi"] / source["dpi"]) for v in tab)
            mouse(floating, start, end)
            stop = time.monotonic() + 8
            while True:
                current = geometry(floating)
                if (current["origin"] != before["origin"] and current["display"] == target["display"]
                        and current["dpi"] == target["dpi"]
                        and all(abs(n - d) <= 1 for n, d in zip(current["client"], expected))):
                    break
                if time.monotonic() >= stop:
                    raise RuntimeError(f"拖动后浮窗未保留大小或未移到目标屏 {before} -> {current}")
                time.sleep(0.03)
            print(f"resized target={end} observed={json.dumps(current)}")
            check_windows(home, current, target is home)
            for i, d in enumerate(current["client"]):
                if bounds[i + 2] - current["origin"][i] - d > allowance[i] + 1:
                    raise RuntimeError(f"浮窗未移到目标屏右下角 {current}")
            if geometry(main) != home or window("Inspector 2") != floating:
                raise RuntimeError("移动独立浮窗时主窗位置改变或浮窗被替换")

    def recover():
        # 仅在当前新目录修改本次保存的格式标识。检查失败提示已经绘制才继续操作。
        phase = "fallback" if restart else "initial"
        pattern = r"phase={} .*?save=(\d+),(\d+) load=(\d+),(\d+)"
        sx, sy, lx, ly = wait(pattern.format(phase))
        main = window("XGC Floating Test")
        if not main:
            raise RuntimeError("找不到主窗口")

        def check_frame(name):
            if wait(pattern.format(name)) != (sx, sy, lx, ly):
                raise RuntimeError("布局反馈导致按钮移动")
            if owner(main) != proc.pid or window("Inspector 2"):
                raise RuntimeError("出现多余的浮窗或主窗口被替换")

        if restart:
            if layout.read_bytes() != saved:
                raise RuntimeError("启动时覆盖了损坏的布局")
            # Windows 打开的只读句柄禁止替换该文件，释放后可以就地重试。
            with layout.open("rb") as held:
                mouse(main, (sx, sy))
                check_frame("denied")
                if held.read() != saved or layout.read_bytes() != saved:
                    raise RuntimeError("保存失败后原文件已变化")
            # 明确投递离窗，再从上次坐标入窗，防止依靠一像素偏移绕过同点重试。
            mouse(main, (sx, sy), leave=True)
            check_frame("saved")
            current = layout.read_bytes()
            model = json.loads(current)
            if (model["format"] != "xgc-ui/workspace/1" or len(model["windows"]) != 1
                    or model["instances"] or model["hidden"]):
                raise RuntimeError("保存失败后未能重试并写入默认布局")
            mouse(main, (lx, ly))
            check_frame("loaded")
        else:
            # 按下后离窗应取消保存。下一批在同一位置重新进入后才能提交。
            mouse(main, (sx, sy), cancel=True)
            wait(r"captured=Some.*?\n.*?CursorLeft[^\n]*\n.*?captured=None.*?busy=false")
            if layout.exists():
                raise RuntimeError("离窗取消仍写入布局")
            mouse(main, (sx, sy))
            check_frame("saved")
            data = json.loads(layout.read_bytes())
            if data["format"] != "xgc-ui/workspace/1" or len(data["instances"]) != 1:
                raise RuntimeError("没有保存两份检查器的当前布局")
            data["format"] = "unsupported"
            current = json.dumps(data).encode("utf8")
            layout.write_bytes(current)
            mouse(main, (lx, ly))
            check_frame("rejected")
        send(main, 0x10)
        if proc.wait(timeout=25) or layout.read_bytes() != current:
            raise RuntimeError("退出失败或自动覆盖了文件")
        print(path.read_text(encoding="utf8"))

    try:
        if recovery:
            return recover()
        if not restart:
            point = wait(r"phase=initial point=(\d+),(\d+)")
            mouse(window("XGC Floating Test"), point, wait(r"away=(-?\d+),(-?\d+)"))
        tab = wait(r"phase=float point=(\d+),(\d+)")
        x, y, sx, sy = wait(r"phase=main point=(\d+),(\d+) save=(\d+),(\d+)")
        main, floating = window("XGC Floating Test"), window("Inspector 2")
        if not main or not floating:
            raise RuntimeError("未找到唯一主窗和浮窗")
        ids = [user.MonitorFromWindow(h, 0) for h in (main, floating)]
        dpi = [user.GetDpiForWindow(h) for h in (main, floating)]
        print(f"{width} {mode} dpi={dpi} main={screen(main)} float={screen(floating)}")
        if not all(ids) or not all(dpi) or (ids[0] == ids[1]) != missing:
            raise RuntimeError("窗口所在屏幕与预期不符")
        if not restart:
            outer = win.RECT()
            if not user.GetWindowRect(floating, ct.byref(outer)):
                raise ct.WinError(ct.get_last_error())
            move(floating, (96, 80), ids[0], dpi[0])
            move(floating, (outer.left, outer.top), ids[1], dpi[1])
            if resized:
                drag_resized(main, floating, tab)
            current = geometry(main)
            left, top, right, bottom = current["bounds"]
            w, h = current["client"]
            offset = (left + max(0, min(80, right - left - w)), top + max(0, min(56, bottom - top - h)))
            position(main, offset)
            if screen(main) != offset:
                raise RuntimeError("主窗没有移动至保存位置")
        observed = dict(main=geometry(main), floating=geometry(floating))
        print(f"initial_width={initial} observed={json.dumps(observed)}")
        check_windows(observed["main"], observed["floating"], missing)
        if restart:
            send(floating, 0x10)
        else:
            mouse(main, (sx, sy))
            wait("command=Save")
            saved = layout.read_bytes()
            model = json.loads(saved)
            if len(model["windows"]) != 2 or model["format"] != "xgc-ui/workspace/1":
                raise RuntimeError("保存的不是当前双窗布局")
            mouse(floating, tab, screen(main, (x, y)))
        wait("phase=returned")
        if window("Inspector 2") or user.MonitorFromWindow(main, 0) != ids[0]:
            raise RuntimeError("浮窗未回收或主窗发生迁移")
        send(main, 0x10)
        if proc.wait(timeout=25) or layout.read_bytes() != saved:
            raise RuntimeError("退出失败或自动写回了布局")
        print(path.read_text(encoding="utf8"))
        return observed
    finally:
        proc.stdin.close()
        if proc.poll() is None:
            handle = window("XGC Floating Test")
            if handle:
                send(handle, 0x10)
            proc.wait(timeout=100)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--width", choices=["1280", "1440", "1920"], required=True)
    phases = parser.add_mutually_exclusive_group()
    phases.add_argument("--resized", action="store_true", help="放大现有浮窗并用页签拖至屏幕边缘")
    phases.add_argument("--prepare", action="store_true", help="保存副屏布局，退出后等待断屏")
    phases.add_argument("--disconnected", action="store_true", help="断开副屏后在原目录重启")
    phases.add_argument("--missing-name", action="store_true", help="只在新的隔离目录模拟已保存的屏幕名失效")
    phases.add_argument("--recovery", action="store_true", help="验证手动加载、启动警告和保存失败重试")
    args = parser.parse_args()
    if not user.SetThreadDpiAwarenessContext(-4):
        raise ct.WinError(ct.get_last_error())
    folder = args.out.resolve()
    if args.recovery:
        folder.mkdir(parents=True, exist_ok=False)
        for mode in ("drag", "restart"):
            run(args.exe, folder, args.width, mode, recovery=True)
    elif args.disconnected:
        if user.GetSystemMetrics(80) != 1:
            raise RuntimeError("断屏验收要求只剩一台显示器")
        primary = verify_prepared(args.exe, folder, args.width)
        after = run(args.exe, folder, args.width, "restart", True)
        if after["main"]["display"] != primary:
            raise RuntimeError("保留的显示器与原主屏不一致")
        (folder / "disconnected.json").write_text(json.dumps(after, indent=2), encoding="utf8")
    else:
        folder.mkdir(parents=True, exist_ok=False)
        if user.GetSystemMetrics(80) < 2:
            raise RuntimeError("跨屏测试需要连接第二台显示器")
        result = run(args.exe, folder, args.width, "drag", resized=args.resized)
        if args.missing_name:
            file = folder / "XGC/Editor/layout.json"
            model = json.loads(file.read_bytes())
            model["windows"][1]["placement"]["display"] = "Unavailable display"
            file.write_text(json.dumps(model), encoding="utf8")
            print("synthetic_missing_name=true")
            run(args.exe, folder, args.width, "restart", True)
        elif args.prepare:
            if user.GetSystemMetrics(80) != 2:
                raise RuntimeError("断屏准备要求恰好连接两台显示器")
            record = prepared(args.exe, folder, args.width, result)
            (folder / "prepared.json").write_text(json.dumps(record, indent=2), encoding="utf8")
        else:
            check_restart(result, run(args.exe, folder, args.width, "restart"))
