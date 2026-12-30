"""在独立 XGame 副本上核对时间轴拖动、插入事件与存盘。"""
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


def tracks(scene):
    rows = json.loads(scene.read_text(encoding="utf8"))["payload"]["entities"]
    data = [(int(row["id"]), dict(c["fields"])["tracks"]["value"])
            for row in rows for c in row["components"] if c["component"] == 0x0507]
    require(len(data) == 1 and data[0][0] == 12, f"过场目标改变 {data}")
    return data[0][1]


def check(editor, out, project):
    original = snapshot(project)
    scene = project / SCENE
    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(name):
            guard()
            time.sleep(0.45)
            picture = ImageGrab.grab(window=hwnd).convert("RGB")
            require(picture.size == (1280, 720), "实窗客户区大小有变化")
            picture.save(out / f"{name}.png")
            return picture

        def mouse(x, y, action, held):
            guard()
            require(U.PostMessageW(hwnd, action, int(held), x + (y << 16)), "鼠标事件发送失败")

        guard()
        require(U.PostMessageW(hwnd, 0x86, 1, 0) and U.PostMessageW(hwnd, 7, 0, 0),
                "测试窗口未收到焦点消息")
        click(80, 189)
        click(1240, 55)
        capture("menu")
        click(979, 238)
        capture("create")
        click(64, 386)
        capture("start")
        require(snapshot(project) == original, "打开工具或创建轨道直接改写了工程")
        # 在刻度 36 按下，向右拖过一半，在 72 松手后立即移回 36。
        mouse(333, 464, 0x200, False)
        mouse(333, 464, 0x201, True)
        time.sleep(0.2)
        for x in (361, 410, 454, 493):
            mouse(x, 464, 0x200, True)
            time.sleep(0.15)
        mouse(562, 464, 0x200, True)
        mouse(562, 464, 0x202, False)
        mouse(333, 464, 0x200, False)
        capture("released")
        click(491, 437)
        capture("event")
        require(snapshot(project) == original, "未保存时改写了工程")
        click(39, 55)
        capture("saved")
        data = tracks(scene)
        print(data, flush=True)
        require("events:[(frame:72," in data, "事件没有落在第 72 帧")
        saved = scene.read_bytes()
        click(102, 54)
        click(39, 54)
        capture("undo")
        require("events:[]" in tracks(scene), "撤销未移除事件")
        click(181, 54)
        click(39, 54)
        capture("redo")
        require(scene.read_bytes() == saved, "重做后的场景与首次保存结果不一致")
        post(0x10)
        require(proc.wait(timeout=12) == 0, "退出失败")
    after = snapshot(project)
    require(set(original) == set(after) and
            [f for f in original if original[f] != after[f]] == [SCENE], "意外改写展示场景以外的文件")
    print("event frame 72, save, undo, redo OK", flush=True)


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
