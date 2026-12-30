"""实窗框选 XGame 柱体，按预制体还原位置，复查保存文件与撤销。"""
import argparse
import json
from pathlib import Path
import shutil
import time

from PIL import ImageGrab

from verify import U, XGC, require
from verify_close import test_window
from verify_projects import snapshot


SCENE = Path("scenes/showcase.json")


def positions(path):
    rows = json.loads(path.read_text(encoding="utf8"))["payload"]["entities"]
    return {(int(row["id"]), c["component"]): dict(c["fields"])["position"]["value"]
            for row in rows if int(row["id"]) in (22, 23, 24)
            for c in row["components"] if c["component"] in (257, 261)}


def check(editor, out, project):
    original = snapshot(project)
    scene = project / SCENE
    start = positions(scene)
    require(len(start) == 6 and start[22, 257] == [-9, 0.5, 0], "XGame 柱体基线不符")
    # 展示场景原件的派生变换滞后。打开后按单位旋转、单位父缩放逐层求解，撤销须恢复打开时的值。
    for n in [23, 24]:
        start[n, 261] = [a + b for a, b in zip(start[n - 1, 261], start[n, 257])]
    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(name):
            guard()
            time.sleep(0.45)
            picture = ImageGrab.grab(window=hwnd).convert("RGB")
            require(picture.size == (1280, 720), "实窗客户区大小有变化")
            picture.save(out / f"{name}.png")
            return picture

        def mouse(x, y, edge=None):
            guard()
            xy = x + (y << 16)
            ok = U.PostMessageW(hwnd, 0x200, int(edge != 0x201), xy)
            if edge is not None:
                ok = ok and U.PostMessageW(hwnd, edge, int(edge == 0x201), xy)
            require(ok, "框选事件投递失败")
            time.sleep(0.18)

        guard()
        require(U.PostMessageW(hwnd, 0x86, 1, 0) and U.PostMessageW(hwnd, 7, 0, 0),
                "测试窗口未收到焦点消息")
        capture("before")
        # 不移动系统鼠标。后台窗口会在移动后收到移出事件，最后一步与松手一起投递。
        mouse(379, 199, 0x201)
        for i in range(1, 7):
            mouse(379 + 99 * i // 8, 199 + 214 * i // 8)
        mouse(478, 413, 0x202)
        selected = capture("selection")
        for y in [429, 453, 477]:
            # GPU 抖动会使纯色背景偏移一个色阶。
            pixel = selected.getpixel((159, y))
            require(max(abs(a - b) for a, b in zip(pixel, (25, 93, 161))) <= 1,
                    f"未选中第 {y} 行")
        click(1010, 292)
        click(985, 325)
        capture("review")
        require(snapshot(project) == original, "查看来源时工程被改写")
        click(970, 562)
        capture("restored")
        require(snapshot(project) == original, "还原直接改写了磁盘")
        click(39, 54)
        capture("saved")
        restored = positions(scene)
        require(restored[22, 257] == restored[22, 261] == [0, 0, 0], "实例根位置未恢复")
        for n in [23, 24]:
            require(restored[n, 257] == start[n, 257], f"#{n} 局部位置被误改")
            expected = [a + b for a, b in zip(restored[n - 1, 261], start[n, 257])]
            require(all(abs(a - b) < 1e-5 for a, b in zip(restored[n, 261], expected)),
                    f"#{n} 世界位置未传播")
        saved = scene.read_bytes()
        print("restored", restored, flush=True)
        click(102, 54)
        click(39, 54)
        capture("undo")
        require(positions(scene) == start, "一次撤销未恢复整棵实例")
        click(181, 54)
        click(39, 54)
        capture("redo")
        require(scene.read_bytes() == saved, "重做后的场景与首次还原保存不一致")
        post(0x10)
        require(proc.wait(timeout=12) == 0, "退出失败")
    after = snapshot(project)
    require(set(original) == set(after) and
            [f for f in original if original[f] != after[f]] == [SCENE], "意外改写场景以外文件")
    print("selection #22-24, review, revert, save, undo, redo OK", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--project", type=Path, default=XGC.parent / "projects/XGame")
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    source, out = args.project.resolve(), args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能在源工程内")
    original = snapshot(source)
    out.mkdir(parents=True)
    project = out / "XGame"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    try:
        check(args.bin.resolve() / "xgc-editor.exe", out, project)
    finally:
        require(snapshot(source) == original, "源工程已变化")
        print("original unchanged", len(original))


if __name__ == "__main__":
    main()
