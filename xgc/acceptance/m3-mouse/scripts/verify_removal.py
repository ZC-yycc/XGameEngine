"""在隔离实窗中删除含有两级后代的普通父项，逐次核对磁盘和撤销。"""
import argparse
import json
from pathlib import Path

from PIL import ImageGrab

from verify import XGC, object_row, require, sha, write
from verify_close import SOURCE, test_window


def branch_copy(out):
    scene = out / "branch.json"
    digest = sha(SOURCE)
    data = json.loads(SOURCE.read_bytes())
    rows = data["payload"]["entities"]
    # 只用内置网格、变换和相机。脱离外链资产、插件和 Lua，保留原始编号和父子关系。
    rows[:] = [row for row in rows if int(row["id"]) in (12, 13, 14, 15, 35)]
    for row in rows:
        components = row["components"]
        components[:] = [c for c in components if c["component"] in (257, 259, 260, 261, 513, 515)]
    write(scene, data)
    return scene, digest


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

    def ids():
        return {int(r["id"]) for r in json.loads(scene.read_bytes())["payload"]["entities"]}

    with test_window(args.bin.resolve() / "xgc-editor.exe", out, scene.name) as window:
        proc, hwnd, guard, post, click = window

        def capture(name):
            guard()
            ImageGrab.grab(window=hwnd).save(out / f"{name}.png")

        click(34, 55)
        before = sha(scene)
        require(ids() == {12, 13, 14, 15, 35}, "场景基准已变")
        click(86, object_row(2))
        click(339, 55)
        capture("review")
        click(137, 152)
        click(34, 55)
        require(sha(scene) == before, "取消后场景变化")
        click(339, 55)
        click(59, 152)
        require(sha(scene) == before, "确认删除但尚未保存就改写场景")
        click(34, 55)
        capture("saved")
        require(ids() == {12, 35}, f"没有只删除完整分支 {ids()}")
        after = sha(scene)
        click(104, 55)
        click(34, 55)
        capture("undo")
        require(sha(scene) == before, "撤销后保存与基准字节不同")
        click(175, 55)
        click(34, 55)
        capture("redo")
        require(sha(scene) == after, "重做后保存与首次删除字节不同")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "退出失败")
    require(sha(SOURCE) == digest, "原件已变化")
    print("Branch removal Win32 OK", flush=True)


if __name__ == "__main__":
    main()
