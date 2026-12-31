"""在隔离副本保持选择器开启，验证其他面板可编辑且候选不会落盘。"""
import argparse
import os
from pathlib import Path
import shutil
import time

from PIL import ImageGrab

from verify import XGC, object_row, require
from verify_close import test_window, type_search
from verify_parenting import read_scene
from verify_projects import snapshot


def prepared_project():
    # 与三档 GPU 验收共用本人准备的工程，禁止误读另一棵树里的生成物。
    value = os.environ.get("XGC_SAVE_PROJECT")
    require(value and Path(value).is_absolute(), "请设置 XGC_SAVE_PROJECT 为本次准备的 XGame 绝对路径")
    root = Path(value).resolve()
    require((root / "project.xgc").is_file(), "请先准备 XGame 工程清单")
    return root


def filter_reference(hwnd, guard, click, query):
    """在新窗口按组件筛选。变换方法、速度等其他组件的行数不影响首个引用字段。"""
    click(1020, 166)
    type_search(hwnd, guard, query)
    return 1144, 225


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
    args = parser.parse_args()
    source = prepared_project()
    out = args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能在原工程内")
    out.mkdir(parents=True, exist_ok=False)
    print(out, flush=True)
    before = snapshot(source)
    project = out / "资源窗口复验"
    shutil.copytree(source, project)
    scene = project / "scenes/showcase.json"
    with test_window(args.bin.resolve() / "xgc-editor.exe", out, project) as window:
        proc, hwnd, guard, post, click = window

        def capture(name):
            guard()
            ImageGrab.grab(window=hwnd).save(out / f"{name}.png")

        original = read_scene(scene)
        initial = snapshot(project)
        click(80, object_row(1))
        click(*filter_reference(hwnd, guard, click, "material"))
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
