"""Windows 实窗验收。只操作新建的 XGame 副本，第二次启动使用同一份场景。"""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import time

from verify import XGC, object_row, require, write
from verify_close import test_window
from verify_picker import filter_reference, prepared_project, wait_picker
from verify_projects import snapshot

SCENE = Path("scenes/showcase.json")
BLUE = "guid://17e23593a51c476c2f1047b0ca0c4389"
CONCRETE = "guid://235b50780baf2866df65bddf31c31470"
BOX = "guid://43b41a2008432f77ca7fbca93854f890"
SPHERE = "builtin://sphere"
SPINNER = "guid://3f3d4e9022e87bbfb39cb545d47fafa5"
JUMPER = "guid://036592f00d77acad5ddd43913b3c90d8"
BEEP = "guid://9b1f53440712e1c691708b1f952e9208"


def script_list(middle):
    return [{"kind": "string", "value": path} for path in (SPINNER, middle, "Scripts/B_Tail.lua")]


def components(scene, entity):
    return components_from_bytes(scene.read_bytes(), entity)


def components_from_bytes(data, entity):
    entities = json.loads(data)["payload"]["entities"]
    rows = next(row for row in entities if str(row["id"]) == entity)["components"]
    return {c["component"]: dict(c["fields"]) for c in rows}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--models", action="store_true", help="复验 Bouncer 的模型，默认复验 Ground 的材质")
    mode.add_argument("--scripts", type=Path, help="使用三档脚本验收生成的工程，复验第二个挂载项")
    mode.add_argument("--audio", type=Path, help="使用三档音频验收生成的工程，复验音频源剪辑")
    args = parser.parse_args()
    binaries = args.bin.resolve()
    source = (args.audio or args.scripts or prepared_project()).resolve()
    out = args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能在原工程内")
    out.mkdir(parents=True, exist_ok=False)
    if args.audio:
        project = out / "音频 复验"
        entity, row_y, component, field = "16", object_row(5), 770, "clip"
        choices = [("Beep", BEEP, 445), ("Click", "Resources/Audio/Click.wav", 469)]
        target = (1144, 225)
    elif args.scripts:
        project = out / "脚本 复验"
        entity, row_y, component, field = "16", object_row(5), 769, "paths"
        choices = [("A_Mid", script_list("Scripts/A_Mid.lua"), 445), ("Jumper", script_list(JUMPER), 637)]
        target = (1144, 269)
    elif args.models:
        project = out / "模型 复验"
        entity, row_y, component, field = "17", object_row(6), 513, "model"
        choices = [("Box", BOX, 445), ("sphere", SPHERE, 613)]
    else:
        project = out / "材质 复验"
        entity, row_y, component, field = "12", object_row(1), 514, "asset"
        choices = [("BlueGloss", BLUE, 445), ("Concrete", CONCRETE, 469)]
    before = snapshot(source)
    shutil.copytree(source, project)
    scene = project / SCENE
    expected = components(scene, entity)
    require(expected[component][field]["value"] == choices[-1][1], "XGame 初始引用已变")
    report = []
    for name, reference, y in choices:
        with test_window(binaries / "xgc-editor.exe", out, project) as (proc, hwnd, guard, post, click):
            initial = snapshot(project)
            if args.audio:
                # Click 由场景单独引用。Beep 还在 Jumper 中按路径引用，点音频源行定位。
                click(80, 704)
                click(380, 595)
                click(160, 469 if name == "Beep" else 445)
                click(1070, 453)
                click(80, 704)
            elif args.scripts:
                # 引用与预览各占一栏，脚本 GUID 和语法诊断不再影响第一行引用位置。
                click(80, 704)
                click(303, 595)
                click(160, 637 if name == "A_Mid" else 445)
                click(1070, 453)
                click(80, 704)
            else:
                click(90, row_y)
                target = filter_reference(hwnd, guard, click, "mesh" if args.models else "material")
            click(*target)
            wait_picker(hwnd, guard, out, f"{name}-open")
            click(160, y)
            # 应用按钮随资源类型改变宽度。取四种布局中取消按钮的交集。
            click(1110, 388)
            wait_picker(hwnd, guard, out, f"{name}-canceled", False)
            require(snapshot(project) == initial, "预览或取消改写了工程")
            click(*target)
            wait_picker(hwnd, guard, out, f"{name}-reopen")
            click(160, y)
            wait_picker(hwnd, guard, out, f"{name}-chosen")
            click(1210, 388)  # 应用
            wait_picker(hwnd, guard, out, f"{name}-applied", False)
            click(107, 55)  # 撤销
            click(174, 55)  # 重做
            require(snapshot(project) == initial, "保存前已改写工程")
            previous = scene.read_bytes()
            start = time.monotonic()
            click(42, 55)
            # Windows 原子替换期间可能短暂拒绝读。只重试读取，拿到新原文就立即校验。
            while True:
                require(proc.poll() is None and time.monotonic() - start < 10,
                        f"保存 {name} 后没有读到新场景")
                try:
                    current = scene.read_bytes()
                    if current != previous:
                        break
                except (FileNotFoundError, PermissionError):
                    pass
                time.sleep(0.1)
            expected[component][field]["value"] = reference
            require(components_from_bytes(current, entity) == expected,
                    f"未绑定 {name} 或改变了实体其他属性")
            post(0x10)
            require(proc.wait(timeout=10) == 0, "编辑器未正常关闭")
        require(components(scene, entity) == expected, f"关闭后 {name} 的实体内容改变")
        check = subprocess.run([binaries / "xgc.exe", "check", project], check=True,
                               capture_output=True, text=True, encoding="utf-8", timeout=90)
        require("problems=0" in check.stdout, check.stdout)
        report.append({"name": name, "check": check.stdout.strip()})
        print(name, "保存、关闭、体检通过", flush=True)
    require(before == snapshot(source), "原项目发生了变化")
    write(out / "results.json", report)


if __name__ == "__main__":
    main()
