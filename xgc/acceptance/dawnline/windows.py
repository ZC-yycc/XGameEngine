"""向《破晓航线》独立程序的窗口投递实际输入，保留六语截图供人工复核。"""
import argparse
import ctypes as C
from ctypes import wintypes as W
import json
import os
from pathlib import Path
import re
import shutil
import sys
import time

from PIL import Image, ImageGrab

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "m3-mouse/scripts"))
from verify import idle_ms, require, U, write
from verify_close import test_window
from verify_settings import settings, snapshot

LANGUAGES = {
    "zh-CN": (467, 185), "zh-TW": (640, 185), "en": (810, 185),
    "ja": (467, 221), "ko": (640, 221), "ru": (810, 221),
}


def capture(hwnd, guard, path, box=(32, 32, 380, 197)):
    """只截本进程客户区的指定面板，遮挡时停止。"""
    guard()
    l, t, r, b = box
    # 把面板移到屏幕左上角，避开桌面中间的其他应用弹窗。
    frame, origin = W.RECT(), W.POINT()
    require(U.GetWindowRect(hwnd, C.byref(frame)) and U.ClientToScreen(hwnd, C.byref(origin)),
            "测试窗口边框定位失败")
    x = frame.left - origin.x + 2 - l
    y = frame.top - origin.y + 2 - t
    require(U.SetWindowPos(hwnd, -1, x, y, 0, 0, 0x51), "测试窗口定位失败")
    try:
        time.sleep(0.3)
        guard()
        p = W.POINT()
        require(U.ClientToScreen(hwnd, C.byref(p)), "客户区定位失败")
        def covered():
            for x in range(l, r, 9):
                for y in range(t, b, 9):
                    if U.GetAncestor(U.WindowFromPoint(W.POINT(p.x+x, p.y+y)), 2) != hwnd:
                        return x, y

        deadline = time.monotonic() + 2
        while (point := covered()) is not None:
            guard()
            require(time.monotonic() < deadline, f"{path.name} 在 {point} 被遮挡，请用空闲桌面复核")
            time.sleep(0.1)
        ImageGrab.grab(bbox=(p.x+l, p.y+t, p.x+r, p.y+b)).save(path)
        with Image.open(path) as saved:
            saved.verify()
    finally:
        guard()
        U.SetWindowPos(hwnd, 1, 8, 25, 0, 0, 0x11)


def observe_save(path):
    """从 Windows 目录项取变更信号。轮询不打开旧档，以免妨碍原子替换。"""
    try:
        with os.scandir(path.parent) as entries:
            for entry in entries:
                if entry.name == path.name:
                    info = entry.stat(follow_symlinks=False)
                    return info.st_mtime_ns, info.st_size
    except FileNotFoundError:
        pass
    return None


