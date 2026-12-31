"""在 XGame 展示场景的独立副本中验证 Win32 的 Play 热重载与错误定位。"""
import argparse
import json
from pathlib import Path
import time

from PIL import ImageGrab

from verify import XGC, require, sha, write
from verify_close import SOURCE, test_window


def make_scene(scene):
    # 使用展示场景的地面、方块与相机，去掉外部资源和物理，不需要工程授权。
    data = json.loads(SOURCE.read_text(encoding="utf8"))
    rows = data["payload"]["entities"]
    rows[:] = [row for row in rows if int(row["id"]) in (12, 16, 35)]
    require(len(rows) == 3, "展示场景的地面、Spinner 或相机已变")
    for row in rows:
        components = row["components"]
        ids = {257, 259, 261, 513, 514, 515}
        for component in components:
            if component["component"] == 514:
                dict(component["fields"])["asset"]["value"] = ""
        if int(row["id"]) == 16:
            ids.add(769)
            script = next(c for c in components if c["component"] == 769)
            dict(script["fields"])["paths"]["value"] = [{"kind": "string", "value": "计数.lua"}]
        components[:] = [c for c in components if c["component"] in ids]
    write(scene, data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    args = parser.parse_args()
    out = args.out.resolve()
    require(not out.is_relative_to(SOURCE.parent.parent), "输出目录不能在 XGame 内")
    out.mkdir(parents=True, exist_ok=False)
    editor = args.bin.resolve() / "xgc-editor.exe"
    scene, script = out / "展示副本.json", out / "计数.lua"
    original = sha(SOURCE)
    make_scene(scene)
    baseline = sha(scene)
    script.write_text("""function start(ctx) state_set(ctx,'n',1) end
function update(ctx) set_pos(ctx,-1,1,0) end
""", encoding="utf8")
    with test_window(editor, out, scene.name) as (proc, hwnd, guard, post, click):
        def capture(name):
            guard()
            shot = ImageGrab.grab(window=hwnd)
            shot.save(out / f"{name}.png")
            return shot

        initial = capture("initial")
        click(264, 55)   # 创建未保存的第四个实体
        created = capture("created")
        click(416, 55)   # Play
        click(497, 55)   # Pause
        script.write_text("-- 占行\n" * 36 + "local = 10\n", encoding="utf8")
        time.sleep(2.2)  # 等待真正的文件轮询，单步覆盖状态栏
        click(576, 55)
        click(53, 705)   # 单世界没有资源浏览器
        error = capture("error")
        click(1215, 550)  # View Source
        line = capture("line")
        click(1140, 530)  # Close Source
        script.write_text("""function start(ctx) state_set(ctx,'n',999) end
function update(ctx)
    assert(state_get(ctx,'n')==1,'unexpected restart')
    set_pos(ctx,1,1,0)
end
""", encoding="utf8")
        time.sleep(2.2)
        click(576, 55)
        fixed = capture("fixed")
        click(637, 55)   # Stop
        stopped = capture("stopped")
        click(106, 55)   # Undo，撤销第四个实体，回到保存点
        undo = capture("undo")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "编辑器未正常退出或仍有未撤销的草稿")

    require(sha(scene) == baseline and sha(SOURCE) == original, "检查过程改写了场景")
    report = measure(initial, created, error, line, fixed, stopped, undo)
    report.update(editor=sha(editor), source=original, scene=baseline, exit=proc.returncode)
    write(out / "results.json", report)
    validate(report)
    print("Play 诊断、定位、热重载和关闭复验通过", flush=True)


def measure(initial, created, error, line, fixed, stopped, undo):
    # 在当前测试窗口分开检查源码、故障、恢复与对象行。逐字内容、步号和状态由同组 Rust 测试复核。
    def red(rgb):
        return rgb[0] > 180 and max(rgb[1:3]) < 135

    def green(rgb):
        return rgb[1] > 150 and rgb[0] < 135 and rgb[2] < 180

    def selected(rgb):
        return rgb[2] > 130 and rgb[2] > rgb[1] > rgb[0] + 40

    def count(shot, region, matches):
        colors = shot.crop(region).getcolors(maxcolors=12000)
        return sum(n for n, rgb in colors if matches(rgb))

    # 只有正确重载并保留原 state 才能执行新的 set_pos。用方块深蓝色侧面复核位移。
    def cube_x(shot):
        pixels = shot.load()
        xs = [x for x in range(315, 855) for y in range(170, 420)
              if pixels[x, y][2] - pixels[x, y][0] > 40 and pixels[x, y][0] < 85]
        require(len(xs) > 200, "未找到 Spinner 的蓝色侧面")
        return round(sum(xs) / len(xs), 1)

    # 第四行从空白变成有文字，停止后仍须保留。撤销后再次与创建前的空白区一致。
    fourth = (16, 252, 226, 269)

    def contents(shot):
        return count(shot, fourth, lambda rgb: min(rgb[:3]) > 135)

    # 故障恢复后标题变灰，另有绿色恢复步。两项都要检查，不能只凭顶部重载成功判定。
    return dict(original_x=cube_x(error), reloaded_x=cube_x(fixed),
                failure=count(error, (0, 535, 90, 565), red),
                line=count(line, (780, 550, 811, 685), red),
                code=count(line, (812, 550, 915, 685), red),
                spinner=count(line, (105, 205, 190, 220), selected),
                reloaded=count(fixed, (0, 508, 90, 537), green),
                retained=count(fixed, (0, 570, 90, 597), lambda rgb: min(rgb[:3]) > 115),
                recovered=count(fixed, (0, 601, 90, 624), green),
                initial=contents(initial), created=contents(created),
                stopped=contents(stopped), undo=contents(undo))


def validate(report):
    require(report["reloaded_x"] > report["original_x"] + 50, "修复后方块没有向右移动")
    for key in ("failure", "line", "code", "spinner", "reloaded", "retained", "recovered",
                "created", "stopped"):
        require(report[key] >= 15, f"未确认 {key}，请检查截图")
    require(report["initial"] == report["undo"] == 0, "撤销没有恢复到创建前的三个实体")


if __name__ == "__main__":
    main()
