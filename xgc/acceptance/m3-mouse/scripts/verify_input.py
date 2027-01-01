"""UI09 双实窗验收。只给本次启动的探针投递消息，不移动桌面指针或改剪贴板。"""
import argparse
import ctypes as ct
from ctypes import wintypes as win
from pathlib import Path
import os
import re
import subprocess
import time

user = ct.WinDLL("user32", use_last_error=True)
callback = ct.WINFUNCTYPE(win.BOOL, win.HWND, win.LPARAM)
user.EnumWindows.argtypes = [callback, win.LPARAM]
user.GetWindowThreadProcessId.argtypes = [win.HWND, ct.POINTER(win.DWORD)]
user.GetWindowTextW.argtypes = [win.HWND, win.LPWSTR, ct.c_int]
user.PostMessageW.argtypes = [win.HWND, win.UINT, win.WPARAM, win.LPARAM]
user.ClientToScreen.argtypes = [win.HWND, ct.POINTER(win.POINT)]


def owner(hwnd):
    pid = win.DWORD()
    user.GetWindowThreadProcessId(hwnd, ct.byref(pid))
    return pid.value


def windows(pid):
    found = {}

    @callback
    def visit(hwnd, unused):
        if owner(hwnd) == pid:
            text = ct.create_unicode_buffer(96)
            if user.GetWindowTextW(hwnd, text, len(text)):
                found[text.value] = hwnd
        return True

    if not user.EnumWindows(visit, 0):
        raise ct.WinError(ct.get_last_error())
    return found["XGC Input Source"], found["XGC Input Destination"]


def run(exe, out):
    path = out / "input-window.log"
    with path.open("xb") as log:
        proc = subprocess.Popen([str(exe)], stdout=log, stderr=subprocess.STDOUT,
                                env=dict(os.environ, XGC_WINDOWS_OUTPUT=str(out)),
                                creationflags=subprocess.CREATE_NO_WINDOW)

    def wait(pattern):
        stop = time.monotonic() + 16
        while time.monotonic() < stop:
            output = path.read_text(encoding="utf8", errors="replace")
            match = re.search(pattern, output)
            if match:
                return match
            if proc.poll() is not None:
                break
            time.sleep(0.03)
        raise RuntimeError(f"未收到 {pattern}\n{output}")

    def send(message, wparam=0, lparam=0):
        if proc.poll() is not None or owner(source) != proc.pid:
            raise RuntimeError("实窗已关闭或归属改变")
        if not user.PostMessageW(source, message, wparam, lparam):
            raise ct.WinError(ct.get_last_error())

    def key(code, receipt=None):
        scan = user.MapVirtualKeyW(code, 0)
        bits = (scan << 16) | 1
        # 先等窗口把按下与系统产生的字符消息配对，避免预先排队的抬键抢在字符前。
        send(0x100, code, bits)
        if receipt is not None:
            wait(receipt)
        send(0x101, code, bits | 0xC0000000)

    try:
        y = int(wait(r"ready drag_y=(\d+)").group(1))
        source, destination = windows(proc.pid)
        key(9)
        wait("focus=rename")
        key(13)
        wait("begin=1")
        wait("paint=selection")
        time.sleep(0.15)
        # 通过实际窗口的输入法消息检验空预编辑期间的确认键屏蔽。
        send(0x10D)
        send(0x10F)
        wait("preedit=true")
        key(13)
        send(0x10E)
        wait("preedit=false")
        key(ord("1"), "draft_bytes=1")
        key(ord("2"), "draft_bytes=2")
        key(13)
        wait("submit=1 focus_restored=true")
        key(13)
        wait("begin=2")
        key(ord("3"), r"begin=2[\r\n]+draft_bytes=1")
        key(27)
        wait("cancel=1 unchanged=true")

        # 客户区间的位移按实收坐标计算，不假定边框宽度、标题栏高度或桌面缩放。
        a, b = win.POINT(), win.POINT(32, 12)
        if not (user.ClientToScreen(source, ct.byref(a))
                and user.ClientToScreen(destination, ct.byref(b))):
            raise ct.WinError(ct.get_last_error())
        down = y << 16 | 32
        up = ((b.y - a.y) & 65535) << 16 | ((b.x - a.x) & 65535)
        send(0x200, 0, down)
        send(0x201, 1, down)
        send(0x200, 1, up)
        send(0x202, 0, up)
        wait("verified source=1 destination=1 duplicate=0")
        if proc.wait(timeout=15):
            raise RuntimeError("输入探针异常退出")
        print(path.read_text(encoding="utf8"))
    finally:
        if proc.poll() is None:
            if "source" in locals() and owner(source) == proc.pid:
                user.PostMessageW(source, 0x10, 0, 0)
            proc.wait(timeout=80)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    run(args.exe.resolve(strict=True), args.out)
