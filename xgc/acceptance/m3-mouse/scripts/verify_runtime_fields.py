"""在独立的 Ridge 副本上检查暂停快照、单步与停止后的原始 Inspector。"""
import argparse
from pathlib import Path
import shutil
import time

from PIL import ImageChops, ImageGrab

from verify import XGC, require
from verify_close import test_window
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

        click(79, 189)
        before_play = capture("edit")
        click(417, 55)
        capture("playing")
        click(489, 55)
        paused = capture("paused")
        click(1218, 135)
        compare = capture("compare")
        click(571, 55)
        step = capture("step")
        click(1224, 135)
        properties = capture("properties")
        click(637, 55)
        stopped = capture("stop")
        post(0x10)
        require(proc.wait(timeout=30) == 0, "停止后关闭异常")

    require(snapshot(project) == before, "查看快照改写了工程")

    def diff(left, right, box):
        return ImageChops.difference(left.crop(box), right.crop(box)).getbbox()

    heading = (925, 157, 1250, 184)
    require(diff(paused, compare, heading), "没有打开对照")
    require(diff(compare, step, heading), "单步后未更新快照步号")
    require(not diff(paused, properties, heading), "未返回属性列表")
    require(not diff(before_play, stopped, (921, 89, 1266, 683)), "停止后原编辑面板没有恢复")
    require(not diff(before_play, stopped, (9, 165, 273, 364)), "停止后原选择没有恢复")
    print(f"快照和单步已核对，停止后原选择与属性恢复，副本 {len(before)} 个文件不变")


if __name__ == "__main__":
    main()
