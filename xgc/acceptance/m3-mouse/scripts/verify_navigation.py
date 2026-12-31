"""在隔离的工程副本核对 Scene 聚焦、最大化、角轴命中和机位恢复。"""
import argparse
from pathlib import Path
import shutil
import time

from PIL import ImageChops, ImageGrab

from verify import U, XGC, require
from verify_close import SOURCE, test_window
from verify_projects import snapshot


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--project", type=Path, default=SOURCE.parent.parent,
                        help="准备好的 XGame 工程根目录，测试会另建副本")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    editor = args.bin.resolve() / "xgc-editor.exe"
    out = args.out.resolve()
    source = args.project.resolve()
    require((source / "project.xgc").is_file() and (source / "scenes/showcase.json").is_file(),
            "请用 --project 指定准备好的 XGame 工程根目录")
    require(not out.is_relative_to(source), "复验不能写入源项目")
    out.mkdir(parents=True)
    project = out / "独立验收/XGame"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    # 作者窗口总要打开空锁文件。副本先单独建锁，再将其纳入内容和修改时间对照。
    (project / ".xgc-project.lock").touch(exist_ok=False)
    before = snapshot(project)

    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(tag):
            time.sleep(0.45)
            guard()
            im = ImageGrab.grab(window=hwnd).convert("RGB")
            im.save(out / f"{tag}.png")
            return im

        def key(code):
            scan = (U.MapVirtualKeyW(code, 0) << 16) | 1
            guard()
            require(U.PostMessageW(hwnd, 0x100, code, scan), "按下失败")
            time.sleep(0.1)
            guard()
            require(U.PostMessageW(hwnd, 0x101, code, scan | 0xC0000000), "释放失败")
            time.sleep(0.25)

        def scene_changed(a, b):
            return ImageChops.difference(a, b).crop((291, 112, 909, 685)).getbbox() is not None

        click(76, 500)
        initial = capture("start")
        key(ord("F"))
        focused = capture("focused")
        require(scene_changed(initial, focused), "F 没有聚焦 Fox")
        key(0x7A)
        require(scene_changed(focused, capture("max")), "F11 没有放大")
        click(710, 55)
        restored = capture("restored")
        require(not scene_changed(focused, restored), "恢复后取景发生变化")
        # 以绿色角轴为准。后台窗口的单击可与 PointerGone 落在同一帧。
        green = [(x, y) for x in range(295, 385) for y in range(588, 623)
                 if restored.getpixel((x, y)) == (106, 203, 108)]
        require(len(green) > 80, "没有找到 Y 角轴")
        x, y = [round(sum(coords) / len(coords)) for coords in zip(*green)]
        click(x, y)
        top = capture("top")
        require(scene_changed(restored, top), "俯视没有改变取景")
        require(ImageChops.difference(top, restored).crop((923, 121, 1260, 147)).getbbox() is None,
                "角轴点击穿透到模型，改变了选择")
        click(733, 93)
        require(not scene_changed(restored, capture("back")), "返回未恢复聚焦视角")
        click(712, 93)
        require(not scene_changed(initial, capture("original")), "再次返回未恢复起始视角")
        post(0x10)
        require(proc.wait(timeout=12) == 0, "编辑器退出异常")

    require(before == snapshot(project), "观察机位改变了项目文件")
    print(f"Y ({x}, {y}), 两次返回区域一致，{len(before)} 个文件不变")


if __name__ == "__main__":
    main()
