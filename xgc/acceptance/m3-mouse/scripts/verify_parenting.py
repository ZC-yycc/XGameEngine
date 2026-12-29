"""在五对象隔离场景中拖放平台分支，核对保存、撤销、重做和世界变换。"""
import argparse
import ctypes as C
from ctypes import wintypes as W
import json
from pathlib import Path
import time

from PIL import ImageGrab

from verify import U, Window, XGC, object_row, require, sha
from verify_close import SOURCE, test_window
from verify_removal import branch_copy


def read_scene(path):
    rows = json.loads(path.read_bytes())["payload"]["entities"]
    return {int(r["id"]): {c["component"]: {key: field["value"] for key, field in c["fields"]}
                          for c in r["components"]} for r in rows}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    args = parser.parse_args()
    out = args.out.resolve()
    require(not out.is_relative_to(SOURCE.parent.parent), "输出目录不能位于原工程内")
    out.mkdir(parents=True, exist_ok=False)
    print(out, flush=True)
    scene, digest = branch_copy(out)
    with test_window(args.bin.resolve() / "xgc-editor.exe", out, scene.name) as window:
        proc, hwnd, guard, post, click = window

        def capture(name):
            guard()
            ImageGrab.grab(window=hwnd).save(out / f"{name}.png")

        click(34, 55)
        before = sha(scene)
        original = read_scene(scene)
        require(original[14][260]["entity"] == 13, "初始父级应为 #13")
        click(86, object_row(3))
        capture("selected")
        cursor = W.POINT()
        require(U.GetCursorPos(C.byref(cursor)), "无法取得鼠标位置")
        guard()
        # winit 会去掉重复坐标。先进入相邻点，避免与后台选择的最后一条消息相同。
        w = Window(proc, 40, 1280, out)
        try:
            w.point(100, object_row(3))
            w.point(86, object_row(3))
            try:
                U.mouse_event(2, 0, 0, 0, 0)
                time.sleep(0.07)
                for step in range(1, 5):
                    w.point(86, object_row(3) - 12 * step)
                capture("over")
            finally:
                U.mouse_event(4, 0, 0, 0, 0)
                time.sleep(0.5)
        finally:
            if U.GetForegroundWindow() == hwnd:
                U.SetCursorPos(cursor.x, cursor.y)
            guard()
            U.SetWindowPos(hwnd, 1, 0, 0, 0, 0, 0x13)
        require(sha(scene) == before, "松手不能提前保存")
        click(34, 55)
        capture("saved")
        after = sha(scene)
        moved = read_scene(scene)
        require(moved[14][260]["entity"] == 12, "未挂到地面 #12")
        require(moved[15][260]["entity"] == 14, "后代 #15 被拆开")
        require(moved.keys() == original.keys(), "移动改变了对象集合")
        for entity in moved:
            for field, vector in original[entity][261].items():
                delta = max(abs(a - b) for a, b in zip(vector, moved[entity][261][field], strict=True))
                require(delta < 1e-5, f"#{entity} 世界变换 {field} 偏移 {delta}")
        click(104, 55)
        click(34, 55)
        capture("undo")
        require(sha(scene) == before, "撤销后保存与基准字节不同")
        click(175, 55)
        click(34, 55)
        capture("redo")
        require(sha(scene) == after, "重做后保存与首次移动字节不同")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "退出失败")
    require(sha(SOURCE) == digest, "原件已变化")
    print("Reparent Win32 OK", flush=True)


if __name__ == "__main__":
    main()
