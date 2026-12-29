"""用隔离的两个编辑器实窗验证场景快捷键保存与重开，不改变系统焦点。"""
import argparse
import json
from pathlib import Path
import time

from PIL import ImageChops, ImageGrab

from verify import U, XGC, require, sha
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
    config = out / "XGC/Editor/tools.json"
    source = sha(SOURCE)
    make_scene(scene)
    before = sha(scene)

    for phase in ("save", "restart"):
        with test_window(editor, out, scene.name) as (proc, hwnd, guard, post, click):
            def capture(name):
                guard()
                image = ImageGrab.grab(window=hwnd).convert("RGB")
                image.save(out / f"{name}.png")
                return image.crop((365, 76, 598, 110))

            def key(letter):
                guard()
                code = ord(letter)
                scan = (U.MapVirtualKeyW(code, 0) << 16) | 1
                require(U.PostMessageW(hwnd, 0x100, code, scan), f"按下失败 {letter}")
                time.sleep(0.10)
                guard()
                require(U.PostMessageW(hwnd, 0x101, code, scan | 0xC0000000), f"松开失败 {letter}")
                time.sleep(0.45)

            if phase == "save":
                click(210, 18)
                click(109, 609)
                click(392, 522)
                capture("keys")
                click(416, 551)
                require(not config.exists(), "选择键位时不应自动保存")
                click(292, 616)
                capture("saved")
                data = json.loads(config.read_text(encoding="utf8"))
                require(data["keys"] == ["W", "B", "R", "F"], "应只替换旋转键")
                saved = sha(config)
            else:
                move = capture("move")
                key("E")
                old = capture("old")
                key("B")
                rotate = capture("rotate")
                key("W")
                back = capture("back")
                for a, b, change in [(move, old, False), (old, rotate, True), (move, back, False)]:
                    diff = ImageChops.difference(a, b).getbbox()
                    print("工具栏差异范围", diff)
                    require(bool(diff) == change, "场景工具选择与按键不符")
                require(sha(config) == saved, "重启或使用工具时重写了个人偏好")
            post(0x10)
            require(proc.wait(timeout=10) == 0, "关闭后仍有草稿")
    require(sha(SOURCE) == source and sha(scene) == before, "改写了场景")


if __name__ == "__main__":
    main()
