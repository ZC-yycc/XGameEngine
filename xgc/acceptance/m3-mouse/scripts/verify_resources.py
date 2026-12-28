"""Windows 实窗验收。只操作新建的 XGame 副本，第二次启动使用同一份场景。"""
import argparse
import json
from pathlib import Path
import shutil
import subprocess

from verify import XGC, require, write
from verify_close import test_window
from verify_projects import snapshot

SCENE = Path("scenes/showcase.json")
BLUE = "guid://17e23593a51c476c2f1047b0ca0c4389"
CONCRETE = "guid://235b50780baf2866df65bddf31c31470"
BOX = "guid://43b41a2008432f77ca7fbca93854f890"
SPHERE = "builtin://sphere"


def components(scene, entity):
    entities = json.loads(scene.read_bytes())["payload"]["entities"]
    rows = next(row for row in entities if str(row["id"]) == entity)["components"]
    return {c["component"]: dict(c["fields"]) for c in rows}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--models", action="store_true", help="复验 Bouncer 的模型，默认复验 Ground 的材质")
    args = parser.parse_args()
    binaries = args.bin.resolve()
    source = XGC.parent / "projects/XGame"
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    if args.models:
        project = out / "模型 复验"
        entity, row_y, component, field = "17", 282, 513, "model"
        choices = [("Box", BOX, 236), ("sphere", SPHERE, 453)]
    else:
        project = out / "材质 复验"
        entity, row_y, component, field = "12", 162, 514, "asset"
        choices = [("BlueGloss", BLUE, 236), ("Concrete", CONCRETE, 267)]
    before = snapshot(source)
    shutil.copytree(source, project)
    scene = project / SCENE
    expected = components(scene, entity)
    require(expected[component][field]["value"] == choices[-1][1], "XGame 初始引用已变")
    report = []
    for name, reference, y in choices:
        with test_window(binaries / "xgc-editor.exe", out, project) as (proc, _, _, post, click):
            click(90, row_y)
            initial = snapshot(project)
            click(1144, 567)
            click(420, y)
            click(861, 545)  # 取消
            require(snapshot(project) == initial, "预览或取消改写了工程")
            click(1144, 567)
            click(420, y)
            click(945, 545)  # 应用
            click(107, 55)  # 撤销
            click(174, 55)  # 重做
            require(snapshot(project) == initial, "保存前已改写工程")
            click(42, 55)
            expected[component][field]["value"] = reference
            require(components(scene, entity) == expected, f"未绑定 {name} 或改变了实体其他属性")
            post(0x10)
            require(proc.wait(timeout=10) == 0, "编辑器未正常关闭")
        check = subprocess.run([binaries / "xgc.exe", "check", project], check=True,
                               capture_output=True, text=True, encoding="utf-8", timeout=90)
        require("problems=0" in check.stdout, check.stdout)
        report.append({"name": name, "check": check.stdout.strip()})
        print(name, "保存、关闭、体检通过", flush=True)
    require(before == snapshot(source), "原项目发生了变化")
    write(out / "results.json", report)


if __name__ == "__main__":
    main()
