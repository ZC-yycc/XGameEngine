"""在双场景工程副本里通过 Windows 实窗添加组件并挂载脚本，验证原生与游戏包的切场。"""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess

from verify import XGC, object_row, require, write
from verify_close import add_component, test_window
from verify_projects import FIRST, END, snapshot

LUA = "Scripts/Finish.lua"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path, help="双场景复验生成的跳台工程")
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    args = parser.parse_args()
    binaries = args.bin.resolve()
    source = args.project.resolve()
    out = args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能在原工程内")
    out.mkdir(parents=True, exist_ok=False)
    before = snapshot(source)
    root, package = out / "脚本切场", out / "package"
    shutil.copytree(source, root)

    def run(name, *argv):
        return subprocess.run([binaries / f"{name}.exe", *argv], capture_output=True,
                              text=True, encoding="utf-8", timeout=90, check=True).stdout

    def play(project, *args):
        line = run("xgc-player", project, "60", *args)
        match = re.search(r"frames=60 entities=1 scripts=0 hash=([0-9a-f]+)", line)
        require(match, line)
        return match[1]

    # 保持另一关独立，确认两个入口的结果本来不同。脚本在第一次固定步请求切换。
    scene = root / FIRST
    data = json.loads(scene.read_bytes())
    rows = data["payload"]["entities"]
    require(len(rows) == 1 and [c["component"] for c in rows[0]["components"]] == [257, 259],
            "需要只有变换和名字的双场景复验工程")
    entry, end = play(root), play(root, "--scene", END)
    require(entry != end, "入口与通关关卡无法区分")
    with (root / LUA).open("x", encoding="utf-8") as script:
        script.write(f'function start(ctx)\n    load_scene(ctx, "{END}")\nend\n')
    with test_window(binaries / "xgc-editor.exe", out, root) as (proc, hwnd, guard, post, click):
        initial = snapshot(root)
        click(89, object_row(1))
        add_component(hwnd, guard, click, "lua")
        click(1104, 417)  # 空列表下的添加脚本
        click(160, 445)
        click(1210, 388)
        require(initial == snapshot(root), "保存前工程已被改写")
        click(42, 55)
        saved = json.loads(scene.read_bytes())["payload"]["entities"][0]["components"]
        require([c["component"] for c in saved] == [257, 259, 769], "没有添加脚本组件")
        paths = dict(saved[2]["fields"])["paths"]["value"]
        require(paths == [{"kind": "string", "value": LUA}], f"脚本未写入列表 {paths}")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "编辑器未正常关闭")
    saved = snapshot(root)
    report = run("xgc", "check", root)
    require("scripts=1" in report and "problems=0" in report, report)
    run("xgc", "pack", root, package)
    require((root / LUA).read_bytes() == (package / LUA).read_bytes(), "脚本未原样打包")
    require(not (root / (LUA + ".meta")).exists(), "保存生成了元数据")
    for project in (root, package):
        require(play(project) == play(project, "--scene", FIRST) == play(project, "--scene", END) == end,
                f"入口脚本未切到通关场景 {project}")
    require(snapshot(source) == before and snapshot(root) == saved, "原件或回放工程发生变化")
    write(out / "results.json", {"entry_before": entry, "after": end, "check": report.strip()})
    print(f"无插件工程挂载与切场通过 {entry} -> {end}")


if __name__ == "__main__":
    main()
