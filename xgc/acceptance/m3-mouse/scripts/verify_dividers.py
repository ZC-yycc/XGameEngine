"""用隔离的 Win32 编辑器验证快速拖动、取消、选中项和松手位置。"""
import argparse
import json
from pathlib import Path
import shutil
import time

from PIL import ImageChops, ImageGrab

from verify import U, XGC, require
from verify_close import test_window
from verify_projects import snapshot


def compact_layout(out, mouse, capture, click):
    """保留两侧工具，在 1280 客户区给双视图腾出足够的宽度。"""
    mouse(286, 334, 0x201)
    mouse(245, 334)
    mouse(178, 334, 0x202)
    capture("left")
    mouse(913, 340, 0x201)
    mouse(942, 340)
    mouse(985, 340, 0x202)
    slim = capture("slim")
    for x in (177, 985):
        require(all(slim.getpixel((x, y)) == (60, 65, 73) for y in range(139, 360, 20)),
                f"第 {x} 列没有找到侧栏边界")
    mouse(220, 403, 0x201)
    mouse(422, 420)
    mouse(958, 385)
    # 后台窗口移出后，重复最后一个点会被平台合并。松手前再走一小段。
    mouse(956, 382, 0x202)
    paired = capture("right")
    require(all(paired.getpixel((581, y)) == (23, 25, 29) for y in range(154, 643, 20)),
            "没有找到左右分隔线")
    click(1246, 54)
    capture("menu")
    click(1168, 470)
    capture("saved")
    layout = out / "XGC/Editor/layout.json"
    saved = layout.read_bytes()
    data = json.loads(saved)
    require(data["game"] == "Right" and data["sizes"][:2] == [178, 295],
            "没有保存左右分屏及侧栏宽度")
    return paired, saved


def check_compact(editor, out, project, paired, saved):
    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        click(65, 213)
        guard()
        reloaded = ImageGrab.grab(window=hwnd).convert("RGB")
        reloaded.save(out / "reopened.png")
        require((out / "XGC/Editor/layout.json").read_bytes() == saved, "重开改写了布局")
        for box in [(590, 145, 977, 675), (181, 481, 566, 682)]:
            diff = ImageChops.difference(paired.crop(box), reloaded.crop(box)).getbbox()
            require(diff is None, f"重开后画面有差异 {box} {diff}")
        require(all(reloaded.getpixel((581, y)) == (23, 25, 29) for y in range(154, 643, 20)),
                "左右分屏位置未恢复")
        post(0x10)
        require(proc.wait(timeout=12) == 0, "重开后退出失败")
        print("1280 Game Right, sides 178 and 295, same divider and both views after restart")


def run(editor, out, project, compact):
    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(name):
            time.sleep(0.35)
            guard()
            image = ImageGrab.grab(window=hwnd).convert("RGB")
            image.save(out / f"{name}.png")
            require(image.size == (1280, 720), "窗口尺寸改变")
            require(image.getpixel((87, 215)) == (25, 93, 161), f"{name} 丢失 Hood 选择")
            return image

        def mouse(x, y, button=None):
            guard()
            xy = x + (y << 16)
            # 后台窗口可能立刻收到 WM_MOUSELEAVE。每个键沿前紧邻投递一次新坐标。
            ok = U.PostMessageW(hwnd, 0x200, int(button != 0x201), xy)
            if button is not None:
                ok = ok and U.PostMessageW(hwnd, button, int(button == 0x201), xy)
            require(ok, "无法投递鼠标事件")
            time.sleep(0.16)

        def key(code):
            scan = (U.MapVirtualKeyW(code, 0) << 16) | 1
            guard()
            require(U.PostMessageW(hwnd, 0x100, code, scan), "无法投递按键")
            time.sleep(0.1)
            guard()
            require(U.PostMessageW(hwnd, 0x101, code, scan | 0xC0000000), "无法释放按键")
            time.sleep(0.15)

        def divider(image, y, moving=False):
            color = (61, 157, 255) if moving else (23, 25, 29)
            require(all(image.getpixel((x, y)) == color for x in range(365, 870, 20)),
                    f"没有找到第 {y} 行的分隔线")

        # 只向本次后台进程投递焦点变化，不切换前台窗口或移动系统指针。
        guard()
        require(U.PostMessageW(hwnd, 0x86, 1, 0) and U.PostMessageW(hwnd, 7, 0, 0),
                "无法投递聚焦事件")
        time.sleep(0.25)
        click(73, 213)  # Hood
        click(1241, 54)  # Window
        click(1172, 86)  # Game
        base = capture("before")
        divider(base, 383)
        if compact:
            result = compact_layout(out, mouse, capture, click)
            post(0x10)
            require(proc.wait(timeout=12) == 0, "保存后退出失败")
            return result
        mouse(615, 383, 0x201)
        mouse(615, 321)
        divider(capture("moving"), 321, True)
        key(0x2E)  # Delete
        divider(capture("protected"), 321, True)
        key(0x1B)  # Escape
        mouse(615, 311, 0x202)
        restored = capture("restored")
        divider(restored, 383)
        views = (294, 116, 896, 673)
        require(ImageChops.difference(base.crop(views), restored.crop(views)).getbbox() is None,
                "取消后两幅视图未恢复")
        mouse(615, 383, 0x201)
        mouse(615, 338, 0x202)
        divider(capture("released"), 338)
        mouse(286, 333, 0x201)
        mouse(308, 332)
        mouse(342, 333, 0x202)
        final = capture("side")
        require(all(final.getpixel((341, y)) == (60, 65, 73) for y in range(155, 380, 20)),
                "Hierarchy 未停在 342 点")
        divider(final, 338)
        post(0x10)
        require(proc.wait(timeout=12) == 0, "未正常退出测试窗口")
        print("Hood selected, split 383 -> 321 -> Esc -> 383 -> 338, Hierarchy 342")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--project", type=Path, default=XGC.parent / "projects/Dawnline")
    parser.add_argument("--compact", action="store_true", help="收窄侧栏后将 Game 拖到右侧并保存重开")
    args = parser.parse_args()
    source, out = args.project.resolve(), args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能位于源工程内")
    require((source / "project.xgc").is_file(), "缺少 Dawnline 工程清单")
    before = snapshot(source)
    out.mkdir(parents=True)
    project = out / "Dawnline"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    copy = snapshot(project)
    try:
        editor = args.bin.resolve() / "xgc-editor.exe"
        result = run(editor, out, project, args.compact)
        if args.compact:
            check_compact(editor, out, project, *result)
    finally:
        require(snapshot(source) == before and snapshot(project) == copy, "工程发生变化")
        print("unchanged", len(before), len(copy))


if __name__ == "__main__":
    main()
