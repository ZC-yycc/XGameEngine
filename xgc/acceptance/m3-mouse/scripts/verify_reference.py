"""在独立项目副本投递双击，检查内容定位、返回和单击选择器。"""
import argparse
from pathlib import Path
import shutil
import time

from PIL import ImageGrab

from verify import XGC, U, object_row, require
from verify_close import test_window
from verify_picker import filter_reference, prepared_project, wait_picker
from verify_projects import snapshot


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    args = parser.parse_args()
    out = args.out.resolve()
    source = prepared_project()
    require(not out.is_relative_to(source), "输出目录不能在原工程内")
    out.mkdir(parents=True, exist_ok=False)
    print(out, flush=True)
    project = out / "引用复验"
    before = snapshot(source)
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    # 新建副本预置空锁文件，才能把启动和退出也纳入逐文件检查。
    (project / ".xgc-project.lock").touch(exist_ok=False)
    initial = snapshot(project)
    editor = args.bin.resolve() / "xgc-editor.exe"
    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(name):
            guard()
            image = ImageGrab.grab(window=hwnd).convert("RGB")
            image.save(out / f"{name}.png")
            return image

        def active(image):
            # 取左下方资源卡片范围。高亮色来自主题，避开场景和底部状态栏。
            x = (image.width - 1280) // 2
            y = image.height - x - 720
            region = image.crop((x + 4, y + 575, x + 128, y + 689))
            return sum(count for count, (r, g, b) in region.getcolors(region.width * region.height)
                       if b > 120 and b - r > 90 and g - r > 50)

        click(80, object_row(1))
        field_x, field_y = filter_reference(hwnd, guard, click, "material")
        start = capture("start")
        # 后台窗口会收到指针离开。第二击移动一个像素，避免相同坐标被窗口系统合并。
        for x in (field_x, field_x + 1):
            point = x + (field_y << 16)
            guard()
            for msg, key in [(0x200, 0), (0x201, 1), (0x202, 0)]:
                require(U.PostMessageW(hwnd, msg, key, point), "投递材质字段点击失败")
            time.sleep(0.105)
        time.sleep(1)
        found = capture("located")
        require(active(found) > active(start) + 1200, "未定位到选中资源卡片")
        click(73, 564)
        returned = capture("returned")
        require(active(returned) == active(start), "没有返回原来折叠的浏览器")
        click(field_x, field_y)
        wait_picker(hwnd, guard, out, "single")
        click(1110, 388)
        wait_picker(hwnd, guard, out, "canceled", False)
        require(initial == snapshot(project), "浏览引用改写了项目")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "关窗失败")
    require(initial == snapshot(project), "退出时改写了项目")
    require(before == snapshot(source), "原件已变化")
    print("Reference navigation Win32 OK", flush=True)


if __name__ == "__main__":
    main()
