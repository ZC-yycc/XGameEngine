"""UI14 双屏验收。仅给本批自己的窗口投递消息，显式保存后重新启动。"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import time

from verify_input import callback, ct, owner, user, win

user.MonitorFromWindow.argtypes = [win.HWND, win.DWORD]
user.MonitorFromWindow.restype = win.HANDLE
user.GetDpiForWindow.argtypes = [win.HWND]
user.GetWindowRect.argtypes = [win.HWND, ct.POINTER(win.RECT)]
user.GetClientRect.argtypes = [win.HWND, ct.POINTER(win.RECT)]
user.SetWindowPos.argtypes = [win.HWND, win.HWND, ct.c_int, ct.c_int, ct.c_int, ct.c_int, win.UINT]
user.SetThreadDpiAwarenessContext.argtypes = [win.HANDLE]
user.SetThreadDpiAwarenessContext.restype = win.HANDLE


def run(exe, out, width, mode, missing=False):
    path = out / f"{mode}.log"
    layout = out / "XGC/Editor/layout.json"
    restart = mode == "restart"
    if restart:
        saved = layout.read_bytes()
    with path.open("xb") as log:
        proc = subprocess.Popen([str(exe), width, mode], stdout=log, stderr=subprocess.STDOUT,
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

    def move(hwnd, origin, monitor, dpi):
        # 只移动自己的浮窗，不激活、不改变层级或手动设置大小。跨屏缩放由原生事件循环处理。
        if not hwnd or owner(hwnd) != proc.pid or proc.poll() is not None:
            raise RuntimeError("无法确认浮窗归属")
        if not user.SetWindowPos(hwnd, None, *origin, 0, 0, 0x15):
            raise ct.WinError(ct.get_last_error())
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

    def mouse(hwnd, point, end=None):
        def encode(x, y):
            if not (-32768 <= x < 32768 and -32768 <= y < 32768):
                raise RuntimeError("鼠标坐标越界")
            return ((y & 65535) << 16) | (x & 65535)
        start = last = encode(*point)
        send(hwnd, 0x200, 0, start)
        send(hwnd, 0x201, 1, start)
        if end:
            x, y = screen(hwnd)
            last = encode(end[0] - x, end[1] - y)
            send(hwnd, 0x200, 1, last)
        send(hwnd, 0x202, 0, last)

    try:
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
        original = screen(floating)
        if restart:
            send(floating, 0x10)
        else:
            outer = win.RECT()
            if not user.GetWindowRect(floating, ct.byref(outer)):
                raise ct.WinError(ct.get_last_error())
            move(floating, (96, 80), ids[0], dpi[0])
            move(floating, (outer.left, outer.top), ids[1], dpi[1])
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
        return original, dpi
    finally:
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
    phases.add_argument("--prepare", action="store_true", help="保存副屏布局，退出后等待断屏")
    phases.add_argument("--disconnected", action="store_true", help="断开副屏后在原目录重启")
    phases.add_argument("--missing-name", action="store_true", help="只在新的隔离目录模拟已保存的屏幕名失效")
    args = parser.parse_args()
    if not user.SetThreadDpiAwarenessContext(-4):
        raise ct.WinError(ct.get_last_error())
    folder = args.out.resolve()
    if args.disconnected:
        if user.GetSystemMetrics(80) != 1:
            raise RuntimeError("断屏验收要求只剩一台显示器")
        run(args.exe, folder, args.width, "restart", True)
    else:
        folder.mkdir(parents=True, exist_ok=False)
        result = run(args.exe, folder, args.width, "drag")
        if args.missing_name:
            file = folder / "XGC/Editor/layout.json"
            model = json.loads(file.read_bytes())
            model["windows"][1]["placement"]["display"] = "Unavailable display"
            file.write_text(json.dumps(model), encoding="utf8")
            print("synthetic_missing_name=true")
            run(args.exe, folder, args.width, "restart", True)
        elif not args.prepare:
            if run(args.exe, folder, args.width, "restart") != result:
                raise RuntimeError("重新启动时窗口位置或 DPI 改变")