def run(exe, home, game_id, language, save_errors=False, close_errors=False):
    home.mkdir()
    slot = home / "XGC/Player" / game_id / "Saves/ridge.sav"
    last_seen = None

    def progress():
        if not slot.exists():
            return None
        found = re.search(r'"leg": Number\((\d+)(?:\.0)?\)', slot.read_text(encoding="utf8"))
        require(found, "未识别存档进度")
        return int(found[1])

    def check(expected):
        nonlocal last_seen
        last_seen = observe_save(slot)
        require(settings(home, game_id)["language"] == language, "语言偏好未保存")
        actual = progress()
        if actual != expected and proc.poll() is None:
            shot(f"failure-{actual}")
        require(actual == expected, f"{language} 预期进度 {expected}，实际为 {actual}")

    def saved(expected):
        # 输入投递后可能还在写临时文件。仅在主动保存设置、推进或重玩时等待。
        start = time.perf_counter()
        config = home / "XGC/Player" / game_id / "settings.json"
        while time.perf_counter() - start < 2:
            if config.exists() and (expected is None or observe_save(slot) != last_seen):
                break
            guard()
            time.sleep(0.02)
        check(expected)
        print(language, f"确认进度 {expected} 等待 {time.perf_counter()-start:.3f} s", flush=True)

    def key(vk, down):
        guard()
        # 播放器失焦时清除按键。PostMessage 成功只说明系统收到消息。
        require(U.GetForegroundWindow() == hwnd, f"{language} 游戏失去焦点，本次按键结果无效")
        scan = 1 | (U.MapVirtualKeyW(vk, 0) << 16)
        require(U.PostMessageW(hwnd, 0x100 if down else 0x101, vk,
                               scan | (0 if down else 0xc0000000)), "按键投递失败")

    def press(vk, duration=0.1):
        key(vk, True)
        time.sleep(duration)
        key(vk, False)
        time.sleep(0.5)

    def forward(jumps):
        # 截图后窗口回到底层，先等重绘，再开始计时。
        time.sleep(0.35)

        def until(t):
            time.sleep(max(0, t + start - time.perf_counter()))

        key(ord("D"), True)
        start = time.perf_counter()
        try:
            for i in range(jumps):
                if i == 3:
                    # 实窗卡顿时只追有限步。连续六跳全程按住 D，用第二座信标的实际
                    # 落盘时刻校准后半段，避免用墙钟累计误差。未到达则立即报错。
                    until(2.8)
                    while observe_save(slot) == last_seen and time.perf_counter() - start < 4:
                        time.sleep(0.015)
                    arrived = time.perf_counter()
                    check(2)
                    print(language, f"第二座信标 {arrived-start:.3f} s", flush=True)
                    start = arrived - 3
                until(i + 0.10)
                key(32, True)
                until(i + 0.24)
                key(32, False)
            until(jumps)
        finally:
            key(ord("D"), False)
        time.sleep(0.5)

    def shot(name, *args):
        capture(hwnd, guard, home / (name + ".png"), *args)

    def request_close():
        post(0x10)
        time.sleep(0.55)
        guard()

    def confirm_quit(skip, before, dialog):
        name = "quit-skip" if skip else "quit"
        request_close()
        request_close()
        press(0x1b)
        click(78, 345)
        shot(name, dialog)
        click(615, 362)  # 保存并退出，旧档仍被占用
        shot(name + "-retry", dialog)
        require(slot.read_bytes() == before, "退出重试改变了旧档")
        click(640, 404)  # 取消退出
        shot(name + "-cancel", dialog)
        press(ord("E"))
        require(slot.read_bytes() == before, "取消退出丢失了待处理的快照")
        request_close()
        if skip:
            click(660, 448)  # 明确不保存并退出
            require(proc.wait(timeout=10) == 0, "放弃本次进度后未正常退出")
            require(slot.read_bytes() == before, "放弃本次写入时改变了旧档")

    def finish_with_locked_save(skip):
        # 在本轮新建的临时用户目录里打开旧档。Windows 不允许替换仍被占用的文件。
        before = slot.read_bytes()
        dialog = (388, 196, 892, 524)
        with slot.open("rb"):
            forward(3)
            press(0x1b)
            click(78, 345)
            require(slot.read_bytes() == before, "保存失败时改变了第二座信标的旧档")
            if close_errors:
                confirm_quit(skip, before, dialog)
                if skip:
                    return
            elif not skip:
                shot("save-failure", dialog)
                # 截图会移动窗口。同点连续投递时曾只有第一次触发重试，
                # 因此在按钮内分开取点，并用旧档字节和重开进度确认操作结果。
                click(615, 378)
                shot("retry-failure", dialog)
                require(slot.read_bytes() == before, "重试失败时旧档有变化")
        # 解除占用后等待，不能自动重试，也不能让通关页提前收到重玩按键。
        press(ord("E"))
        require(slot.read_bytes() == before, "未选择操作时进度改变")
        if close_errors:
            click(665, 362)
            require(proc.wait(timeout=10) == 0, "保存成功后未正常退出")
            check(3)
            require("Ridge.json" in slot.read_text(encoding="utf8"), "退出重试保存了切场后的世界")
        elif skip:
            click(640, 433)
            shot("skipped", (169, 224, 621, 507))
            require(slot.read_bytes() == before, "跳过保存后旧档发生变化")
        else:
            click(665, 378)
            saved(3)
            shot("saved", (0, 0, 552, 43))
            require("Ridge.json" in slot.read_text(encoding="utf8"), "重试保存了切场后的世界")

    # 简中逐段关闭，额外覆盖第二座信标和已经通关的存档。其余语言连续跳完后六段。
    stops = [1, 2, 3, 0] if language == "zh-CN" else [1, 0]
    if close_errors:
        stops = [1, 2, 2, 3, 0]
    elif save_errors:
        # 简中先放弃一次写入，关窗后仍须从第二座信标继续。
        stops = [1, 2, 2, 3, 0] if language == "zh-CN" else [1, 2, 3, 0]
    previous = None
    for stop in stops:
        quit_from_prompt = close_errors and previous == 2
        with test_window(exe, home, caption="Dawnline") as (proc, hwnd, guard, post, click):
            guard()
            if U.GetForegroundWindow() != hwnd:
                if idle_ms() >= 3000:
                    require(U.SetWindowPos(hwnd, 0, 8, 25, 0, 0, 0x41), "无法显示游戏窗口")
                    U.SetForegroundWindow(hwnd)
                if U.GetForegroundWindow() != hwnd:
                    print(language, "请在 5 秒内将 Dawnline 切到前台", flush=True)
                deadline = time.monotonic() + 5
                while U.GetForegroundWindow() != hwnd and time.monotonic() < deadline:
                    guard()
                    time.sleep(0.1)
                require(U.GetForegroundWindow() == hwnd, f"{language} 游戏未获得焦点，请在空闲桌面运行")
            if previous is None:
                click(31, 11)
                click(*LANGUAGES[language])
                shot("settings", (362, 71, 918, 646))
                click(840, 602)
                saved(None)
                shot("start")
                shot("keys", (331, 615, 964, 713))
                forward(2)
                saved(1)
                shot("beacon")
                press(ord("D"), 0.54)
                time.sleep(0.5)
                shot("fall")
                press(ord("R"))
                shot("return")
            else:
                check(previous)
                if previous < 3:
                    after_skip = previous == 2 and stop == 3 and (
                        close_errors or (save_errors and language == "zh-CN"))
                    shot("resume-after-skip" if after_skip else f"resume-{previous}")
                    if (save_errors or close_errors) and previous == 2:
                        finish_with_locked_save(stop == 2)
                    else:
                        forward(((stop or 3) - previous) * 3)
                        saved(stop or 3)
                if not stop:
                    check(3)
                    shot("summit", (169, 224, 621, 507))
                    if previous == 3:
                        press(ord("E"))
                    else:
                        click(395, 456)
                    saved(0)
                    shot("restart")
            if not quit_from_prompt:
                check(stop)
                post(0x10)
                require(proc.wait(timeout=10) == 0, "关闭失败")
            check(stop)
            previous = stop
    return stops


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("out", type=Path)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--save-errors", action="store_true", help="在通关时占用测试旧档，复核写盘失败、跳过与重试")
    modes.add_argument("--close-errors", action="store_true", help="保存失败时关闭窗口，复核取消、放弃与保存后退出")
    args = parser.parse_args()
    src, out = args.game.resolve(), args.out.resolve()
    require(not out.is_relative_to(src), "输出须在游戏目录外")
    out.mkdir(parents=True)
    game_id = json.loads((src / "game.json").read_bytes())["game_id"]
    require(re.fullmatch("[0-9a-f]{32}", game_id), "游戏身份无效")
    game = out / "搬迁 客户端"
    before = snapshot(src)
    shutil.copytree(src, game)
    require(snapshot(game) == before, "副本有差异")
    for name in list(os.environ):
        if name.startswith(("XGC", "CARGO", "RUST")):
            del os.environ[name]
    windows = Path(os.environ["SystemRoot"])
    os.environ["PATH"] = os.pathsep.join(map(str, [windows / "System32", windows]))
    runs = {}
    for language in LANGUAGES:
        runs[language] = run(game / "Dawnline.exe", out / language, game_id, language,
                             args.save_errors, args.close_errors)
        require(before == snapshot(game) == snapshot(src), "安装文件发生变化")
        print(language, runs[language], flush=True)
    write(out / "results.json", dict(files=before, runs=runs))


if __name__ == "__main__":
    main()
