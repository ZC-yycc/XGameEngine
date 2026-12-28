"""用 XGame 的 Play 和打包窗口复验换语言、改键与计数。截图供人工核对字形和命中区域。"""
import argparse
import ctypes as C
from ctypes import wintypes as W
import json
import os
from pathlib import Path
import time

from PIL import ImageGrab

from verify import U, XGC, require, sha, write
from verify_close import test_window
from verify_settings import settings, snapshot


def capture(hwnd, guard, preview, dest):
    # 仅截取测试窗口左上角的 HUD。窗口被遮挡时停止，不向系统发送键鼠事件。
    guard()
    require(U.SetWindowPos(hwnd, -1, 8, 25, 0, 0, 0x51), "测试窗口无法置顶")
    try:
        time.sleep(0.8)
        guard()
        origin = W.POINT()
        require(U.ClientToScreen(hwnd, C.byref(origin)), "无法定位客户区")
        left, top, right, bottom = (256, 220, 446, 325) if preview else (46, 44, 391, 230)
        for x in range(left, right, 8):
            for y in range(top, bottom, 8):
                p = W.POINT(origin.x + x, origin.y + y)
                require(U.GetAncestor(U.WindowFromPoint(p), 2) == hwnd, "请移开遮挡 HUD 的窗口")
        box = (origin.x + left, origin.y + top, origin.x + right, origin.y + bottom)
        ImageGrab.grab(bbox=box).save(dest)
    finally:
        guard()
        require(U.SetWindowPos(hwnd, 1, 0, 0, 0, 0, 0x13), "测试窗口无法退回后台")
        time.sleep(0.25)


def run(exe, game, out, game_id, trust, preview):
    # 独立游戏只能从程序目录启动，实窗复验也不传工程、授权或包路径。
    caption = exe.stem if game is None else ("XGC Editor" if preview else "XGC Player")
    args = [] if game is None else [game, "--trust-native-plugin", trust]
    menu = (704, 55) if preview else (31, 11)
    button = (311, 295) if preview else (146, 180)
    outside = (368, 295) if preview else (240, 180)
    folder = out / ("play" if preview else "player")
    folder.mkdir()
    with test_window(exe, out, *args, caption=caption) as (proc, hwnd, guard, post, click):
        def key(letter):
            vk = ord(letter)
            scan = 1 | (U.MapVirtualKeyW(vk, 0) << 16)
            for msg, flags in [(0x100, 0), (0x101, 0xC0000000)]:
                guard()
                require(U.PostMessageW(hwnd, msg, vk, scan | flags), "按键投递失败")
                time.sleep(0.23)

        def shot(name):
            capture(hwnd, guard, preview, folder / (name + ".png"))

        time.sleep(0.7)
        if preview:
            click(415, 55)
            time.sleep(1)
        shot("0-zh-CN")
        click(*button)
        click(*outside)
        shot("1-zh-CN")
        for i, (lang, pos) in enumerate([("zh-TW", (640, 185)), ("en", (810, 185)),
                                         ("ja", (467, 221)), ("ko", (640, 221)),
                                         ("ru", (810, 221))], start=2):
            click(*menu)
            click(*pos)
            if lang == "zh-TW":
                click(456, 488)
                key("J")
            click(840, 602)
            time.sleep(1)
            saved = settings(out, game_id, preview)
            require(saved["language"] == lang and saved["bindings"] == [
                dict(target={"Action": "Interact"}, key="KeyJ")], f"{caption} 未保存 {lang} / J")
            if lang == "zh-TW":
                key("E")
                shot("1-zh-TW")
                key("J")
            else:
                click(*button)
            shot(f"{i}-{lang}")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "退出失败")
    return dict(binary=sha(exe), screenshots=snapshot(folder))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--project", type=Path, required=True)
    parser.add_argument("--package", type=Path, required=True)
    args = parser.parse_args()
    out, project, package = [p.resolve() for p in (args.out, args.project, args.package)]
    trust = os.environ.get("XGC_PLAYER_PLUGIN_TRUST", "").strip()
    require(trust, "请从可信构建提供 XGC_PLAYER_PLUGIN_TRUST")
    require(not any(out.is_relative_to(p) for p in (project, package)), "输出必须在工程和包以外")
    game_id = json.loads((package / "cook.json").read_text(encoding="utf8"))["runtime"]["game_id"]
    require(game_id in (project / "project.xgc").read_text(encoding="utf8"), "工程与包身份不符")
    out.mkdir(parents=True, exist_ok=False)
    before = snapshot(project), snapshot(package)
    report = {}
    for role, game in [("player", package), ("editor", project)]:
        exe = args.bin.resolve() / f"xgc-{role}.exe"
        report[role] = run(exe, game, out, game_id, trust, role == "editor")
        print(role, "已保存六语截图", flush=True)
    after = snapshot(project), snapshot(package)
    # 编辑器首次打开工程会创建空锁文件。
    lock = ".xgc-project.lock"
    if lock not in before[0] and lock in after[0] and (project / lock).stat().st_size == 0:
        after[0].pop(lock)
    require(before == after, "工程内容或游戏包发生变化")
    write(out / "results.json", report)


if __name__ == "__main__":
    main()
