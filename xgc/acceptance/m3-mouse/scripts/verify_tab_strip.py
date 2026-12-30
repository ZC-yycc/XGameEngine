"""Windows 实窗检查拥挤的工具区，操作隔离工程和个人布局副本。"""
import argparse
import json
from pathlib import Path
import shutil
import time

from PIL import ImageChops, ImageGrab

from verify import U, XGC, require
from verify_close import test_window
from verify_projects import snapshot


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--layout", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--project", type=Path, default=XGC.parent / "projects/Dawnline")
    args = parser.parse_args()
    source, out = args.project.resolve(), args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能位于原工程内")
    before = snapshot(source)
    saved = args.layout.read_bytes()
    group = json.loads(saved)["groups"]["left"]
    require(len(group["tabs"]) == 20 and group["active"] == "Scenes", "需使用拥挤页签用例的个人布局")
    out.mkdir(parents=True)
    project = out / "Dawnline"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    copy = snapshot(project)
    path = out / "XGC/Editor/layout.json"
    path.parent.mkdir(parents=True)
    path.write_bytes(saved)
    with test_window(args.bin.resolve() / "xgc-editor.exe", out, project) as window:
        proc, hwnd, guard, post, click = window

        def image(name):
            guard()
            pic = ImageGrab.grab(window=hwnd).convert("RGB")
            require(pic.size == (1280, 720), "无法取得完整客户区")
            pic.save(out / f"{name}.png")
            return pic

        def type_keys(value):
            for key in map(ord, value.upper()):
                guard()
                scan = (U.MapVirtualKeyW(key, 0) << 16) | 1
                require(U.PostMessageW(hwnd, 0x100, key, scan), "按下失败")
                time.sleep(0.08)
                guard()
                require(U.PostMessageW(hwnd, 0x101, key, scan | 0xC0000000), "松开失败")
                time.sleep(0.1)
            time.sleep(0.5)

        empty = image("initial")
        require(empty.getpixel((217, 83)) == (25, 93, 161), "场景页签不在首行")
        click(75, 185)
        type_keys("tundra")
        click(120, 287)
        draft = image("draft")
        field = (10, 176, 100, 195)
        require(ImageChops.difference(empty.crop(field), draft.crop(field)).getbbox(),
                "没有输入场景名")
        click(434, 91)
        prefs = image("preferences")
        require(prefs.getpixel((12, 83)) == (25, 93, 161), "末尾不能切回首项")
        click(483, 91)
        require(image("search").getpixel((517, 115)) == (23, 25, 29), "未打开搜索，停止投键")
        type_keys("zzzz\rz")
        missing = image("missing")
        require(missing.getpixel((517, 115)) == (23, 25, 29), "无匹配时搜索框消失")
        type_keys("\x1b")
        require(image("escape").getpixel((517, 115)) != (23, 25, 29), "Esc 未关闭菜单")
        # 后台窗口离开指针后，第二次按下使用按钮内的新坐标，确保先收到移动消息。
        click(476, 92)
        require(image("retry").getpixel((517, 115)) == (23, 25, 29), "未重新打开搜索，停止投键")
        type_keys("scene")
        results = image("matches")
        # 字形边缘有抗锯齿。对比整段字高，防止只露出半行也通过。
        def gold(color):
            r, g, b = color
            return r > 145 and g > 100 and b < 115
        ink = [y for y in range(184, 214)
               if any(gold(results.getpixel((x, y))) for x in range(600, 670))]
        require(len(ink) >= 11, f"第三个匹配项未露出完整的 Draft，只有 {len(ink)} 行")
        type_keys("\r list\r")
        restored = image("restored")
        require(restored.getpixel((217, 83)) == (25, 93, 161), "未找回原页签")
        require(ImageChops.difference(draft.crop(field), restored.crop(field)).getbbox() is None,
                "返回后的场景名变了")
        click(485, 118)
        require(ImageChops.difference(draft.crop(field), image("guarded").crop(field)).getbbox() is None,
                "未提交的场景名被关闭")
        click(350, 155)
        cancelled = image("cancel")
        require(not any(gold(cancelled.getpixel((x, y))) for x in range(475, 590)
                        for y in range(698, 715)), "没有取消场景草稿")
        click(151, 117)  # Show Hierarchy
        click(74, 213)  # Hood
        selected = image("selected")
        row = (12, 201, 185, 225)
        require(selected.getpixel((160, 209)) == (25, 93, 161), "没有选中 Hood")
        click(1236, 54)
        opened = image("menu")
        panel = (920, 130, 1260, 650)
        require(ImageChops.difference(opened.crop(panel), selected.crop(panel)).getbbox(),
                "Window 菜单没有展开，停止投键")
        type_keys("\x2e")  # VK_DELETE
        pressed = image("delete")
        require(ImageChops.difference(pressed.crop(row), opened.crop(row)).getbbox() is None,
                "菜单内按 Delete 后选中对象发生了变化")
        type_keys("\x1b")
        closed = image("closed")
        require(ImageChops.difference(closed.crop(row), opened.crop(row)).getbbox() is None,
                "Esc 关闭菜单时丢失选择")
        require(ImageChops.difference(closed.crop(panel), selected.crop(panel)).getbbox() is None,
                "未回到原 Inspector")
        post(0x10)
        require(proc.wait(timeout=12) == 0, "没有正常退出测试进程")
    require(snapshot(source) == before and snapshot(project) == copy and path.read_bytes() == saved,
            "工程或个人布局发生写入")
    print("20 tabs, typed draft, wrapped, retried, restored, protected and cancelled; Window keys preserved selection")
    print("unchanged", len(before), len(copy))


if __name__ == "__main__":
    main()
