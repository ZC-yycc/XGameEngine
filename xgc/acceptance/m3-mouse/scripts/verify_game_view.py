"""Win32 实窗复核 Scene 与 Game 共存、暂停、单步与停止，只操作临时副本。"""
import argparse
from pathlib import Path

from PIL import ImageGrab, ImageChops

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
    scene, script = out / "展示副本.json", out / "计数.lua"
    original = sha(SOURCE)
    make_scene(scene)
    script.write_text("""local n = 0
function update(ctx)
    n = n + 1
    set_pos(ctx, n % 2 == 0 and 1 or -1, 1, 0)
end
""", encoding="utf8")
    before = (sha(scene), sha(script))
    with test_window(editor, out, scene.name) as (proc, hwnd, guard, post, click):
        def capture(name):
            guard()
            image = ImageGrab.grab(window=hwnd).convert("RGB")
            image.save(out / f"{name}.png")
            return image

        click(1240, 54)
        capture("menu")
        click(1140, 110)
        edit = capture("edit")
        click(416, 55)
        click(497, 55)
        paused = capture("pause")
        click(576, 55)
        step = capture("step")
        click(637, 55)
        stopped = capture("stop")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "关闭后仍有未保存的场景")
    require(sha(SOURCE) == original and before == (sha(scene), sha(script)), "预览改写了文件")
    for name, box in [("Scene", (250, 130, 930, 375)), ("Game", (350, 455, 810, 680))]:
        def changed(a, b):
            return ImageChops.difference(a.crop(box), b.crop(box)).getbbox()
        require(changed(paused, step), f"{name} 单步未更新")
        require(not changed(edit, stopped), f"{name} 停止后未还原")
        print(name, "单步变化范围", changed(paused, step), "停止后与编辑画面一致")


if __name__ == "__main__":
    main()
