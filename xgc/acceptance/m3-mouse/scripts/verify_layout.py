"""Win32 实窗复核个人布局跨进程恢复与重置，只写入隔离目录。"""
import argparse
import json
import time
from pathlib import Path

from PIL import ImageChops, ImageGrab

from verify import XGC, require, sha
from verify_close import SOURCE, test_window
from verify_play_log import make_scene


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    args = parser.parse_args()
    out = args.out.resolve()
    require(not out.is_relative_to(SOURCE.parent.parent), "输出目录不能位于 XGame 内")
    out.mkdir(parents=True, exist_ok=False)
    print(out, flush=True)
    editor = args.bin.resolve() / "xgc-editor.exe"
    scene = out / "展示副本.json"
    layout = out / "XGC/Editor/layout.json"
    original = sha(SOURCE)
    make_scene(scene)
    before = sha(scene)
    images = {}

    for phase in ["save", "reload", "default", "panels"]:
        with test_window(editor, out, scene.name) as (proc, hwnd, guard, post, click):
            def capture(name):
                guard()
                image = ImageGrab.grab(window=hwnd).convert("RGB")
                image.save(out / f"{name}.png")
                # 排除状态文字和指针悬停反馈，同时覆盖双视口与日志。
                images[name] = image.crop((340, 125, 805, 675))

            def command(name):
                click(1240, 54)
                guard()
                # 新增工具会移动菜单起点。按两列布局命令的上下分隔线定位，找不到时禁止盲点。
                menu = ImageGrab.grab(window=hwnd).convert("RGB")
                def divider(y):
                    return sum(menu.getpixel((x, y)) == (60, 65, 73)
                               for x in range(895, 1270, 16)) >= 20

                # 三行 22 点按钮，两处 4 点间距，首尾另有分隔留白。按实际行距取中心。
                lines = [y for y in range(230, 610) if divider(y)]
                rows = [(a, b) for a, b in zip(lines, lines[1:]) if 80 <= b - a <= 90]
                if len(rows) != 1:
                    menu.save(out / "menu-mismatch.png")
                    raise RuntimeError(f"未找到唯一的布局命令区，分隔线 {lines}")
                top, bottom = rows[0]
                middle = (top + bottom) // 2
                x, y = {
                    "Level": (975, middle - 26), "Debug": (975, middle),
                    "Save": (1160, middle - 26), "Restore": (1160, middle),
                    "Reset": (1160, middle + 26),
                    # 常驻面板按 Home、Left、Bottom、Right、Maximize、Close 排列。
                    "Hierarchy Right": (1149, bottom + 41), "Inspector Bottom": (1101, bottom + 68),
                }[name]
                click(x, y)

            if phase == "save":
                require(not layout.exists(), "启动时不应写入布局")
                capture("initial")
                command("Level")
                capture("level")
                require(not layout.exists(), "临时搭关布局提前写入个人配置")
                command("Debug")
                command("Save")
                capture("debug")
                data = json.loads(layout.read_text(encoding="utf8"))
                require(data["game"] == "Bottom" and data["log"], "没有保存双视图与日志")
                saved = sha(layout)
            elif phase == "reload":
                capture("loaded")
                command("Reset")
                capture("reset")
                require(sha(layout) == saved, "临时重置覆盖了个人文件")
                command("Restore")
                capture("restored")
                command("Reset")
                command("Save")
                require(sha(layout) != saved, "保存默认布局未生效")
            elif phase == "default":
                capture("reopened")
                command("Hierarchy Right")
                command("Inspector Bottom")
                previous = sha(layout)
                command("Save")
                # 布局命令在下一帧落盘，等待实际文件变化后再读回。
                for _ in range(50):
                    if layout.is_file() and sha(layout) != previous:
                        break
                    guard()
                    time.sleep(0.1)
                capture("arranged")
                groups = json.loads(layout.read_text(encoding="utf8"))["groups"]
                require(groups["right"]["active"] == "Hierarchy", "层级未移到右侧")
                require(groups["bottom"]["active"] == "Inspector", "属性未移到底部")
                saved = sha(layout)
            else:
                capture("panels")
                command("Reset")
                capture("panels-reset")
                require(sha(layout) == saved, "临时重置覆盖了面板位置")
            post(0x10)
            require(proc.wait(timeout=10) == 0, "退出失败")

    require(sha(SOURCE) == original and sha(scene) == before, "改写了场景")
    for a, b, same in [("initial", "level", False), ("initial", "debug", False), ("debug", "loaded", True),
                       ("loaded", "reset", False), ("loaded", "restored", True),
                       ("reset", "reopened", True), ("reopened", "arranged", False),
                       ("arranged", "panels", True), ("reset", "panels-reset", True)]:
        diff = ImageChops.difference(images[a], images[b]).getbbox()
        print(a, b, "差异范围", diff)
        require((diff is None) == same, f"布局不符 {a} / {b}")


if __name__ == "__main__":
    main()
