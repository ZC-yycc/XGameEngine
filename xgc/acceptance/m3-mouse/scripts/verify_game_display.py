"""在独立的 Ridge 副本上检查安全区、像素缩放和两侧面板。"""
import argparse
from pathlib import Path
import shutil
import time

from PIL import ImageChops, ImageGrab

from verify import XGC, require
from verify_close import test_window
from verify_game_view import game_target, game_visible
from verify_projects import snapshot


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    editor = args.bin.resolve() / "xgc-editor.exe"
    out = args.out.resolve()
    source = (XGC.parent / "projects/Dawnline").resolve()
    require(not out.is_relative_to(source), "输出目录不能在原工程内")
    out.mkdir(parents=True)
    project = out / "Dawnline"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    before = snapshot(project)

    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(name):
            time.sleep(0.8)
            guard()
            im = ImageGrab.grab(window=hwnd).convert("RGB")
            im.save(out / f"{name}.png")
            return im

        click(1242, 55)
        click(*game_target(capture("menu")))
        fit = capture("fit")
        require(game_visible(fit), "未打开 Game，停止操作画幅工具栏")
        click(650, 403)
        safe = capture("safe")
        # 同一控件内换一个命中点，让后台窗口重新收到移动事件。
        click(621, 403)
        clear = capture("clear")
        click(506, 403)
        capture("scales")
        click(513, 584)
        actual = capture("actual")
        click(650, 403)
        inspect = capture("inspect")
        click(621, 403)
        clear_actual = capture("clear-actual")
        click(506, 403)
        capture("reset")
        click(515, 450)
        final = capture("final")
        post(0x10)
        require(proc.wait(timeout=30) == 0, "关闭时出现未保存提示")

    require(snapshot(project) == before, "检查画幅时改写了工程")

    def diff(left, right, box):
        return ImageChops.difference(left.crop(box), right.crop(box)).getbbox()

    game = (289, 424, 911, 689)
    require(not diff(fit, clear, game), "关闭安全区后没有恢复 Fit")
    require(not diff(actual, clear_actual, game), "关闭安全区后没有恢复 1:1")
    require(diff(fit, safe, (300, 671, 551, 689)), "未显示安全区读数")
    require(diff(fit, actual, (290, 432, 350, 662)), "像素画面没有覆盖原黑边")
    require(diff(actual, inspect, (300, 671, 551, 689)), "缩放后没有独立的安全区读数")
    require(not diff(fit, final, game), "返回 Fit 后游戏画面没有恢复")
    for image in (safe, actual, inspect, final):
        for box in [(4, 86, 285, 682), (290, 119, 911, 373), (918, 86, 1275, 681)]:
            require(not diff(fit, image, box), f"游戏检视越界到其他窗口 {box}")
    print(f"安全区和像素检视复原，Scene 和侧栏未变，副本 {len(before)} 个文件不变")


if __name__ == "__main__":
    main()
