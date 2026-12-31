"""在完整副本实测预制体放置、取消、保存及历史。仅向本次测试子进程投递消息。"""
import argparse
from pathlib import Path
import shutil
import subprocess
import time

from PIL import ImageGrab

from verify import U, XGC, require
from verify_close import test_window
from verify_parenting import read_scene
from verify_projects import snapshot


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--project", type=Path, default=XGC.parent / "projects/XGame",
                        help="已准备的 XGame 工程，只读复制到输出目录")
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--precise", action="store_true", help="核对键入的精确根位置")
    args = parser.parse_args()
    binaries = args.bin.resolve()
    source = args.project.resolve(strict=True)
    require((source / "project.xgc").is_file(), "请用 --project 指定已准备的 XGame 工程")
    out = args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能位于原工程内")
    out.mkdir(parents=True, exist_ok=False)
    print(out, flush=True)
    before = snapshot(source)
    project = out / "放置复验"
    shutil.copytree(source, project)
    scene = project / "scenes/showcase.json"
    original = read_scene(scene)
    with test_window(binaries / "xgc-editor.exe", out, project) as (proc, hwnd, guard, post, click):
        def capture(name):
            guard()
            ImageGrab.grab(window=hwnd).save(out / f"{name}.png")

        def save(count):
            old = scene.read_bytes()
            click(40, 55)
            start = time.monotonic()
            while time.monotonic() - start < 8:
                guard()
                try:
                    if scene.read_bytes() != old:
                        rows = read_scene(scene)
                        require(len(rows) == count, f"保存后有 {len(rows)} 个对象，期望 {count}")
                        return rows
                except (FileNotFoundError, PermissionError):
                    pass
                time.sleep(0.1)
            raise RuntimeError("保存没有产生新场景")

        baseline = snapshot(project)
        click(80, 704)
        click(57, 660)
        capture("card")
        def key(code):
            guard()
            scan = (U.MapVirtualKeyW(code, 0) << 16) | 1
            require(U.PostMessageW(hwnd, 0x100, code, scan), "按下失败")
            time.sleep(0.07)
            guard()
            require(U.PostMessageW(hwnd, 0x101, code, scan | 0xC0000000), "松开失败")
            time.sleep(0.12)

        click(96 if args.precise else 48, 629)
        capture("armed")
        key(0x1B)
        time.sleep(0.6)
        capture("canceled")
        require(snapshot(project) == baseline, "预览或取消消耗项目编号或写盘")
        # 后台窗口可能已收到 WM_MOUSELEAVE。第二次点击换到同一按钮的另一点，
        # 保证后端收到新的指针位置，再核对第二次打开的预览。
        if args.precise:
            click(101, 631)
            capture("reopened")
            for x, value in [(81, "1.125"), (206, "-0.125"), (362, "2.875")]:
                click(x, 433)
                key(0x23)  # End
                key(8)
                for char in value:
                    key({".": 0xBE, "-": 0xBD}.get(char, ord(char)))
            capture("typed")
            require(snapshot(project) == baseline, "精确预览写了工程")
            click(73, 505)
            expected = [1.125, -0.125, 2.875]
        else:
            click(53, 631)
            capture("reopened")
            click(602, 444)
            expected = [1, 0.5, 3]
        capture("placed")
        require(read_scene(scene) == original, "未经保存写入场景")
        placed = save(len(original) + 3)
        fresh = sorted(placed.keys() - original.keys())
        root, middle, top = fresh
        require(placed[root][2050]["root"] and placed[root][2050]["source"].startswith("guid://"),
                "新根缺少预制体来源")
        require(placed[middle][260]["entity"] == root and placed[top][260]["entity"] == middle,
                "子树挂接有误")
        pos = placed[root][257]["position"]
        require(pos == expected if args.precise else
                max(abs(a - b) for a, b in zip(pos, expected, strict=True)) < 0.002,
                f"根位置异常 {pos}")
        first = scene.read_bytes()
        click(106, 55)
        undone = save(len(original))
        require(undone.keys() == original.keys(), "撤销后实体集合有误")
        click(176, 55)
        save(len(placed))
        require(scene.read_bytes() == first, "重做后保存字节变化")
        capture("redo")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "退出失败")
    check = subprocess.run([binaries / "xgc.exe", "check", project], check=True,
                           capture_output=True, text=True, encoding="utf-8", timeout=90)
    require("problems=0" in check.stdout, check.stdout)
    require(snapshot(source) == before, "原工程有变化")
    print(f"Placement Win32 OK {fresh} at {pos}", flush=True)


if __name__ == "__main__":
    main()
