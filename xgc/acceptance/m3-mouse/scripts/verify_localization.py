"""用 XGame 的 Play 和打包窗口复验换语言、改键与计数。截图供人工核对字形和命中区域。"""
import argparse
import json
import os
from pathlib import Path
import time

from verify import U, XGC, require, sha, write
from verify_close import test_window
from verify_settings import settings, snapshot, wait_for_language
from window_capture import capture_client


def capture(hwnd, guard, preview, dest):
    box = (288, 235, 490, 354) if preview else (18, 16, 376, 204)
    capture_client(hwnd, guard, dest, box)


def run(exe, game, out, game_id, trust, preview):
    # 独立游戏只能从程序目录启动，实窗复验也不传工程、授权或包路径。
    caption = exe.stem if game is None else ("XGC Editor" if preview else "XGC Player")
    args = [] if game is None else [game, "--trust-native-plugin", trust]
    button = (346, 316) if preview else (146, 158)
    outside = (430, 316) if preview else (240, 158)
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
        if game is None:
            capture_client(hwnd, guard, out / "showcase.png")
        shot("0-zh-CN")
        click(*button)
        click(*outside)
        shot("1-zh-CN")
        for i, lang in enumerate(["zh-TW", "en", "ja", "ko", "ru"], start=2):
            slot = i - 1
            if preview:
                click(725, 55)
                click(851 + 169 * (slot % 3), 244 + 39 * (slot // 3))
                if lang == "zh-TW":
                    click(1234, 151)
                    # 仅向本次后台测试进程投递激活和焦点消息。预览失焦时应取消改键。
                    guard()
                    require(U.PostMessageW(hwnd, 0x86, 1, 0), "编辑器激活消息投递失败")
                    post(0x07)
                    click(834, 392)
                    key("J")
                click(1213, 671)
                click(*outside)  # 重新将输入交还 Game 视口
            else:
                key("\x1b")
                click(416 + 224 * (slot % 3), 207 + 57 * (slot // 3))
                if lang == "zh-TW":
                    click(895, 98)
                    click(710, 317)
                    key("J")
                click(884, 620)
            time.sleep(1)
            def read():
                return settings(out, game_id, True) if preview else settings(out, game_id)

            saved = wait_for_language(read, lang, guard)
            require(saved["bindings"] == [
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
