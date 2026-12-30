"""在隔离副本保持选择器开启，验证其他面板可编辑且候选不会落盘。"""
import argparse
from pathlib import Path
import shutil
import time

from PIL import ImageGrab

from verify import U, XGC, object_row, require
from verify_close import test_window
from verify_parenting import read_scene
from verify_projects import snapshot


def wait_picker(hwnd, guard, out, name, visible=True):
    """单击文件有双击判定期。静止不动，核对默认底部页签已实际着色或消失。"""
    start = time.monotonic()
    while True:
        guard()
        image = ImageGrab.grab(window=hwnd).convert("RGB")
        x = (image.width - 1280) // 2
        y = image.height - x - 720
        tab = image.crop((x + 10, y + 340, x + 115, y + 360))
        blue = sum(n for n, (r, g, b) in tab.getcolors(tab.width * tab.height)
                   if b > 120 and b - r > 90 and g - r > 50)
        if (blue > 1000) == visible or time.monotonic() - start > 4:
            image.save(out / f"{name}.png")
            require((blue > 1000) == visible, f"{name} 资源页签状态不符，蓝色像素 {blue}")
            return
        time.sleep(0.08)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--project", type=Path, default=XGC.parent / "projects/XGame")
    args = parser.parse_args()
    source = args.project.resolve()
    out = args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能在原工程内")
    out.mkdir(parents=True, exist_ok=False)
    print(out, flush=True)
    before = snapshot(source)
    project = out / "资源窗口复验"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    scene = project / "scenes/showcase.json"
    with test_window(args.bin.resolve() / "xgc-editor.exe", out, project) as window:
        proc, hwnd, guard, post, click = window

        def capture(name):
            guard()
            ImageGrab.grab(window=hwnd).save(out / f"{name}.png")

        original = read_scene(scene)
        initial = snapshot(project)
        click(80, object_row(1))
        # 先筛选到引用字段，避免其他组件增减一行就把点击变成折叠分组。
        click(1032, 167)
        for key in map(ord, "ASSET"):
            guard()
            scan = (U.MapVirtualKeyW(key, 0) << 16) | 1
            require(U.PostMessageW(hwnd, 0x100, key, scan), "搜索按下失败")
            time.sleep(0.08)
            guard()
            require(U.PostMessageW(hwnd, 0x101, key, scan | 0xC0000000), "搜索松开失败")
            time.sleep(0.1)
        time.sleep(0.5)
        capture("field")
        click(1144, 225)
        wait_picker(hwnd, guard, out, "picker")
        require(initial == snapshot(project), "打开资源窗口写入了文件")
        click(260, 55)
        capture("entity")
        click(40, 55)
        start = time.monotonic()
        while True:
            guard()
            try:
                current = read_scene(scene)
                if len(current) == len(original) + 1:
                    break
            except (PermissionError, FileNotFoundError):
                pass
            require(time.monotonic() - start < 5, "资源窗口阻断了 Entity 或 Save")
            time.sleep(0.08)
        require(current[12][514] == original[12][514], "预览改写了地面材质")
        capture("saved")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "未能退出编辑器")
    require(before == snapshot(source), "原工程发生变化")
    print("Resource window Win32 OK", flush=True)


if __name__ == "__main__":
    main()
