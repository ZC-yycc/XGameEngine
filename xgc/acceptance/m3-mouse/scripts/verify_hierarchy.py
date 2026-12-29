"""在港口副本实测场景行、F2、拒绝关闭和保存，按键只发给当前子进程。"""
import argparse
import json
import shutil
import time
from pathlib import Path

from PIL import ImageGrab

from verify import SCENE, SOURCE, U, XGC, object_row, require, sha
from verify_close import test_window


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    args = parser.parse_args()
    out = args.out.resolve()
    require(not out.is_relative_to(SOURCE), "输出目录不能位于原工程内")
    out.mkdir(parents=True, exist_ok=False)
    print(out, flush=True)
    project = out / "港口副本"
    source_hash = sha(SOURCE / SCENE)
    shutil.copytree(SOURCE, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    scene = project / SCENE

    def names():
        data = json.loads(scene.read_bytes())
        return {int(row["id"]): dict(c["fields"])["value"]["value"]
                for row in data["payload"]["entities"]
                for c in row["components"] if c["component"] == 259}

    original = names()
    require(original[1] == "Camera" and original[5] == "DockPostB", "港口对象已变")
    editor = args.bin.resolve() / "xgc-editor.exe"
    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(name):
            guard()
            ImageGrab.grab(window=hwnd).save(out / f"{name}.png")

        def key(code):
            guard()
            scan = (U.MapVirtualKeyW(code, 0) << 16) | 1
            require(U.PostMessageW(hwnd, 0x100, code, scan), "按键失败")
            time.sleep(0.08)
            guard()
            require(U.PostMessageW(hwnd, 0x101, code, scan | 0xC0000000), "松键失败")
            time.sleep(0.15)

        capture("initial")
        for row, label in [(1, "north"), (5, "south")]:
            before = sha(scene)
            click(85, object_row(row))
            key(0x71)
            for c in label.upper():
                key(ord(c))
            capture(f"draft-{row}")
            post(0x10)
            time.sleep(0.8)
            guard()
            require(sha(scene) == before, "退出请求改写了场景")
            capture(f"recovered-{row}")
            key(0x0D)
            click(37, 55)
            original[row] = label
            capture(f"saved-{row}")
            require(names() == original, f"第 {row} 行改名错误 {names()}")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "退出失败")
    require(sha(SOURCE / SCENE) == source_hash, "原工程变化")
    print("Hierarchy Win32 OK", flush=True)


if __name__ == "__main__":
    main()
