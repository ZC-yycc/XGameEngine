"""Win32 实窗复核个人布局跨进程恢复与重置，只写入隔离目录。"""
import argparse
import json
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

    for phase in ["save", "reload", "default"]:
        with test_window(editor, out, scene.name) as (proc, hwnd, guard, post, click):
            def capture(name):
                guard()
                image = ImageGrab.grab(window=hwnd).convert("RGB")
                image.save(out / f"{name}.png")
                # 排除状态文字和指针悬停反馈，同时覆盖双视口与日志。
                images[name] = image.crop((340, 125, 805, 675))

            def command(y):
                click(1240, 54)
                click(1145, y)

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
            else:
                capture("reopened")
            post(0x10)
            require(proc.wait(timeout=10) == 0, "退出失败")

    require(sha(SOURCE) == original and sha(scene) == before, "改写了场景")
    for a, b, same in [("initial", "debug", False), ("debug", "loaded", True),
                       ("loaded", "reset", False), ("loaded", "restored", True),
                       ("reset", "reopened", True)]:
        diff = ImageChops.difference(images[a], images[b]).getbbox()
        print(a, b, "差异范围", diff)
        require((diff is None) == same, f"布局不符 {a} / {b}")


if __name__ == "__main__":
    main()
