"""仅操作新导出的 Dawnline 窗口。在三档物理尺寸验证交换链、菜单、重启和安装目录。"""
import argparse
import ctypes as C
from ctypes import wintypes as W
from pathlib import Path
import json
import time

from windows import U, require, settings, snapshot, test_window
from verify_settings import wait_for_language
from window_capture import capture_client


def resize(hwnd, guard, width, height):
    guard()
    inner, outer = W.RECT(), W.RECT()
    U.GetWindowRect(hwnd, C.byref(outer))
    U.GetClientRect(hwnd, C.byref(inner))
    require(U.SetWindowPos(hwnd, 1, 0, 0, width + outer.right - outer.left - inner.right,
                           height + outer.bottom - outer.top - inner.bottom, 0x12), "调整尺寸失败")
    time.sleep(0.7)
    guard()
    require(U.GetClientRect(hwnd, C.byref(inner)) and (inner.right, inner.bottom) == (width, height),
            "实际客户区尺寸不符")


def run(game, out):
    require(not out.is_relative_to(game), "输出必须在游戏目录以外")
    out.mkdir(parents=True, exist_ok=False)
    before = snapshot(game)
    game_id = json.loads((game / "game.json").read_text(encoding="utf8"))["game_id"]
    exe = game / "Dawnline.exe"
    with test_window(exe, out, caption="Dawnline") as (proc, hwnd, guard, post, click):
        def key(vk):
            scan = 1 | (U.MapVirtualKeyW(vk, 0) << 16)
            guard()
            require(U.PostMessageW(hwnd, 0x100, vk, scan) and
                    U.PostMessageW(hwnd, 0x101, vk, scan | 0xc0000000), "按键投递失败")
            time.sleep(0.55)

        for w, h in ((1280, 720), (1440, 900), (1920, 1080)):
            resize(hwnd, guard, w, h)
            capture_client(hwnd, guard, out / f"game-{w}.png")
            key(0x1b)
            capture_client(hwnd, guard, out / f"settings-{w}.png")
            key(0x1b)
        resize(hwnd, guard, 1280, 720)
        U.ShowWindow.argtypes = [W.HWND, C.c_int]
        U.ShowWindow(hwnd, 6)
        time.sleep(0.5)
        U.ShowWindow(hwnd, 9)
        time.sleep(1.2)
        capture_client(hwnd, guard, out / "restored.png")
        key(0x1b)
        click(870, 265)  # Русский
        capture_client(hwnd, guard, out / "draft.png")
        click(875, 620)
        wait_for_language(lambda: settings(out, game_id), "ru", guard)
        time.sleep(0.3)
        capture_client(hwnd, guard, out / "applied.png")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "游戏异常退出")
    with test_window(exe, out, caption="Dawnline") as (proc, hwnd, guard, post, _):
        resize(hwnd, guard, 1280, 720)
        capture_client(hwnd, guard, out / "restart.png")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "重开后退出异常")
    require(settings(out, game_id)["language"] == "ru" and before == snapshot(game),
            "重开丢失偏好或安装内容变化")
    print("原生窗口复验完成，请逐图复核", out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    run(args.game.resolve(), args.out.resolve())
