"""只检查本次启动的编辑器。拒载前后和查看详情时均不得装载样例 DLL。"""
import argparse
from pathlib import Path
import shutil
import subprocess

from verify import XGC, require
from verify_close import test_window
from verify_projects import snapshot


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    editor = args.bin.resolve() / "xgc-editor.exe"
    source = (XGC.parent / "projects/XGame").resolve()
    out = args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能位于样例工程内")
    out.mkdir(parents=True)
    project = out / "XGame"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    require((project / "Plugins/behaviors.dll").is_file(), "缺少样例库")
    before = snapshot(project)
    with test_window(editor, out, project) as (proc, _, guard, post, click):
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
    print(f"副本 {len(before)} 个文件摘要和修改时间不变")


if __name__ == "__main__":
    main()
