"""在隔离的 Windows 编辑器进程中验证鼠标保存的视图和工具布局。"""
import argparse
import ctypes as C
from ctypes import wintypes as W
import json
from pathlib import Path
import shutil
import time

from PIL import ImageChops, ImageGrab

from verify import U, XGC, require
from verify_close import test_window
from verify_projects import snapshot


def capture(editor, root, project, width, height):
    with test_window(editor, root, project) as (proc, hwnd, guard, post, _):
        # 保留后台层级。若只改尺寸，系统预设的窗口原点可能让图像下沿落在屏幕外。
        outer, inner, point = W.RECT(), W.RECT(), W.POINT()
        guard()
        require(U.GetWindowRect(hwnd, C.byref(outer)) and U.GetClientRect(hwnd, C.byref(inner))
                and U.ClientToScreen(hwnd, C.byref(point)), "无法取得测试窗口位置")
        require(U.SetWindowPos(hwnd, 1, outer.left - point.x, outer.top - point.y,
                               width + outer.right - outer.left - inner.right,
                               height + outer.bottom - outer.top - inner.bottom, 0x10),
                "无法将客户区对齐到屏幕原点")
        time.sleep(1.3)
        guard()
        image = ImageGrab.grab(window=hwnd).convert("RGB")
        post(0x10)
        require(proc.wait(timeout=12) == 0, "未正常退出测试窗口")
        return image


def verify_order(image, width, height, data):
    left, right = data["sizes"][:2]
    # Game 活动标题的左内边和跨越画面的分隔线都要出现，避免两次启动均退回默认值也通过。
    require(image.getpixel((round(left) + 12, 83)) == (25, 93, 161), "左上角不是活动的 Game")
    if width == 1280:
        points = [(x, 383) for x in range(340, 870, 20)]
    else:
        middle = round((left + width - right) / 2)
        points = [(middle, y) for y in range(160, 690, 20)]
    require(all(image.getpixel(p) == (23, 25, 29) for p in points), "没有找到预期分隔线")


def verify_tools(image, width, height, data):
    groups = data["groups"]
    require([groups[z]["active"] for z in ("left", "right", "bottom")]
            == ["Scenes", "Project", "Preferences"], "工具页签保存位置错误")
    # 1280 时两侧为中央保留 340 点。布局应保留拖动后的值，暂时限宽只作用于画面。
    require(round(data["left_width"]) == 490, "左侧拖动尺寸未保存")
    left = min(round(data["left_width"]), (width - 340) // 2)
    right, bottom = (round(data["sizes"][i]) for i in (2, 4))
    # 对照三处标题选中色及实际分隔线，防止重启后使用默认宽度。
    positions = [(12, 83), (width - right + 12, 83), (12, height - 29 - bottom + 9)]
    require(all(image.getpixel(p) == (25, 93, 161) for p in positions), "活动页签位置错误")
    require(all(image.getpixel((left - 1, y)) == (60, 65, 73)
                for y in range(155, 380, 20)), "左侧分隔线未恢复")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tools", action="store_true", help="核对三个工具区的布局")
    parser.add_argument("--layouts", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--project", type=Path, default=XGC.parent / "projects/Dawnline")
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
    editor = args.bin.resolve() / "xgc-editor.exe"
    for width, height, dock in [(1280, 720, "Top"), (1440, 900, "Left"), (1920, 1080, "Left")]:
        root = out / str(width)
        path = root / "XGC/Editor/layout.json"
        path.parent.mkdir(parents=True)
        name = "three" if args.tools else "order"
        saved = (args.layouts / f"{name}-{width}.json").read_bytes()
        data = json.loads(saved)
        if not args.tools:
            require(data["game"] == dock and data["fraction"] == 0.5, "拖动结果与预期不符")
        path.write_bytes(saved)
        images = []
        for phase in ("loaded", "reopened"):
            image = capture(editor, root, project, width, height)
            image.save(out / f"{phase}-{width}.png")
            require(image.size == (width, height) and image.getbbox() == (0, 0, width, height),
                    "画面不完整，请检查桌面尺寸和缩放")
            if args.tools:
                verify_tools(image, width, height, data)
            else:
                verify_order(image, width, height, data)
            require(path.read_bytes() == saved and snapshot(project) == copy, "重开改写了布局或工程")
            images.append(image)
        diff = ImageChops.difference(*images).getbbox()
        require(diff is None, f"{width} 重开画面不一致，差异区域 {diff}")
        print(width, height, "tools" if args.tools else dock, "identical", flush=True)
    require(before == snapshot(source), "源工程有变化")
    print("unchanged", len(before), len(copy))


if __name__ == "__main__":
    main()
