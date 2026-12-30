"""Win32 实窗复核 Scene 与 Game 共存、暂停、单步与停止，只操作临时副本。"""
import argparse
from pathlib import Path
import time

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
        def capture(name, ready):
            # 着色器首次编译时可能在按下和松开之间耗时数秒。等待可见状态而非重复投递。
            deadline = time.monotonic() + 45
            while True:
                time.sleep(0.25)
                guard()
                image = ImageGrab.grab(window=hwnd).convert("RGB")
                if ready(image) or time.monotonic() >= deadline:
                    image.save(out / f"{name}.png")
                    require(ready(image), f"{name} 没有进入预期状态")
                    return image

        def has_color(image, box, color):
            return any(n >= 10 and rgb == color for n, rgb in image.crop(box).getcolors(100000))

        click(1240, 54)
        capture("menu", lambda im: has_color(im, (915, 550, 1040, 671), (25, 93, 161)))
        click(913, 110)
        edit = capture("edit", lambda im: has_color(im, (287, 382, 427, 424), (25, 93, 161)))
        click(416, 55)
        capture("playing", lambda im: has_color(im, (450, 42, 480, 69), (244, 183, 86)))
        click(497, 55)
        paused = capture("pause", lambda im: has_color(im, (450, 42, 480, 69), (102, 213, 137)))
        click(576, 55)
        step = capture("step", lambda im: ImageChops.difference(im, paused).crop((250, 130, 930, 375)).getbbox())
        click(637, 55)
        stopped = capture("stop", lambda im: has_color(im, (385, 42, 418, 69), (102, 213, 137)))
        post(0x10)
        require(proc.wait(timeout=30) == 0, "关闭后仍有未保存的场景")
    require(sha(SOURCE) == original and before == (sha(scene), sha(script)), "预览改写了文件")
    for name, box in [("Scene", (250, 130, 930, 375)), ("Game", (350, 455, 810, 680))]:
        def changed(a, b):
            return ImageChops.difference(a.crop(box), b.crop(box)).getbbox()
        require(changed(paused, step), f"{name} 单步未更新")
        require(not changed(edit, stopped), f"{name} 停止后未还原")
        print(name, "单步变化范围", changed(paused, step), "停止后与编辑画面一致")
    # 暂停后鼠标从 Pause 移到 Step，两者都在这块区域以外。这里检查左上步号，
    # 不能用底栏临时提示或两个视口的动画变化替代。
    counter = (12, 38, 369, 72)
    require(ImageChops.difference(paused, step).crop(counter).getbbox(), "工具栏没有更新单步计数")
    require(not ImageChops.difference(edit, stopped).crop(counter).getbbox(), "停止后编辑按钮未还原")
    print("暂停后工具栏步号变化，停止后还原编辑按钮")


if __name__ == "__main__":
    main()
