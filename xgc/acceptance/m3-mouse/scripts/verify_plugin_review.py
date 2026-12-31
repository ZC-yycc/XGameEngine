"""只检查本次启动的编辑器。拒载前后和查看详情时均不得装载样例 DLL。"""
import argparse
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import time

from PIL import ImageChops, ImageGrab

from verify import U, XGC, require
from verify_close import test_window
from verify_projects import snapshot


def module_check(proc, guard):
    def check(stage):
        guard()
        command = f"(Get-Process -Id {proc.pid} -ErrorAction Stop).Modules.ModuleName"
        result = subprocess.run(
            ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", command],
            capture_output=True, check=True, timeout=15, creationflags=subprocess.CREATE_NO_WINDOW)
        guard()
        modules = result.stdout.lower().splitlines()
        require(b"xgc-editor.exe" in modules, "没有取得本次编辑器的模块列表")
        require(b"behaviors.dll" not in modules, f"{stage} 装载了未授权库")
        print(stage, "未装载样例库")

    return check


def inspect(editor, out, project, action):
    scene = project / "scenes/components.json"
    with test_window(editor, out, scene) as (proc, hwnd, guard, post, click):
        check = module_check(proc, guard)

        def key(code):
            guard()
            scan = (U.MapVirtualKeyW(code, 0) << 16) | 1
            if code == 0x26:
                scan |= 1 << 24
            require(U.PostMessageW(hwnd, 0x100, code, scan), "按下失败")
            time.sleep(0.1)
            guard()
            require(U.PostMessageW(hwnd, 0x101, code, scan | 0xC0000000), "松开失败")
            time.sleep(0.6)

        def capture(name, box):
            guard()
            frame = ImageGrab.grab(window=hwnd).convert("RGB")
            frame.save(out / f"{action}-{name}.png")
            return frame.crop(box)

        def changed(a, b):
            return ImageChops.difference(a, b).getbbox() is not None

        if action == "edit":
            click(34, 55)
        before = snapshot(project)
        original = json.loads(scene.read_bytes())
        panel = (921, 120, 1268, 657)
        click(88, 213)
        spinner = capture("spinner", panel)
        click(1100, 596)
        source = capture("source", panel)
        require(changed(spinner, source), "未打开插件详情")
        if action == "read":
            check("组件来源")
            click(1090, 235)
            check("重验文件")
            click(1090, 264)
            reason = capture("reason", panel)
            require(changed(source.crop((0, 188, 330, 285)), reason.crop((0, 188, 330, 285))),
                    "未展开拒载原因")
            check("授权原因")
            key(0x1B)
            require(not changed(spinner, capture("back", panel)), "返回后原属性未恢复")
            click(1110, 596)
        click(1086, 382)
        capture("bobber", panel)
        click(1082, 556)
        field = (1078, 244, 1116, 261)
        value = capture("located", field)
        check("定位组件")
        if action == "read":
            # 编辑状态仍在，日志出现错误。单查模块不能识别一次漏掉的点击。
            footer = (300, 694, 1000, 719)
            ready = capture("ready", footer)
            controls = (460, 43, 666, 68)
            guard()
            controls_before = ImageGrab.grab(window=hwnd).convert("RGB").crop(controls)
            click(417, 55)
            check("定位后拒载")
            blocked = capture("blocked", footer)
            require(changed(ready, blocked), "点击 Play 后没有错误反馈")
            require(changed(ready.crop((95, 0, 154, 25)), blocked.crop((95, 0, 154, 25))),
                    "Play Log 未更新")
            guard()
            with ImageGrab.grab(window=hwnd) as frame:
                require(not changed(controls_before, frame.convert("RGB").crop(controls)),
                        "未经授权却进入了 Play")
        elif action == "edit":
            click(1095, 253)
            key(0x26)
            key(0x0D)
            click(1125, 226)
            capture("default", panel)
            check("查看默认值")
            key(0x1B)
            after = capture("changed", field)
            require(changed(value, after), "幅度未变化")
            click(106, 55)
            require(not changed(value, capture("undo", field)), "撤销未恢复幅度")
            click(177, 55)
            require(not changed(after, capture("redo", field)), "重做未恢复幅度")
            require(snapshot(project) == before, "保存前改写了磁盘")
            click(35, 55)
            check("保存")
        post(0x10)
        require(proc.wait(timeout=25) == 0, "组件检查后关闭失败")
    if action != "edit":
        require(snapshot(project) == before, "浏览组件改写了工程")
        return value
    saved = snapshot(project)
    key_path = scene.relative_to(project)
    require({p for p in before.keys() | saved.keys() if before.get(p) != saved.get(p)} == {key_path},
            "写入范围超出组件场景")
    verify_step(original, json.loads(scene.read_bytes()))
    require(not changed(after, inspect(editor, out, project, "reopened")), "重开未恢复已保存的幅度")


def verify_step(original, saved):
    def target(doc):
        world = doc["payload"]
        entity = next(e for e in world["entities"] if e["id"] == "9")
        component = next(c for c in entity["components"] if c["component"] == 0x80000002)
        return world, entity, dict(component["fields"])["amplitude"]

    initial = target(original)
    final = target(saved)
    require(math.isclose(initial[2]["value"], 0.60, abs_tol=1e-6)
            and math.isclose(final[2]["value"], 0.65, abs_tol=1e-6), "未按声明步长写入")
    for i in (0, 1):
        require(final[i]["revision"] > initial[i]["revision"], "缺少版本更新")
        initial[i]["revision"] = final[i]["revision"]
    initial[2]["value"] = final[2]["value"]
    require(original == saved, "改到了幅度与版本以外的值")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    editor = args.bin.resolve() / "xgc-editor.exe"
    source = Path(os.environ.get("XGC_EDITOR_PLUGIN_SAMPLE", XGC.parent / "projects/XGame")).resolve()
    require((source / "project.xgc").is_file() and (source / "Plugins/behaviors.dll").is_file(),
            "需要已准备的 XGame 副本")
    require(not os.environ.get("XGC_EDITOR_PLUGIN_TRUST"), "请先清除测试用授权")
    out = args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能位于样例工程内")
    out.mkdir(parents=True)
    project = out / "XGame"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    before = snapshot(project)
    with test_window(editor, out, project) as (proc, _, guard, post, click):
        check = module_check(proc, guard)
        check("打开")
        click(417, 55)
        check("拒载")
        click(377, 706)
        click(1210, 524)
        check("详情")
        click(845, 509)
        check("依赖")
        click(994, 482)
        check("复核")
        click(908, 509)
        click(806, 482)
        check("返回")
        post(0x10)
        require(proc.wait(timeout=25) == 0, "编辑器未正常退出")
    require(snapshot(project) == before, "查看插件记录改写了工程")
    inspect(editor, out, project, "read")
    require(snapshot(project) == before, "查看组件或拒载改写了工程")
    print(f"副本 {len(before)} 个文件摘要和修改时间不变")
    edit = out / "edit"
    edit.mkdir()
    inspect(editor, edit, shutil.copytree(project, edit / "XGame"), "edit")
    print("幅度从 0.60 改为 0.65，撤销、重做、保存和重开通过")


if __name__ == "__main__":
    main()
