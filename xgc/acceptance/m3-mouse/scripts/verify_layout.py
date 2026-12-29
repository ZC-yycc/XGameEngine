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

            def command(y, x=940):
                click(1240, 54)
                click(x, y)

            if phase == "save":
                require(not layout.exists(), "启动时不应写入布局")
                capture("initial")
                command(324)
                command(350)
                capture("debug")
                data = json.loads(layout.read_text(encoding="utf8"))
                require(data["game"] == "Bottom" and data["log"], "没有保存双视图与日志")
                saved = sha(layout)
            elif phase == "reload":
                capture("loaded")
                command(402)
                capture("reset")
                require(sha(layout) == saved, "临时重置覆盖了个人文件")
                command(376)
                capture("restored")
                command(402)
                command(350)
                require(sha(layout) != saved, "保存默认布局未生效")
            elif phase == "default":
                capture("reopened")
                command(483, 1112)
                command(510, 1063)
                previous = sha(layout)
                command(350)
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
                command(402)
                capture("panels-reset")
                require(sha(layout) == saved, "临时重置覆盖了面板位置")
            post(0x10)
            require(proc.wait(timeout=10) == 0, "退出失败")

    require(sha(SOURCE) == original and sha(scene) == before, "改写了场景")
    for a, b, same in [("initial", "debug", False), ("debug", "loaded", True),
                       ("loaded", "reset", False), ("loaded", "restored", True),
                       ("reset", "reopened", True), ("reopened", "arranged", False),
                       ("arranged", "panels", True), ("reset", "panels-reset", True)]:
        diff = ImageChops.difference(images[a], images[b]).getbbox()
        print(a, b, "差异范围", diff)
        require((diff is None) == same, f"布局不符 {a} / {b}")


if __name__ == "__main__":
    main()
