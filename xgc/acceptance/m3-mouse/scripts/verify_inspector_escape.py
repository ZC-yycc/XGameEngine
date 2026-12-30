"""用 XGame 副本检查属性输入的 Esc 不会同时取消场景选择。"""
import argparse
from pathlib import Path
import shutil
import time

from PIL import ImageChops, ImageGrab

from verify import U, XGC, require
from verify_close import test_window
from verify_projects import snapshot


def run(editor, out, project):
    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(name):
            time.sleep(0.4)
            guard()
            image = ImageGrab.grab(window=hwnd).convert("RGB")
            require(image.size == (1280, 720), "客户区尺寸改变")
            image.save(out / f"{name}.png")
            return image

        def key(code):
            scan = (U.MapVirtualKeyW(code, 0) << 16) | 1
            for down in (True, False):
                guard()
                require(U.PostMessageW(hwnd, 0x100 if down else 0x101, code,
                                       scan if down else scan | 0xC0000000), "按键投递失败")
                time.sleep(0.11)

        def diff(a, b, rect):
            return ImageChops.difference(a.crop(rect), b.crop(rect)).getbbox()

        # 只投递给本次后台子进程。按回车退出层级搜索后，Torch 位于底部可见行。
        guard()
        require(U.PostMessageW(hwnd, 0x86, 1, 0) and U.PostMessageW(hwnd, 7, 0, 0), "聚焦失败")
        time.sleep(0.3)
        click(75, 133)
        for code in map(ord, "TORCH"):
            key(code)
        key(13)
        capture("torch")
        click(1045, 164)
        for code in map(ord, "SEED"):
            key(code)
        field = capture("seed")
        key(27)
        after = capture("field-esc")
        tree = (0, 110, 277, 689)
        title = (915, 115, 1278, 149)
        number = (1080, 323, 1140, 337)
        require(field.getpixel((160, 625)) == (25, 93, 161), "未选中 Torch")
        for rect in (tree, title):
            require(diff(field, after, rect) is None, f"搜索框 Esc 改变选区或标题 {rect}")

        click(1137, 330)
        key(0x23)  # End
        key(ord("8"))
        draft = capture("seed-draft")
        # 比对新数字的笔画，忽略前后可能闪烁的单列光标。
        changed = diff(draft, after, number)
        require(changed and changed[2] - changed[0] >= 4, "种子未出现新数字")
        key(27)
        back = capture("seed-esc")
        for rect in (tree, title, number, (1140, 693, 1278, 718)):
            require(diff(back, after, rect) is None, f"取消后未恢复 {rect}")
        post(0x10)
        require(proc.wait(timeout=12) == 0, "未正常关闭测试窗口")
        print("Torch #33 selected, search Esc, seed 7 -> 78 -> Esc -> 7")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--project", type=Path, default=XGC.parent / "projects/XGame")
    args = parser.parse_args()
    source, out = args.project.resolve(), args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能位于源工程内")
    require((source / "project.xgc").is_file(), "缺少 XGame 工程清单")
    before = snapshot(source)
    out.mkdir(parents=True)
    project = out / "XGame"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    copy = snapshot(project)
    try:
        run(args.bin.resolve() / "xgc-editor.exe", out, project)
    finally:
        require(snapshot(source) == before and snapshot(project) == copy, "工程发生变化")
        print("unchanged", len(before), len(copy))


if __name__ == "__main__":
    main()
