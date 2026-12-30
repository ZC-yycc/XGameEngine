"""用独立角色场景核对暂停、重叠对象与停止后的恢复。只控制这次启动的 HWND。"""
import argparse
import json
from pathlib import Path
import time

from PIL import ImageChops, ImageGrab

from verify import XGC, require, write
from verify_close import SOURCE, test_window


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    editor = args.bin.resolve() / "xgc-editor.exe"
    out = args.out.resolve()
    require(not out.is_relative_to(SOURCE.parent.parent), "不能写入原项目")
    out.mkdir(parents=True)
    scene = out / "character.json"
    data = json.loads(SOURCE.with_name("character.json").read_text(encoding="utf8"))
    for entity in data["payload"]["entities"]:
        parts = entity["components"]
        # 独立世界只需角色、碰撞和几何。把角色放在区域中央，支持不同机器的暂停时刻。
        parts[:] = [c for c in parts if c["component"] != 769]
        if str(entity["id"]) == "5":
            for part in parts:
                if part["component"] in (257, 261):
                    dict(part["fields"])["position"]["value"][0] = 1.6
    write(scene, data)
    before = scene.stat().st_mtime_ns, scene.read_bytes()

    with test_window(editor, out, scene.name) as (proc, hwnd, guard, post, click):
        def capture(tag):
            time.sleep(0.65)
            guard()
            im = ImageGrab.grab(window=hwnd).convert("RGB")
            im.save(out / f"{tag}.png")
            return im

        capture("initial")
        click(74, 261)
        edit = capture("selection")
        click(419, 55)
        capture("play")
        click(485, 55)
        capture("paused")
        click(305, 90)
        capture("scene")
        click(823, 122)
        shown = capture("contacts")
        click(576, 55)
        step = capture("step")
        click(637, 55)
        stopped = capture("stop")
        post(0x10)
        require(proc.wait(timeout=30) == 0, "编辑器退出异常")

    require(before == (scene.stat().st_mtime_ns, scene.read_bytes()), "碰撞检查改写了场景")
    colors = shown.crop((290, 151, 916, 621)).getcolors(500000)
    counts = {color: n for n, color in colors}
    hits = [counts.get(color, 0) for color in [(244, 183, 86), (102, 213, 137)]]
    print(f"金色和绿色像素 {hits}")
    require(min(hits) > 12, "未同时显示触发器与角色轮廓")
    require(ImageChops.difference(step, shown).crop((930, 148, 1240, 198)).getbbox(),
            "单步后碰撞采样没有更新")
    for box in [(10, 169, 280, 320), (295, 133, 902, 676)]:
        require(not ImageChops.difference(stopped, edit).crop(box).getbbox(),
                f"停止后原场景、选择或显示设置未恢复 {box}")


if __name__ == "__main__":
    main()
