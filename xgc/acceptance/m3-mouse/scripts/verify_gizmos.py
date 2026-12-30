"""核对窗口菜单、辅助线开关与重新打开后的状态。只向本次进程窗口投递操作。"""
import argparse
from pathlib import Path
import shutil
import time

from PIL import ImageChops, ImageGrab

from verify import XGC, require
from verify_close import SOURCE, test_window
from verify_projects import snapshot


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    editor = args.bin.resolve() / "xgc-editor.exe"
    out = args.out.resolve()
    source = SOURCE.parent.parent
    require(not out.is_relative_to(source), "不能写入原工程")
    out.mkdir(parents=True)
    project = out / "独立验收/XGame"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    before = snapshot(project)
    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(tag):
            time.sleep(0.6)
            guard()
            im = ImageGrab.grab(window=hwnd).convert("RGB")
            im.save(out / f"{tag}.png")
            return im

        click(1240, 54)
        capture("menu")
        click(1060, 200)
        initial = capture("panel")
        click(36, 502)
        changed = capture("icons")
        click(1250, 430)
        capture("closed")
        click(1240, 54)
        click(1060, 200)
        reopened = capture("reopened")
        click(36, 502)
        restored = capture("restored")
        post(0x10)
        require(proc.wait(timeout=30) == 0, "退出异常")

    require(before == snapshot(project), "显示开关改写了项目文件")
    region = (302, 123, 897, 376)
    require(ImageChops.difference(initial, changed).crop(region).getbbox(),
            "没有从窗口菜单切换辅助线")
    require(not ImageChops.difference(changed, reopened).crop(region).getbbox(),
            "关闭找回后图标设置发生变化")
    require(not ImageChops.difference(initial, restored).crop(region).getbbox(),
            "还原开关后场景未复原")
    print(f"辅助线开关来回切换，场景恢复，{len(before)} 个文件不变")


if __name__ == "__main__":
    main()
