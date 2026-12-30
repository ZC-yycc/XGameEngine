"""复核 Scene List 里按名称加载的启动关、数字索引和实际入包文件。"""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import time

from verify_projects import snapshot

ENTRY, VALLEY, PORT, END = (f"levels/{name}.json" for name in ("启航", "河谷", "海港", "尾声"))


def verify(binaries, project, out, indices):
    before = snapshot(project)

    def run(name, *args):
        exe = binaries / (name + (".exe" if os.name == "nt" else ""))
        proc = subprocess.run([exe, *args], capture_output=True, text=True,
                              encoding="utf-8", timeout=90)
        assert proc.returncode == 0, (args, proc.stdout, proc.stderr)
        return proc.stdout.strip()

    def play(path, *args):
        response = run("xgc-player", path, "60", *args)
        match = re.search(r"frames=60 .*hash=([0-9a-f]+)", response)
        assert match, response
        return match[1]

    check = run("xgc", "check", project)
    assert "scenes=4 " in check and "problems=0" in check, check
    run("xgc", "pack", project, out)
    content = json.loads((out / "cook.json").read_bytes())["content"]
    catalog = content["scene_catalog"]
    assert catalog["entry_scene"] == ENTRY
    assert catalog["build_order"] == indices, catalog
    assert {f["scene"] for f in catalog["files"]} == {ENTRY, VALLEY, PORT, END}
    results = []
    for path in (project, out):
        baseline = play(path)
        hashes = {name: play(path, "--scene", name) for name in (ENTRY, VALLEY, PORT, END)}
        assert hashes[ENTRY] == baseline != hashes[END], hashes
        results.append(hashes)
    assert results[0] == results[1] and snapshot(project) == before
    print(project.name, "入口", ENTRY, "顺序", indices, "入包", len(results[0]), results[0])
    return results[0]


def windows(binaries, project, folder):
    from verify import Window
    from verify_close import U, C, W, test_window
    from PIL import ImageGrab

    root = folder / "切换复核"
    shutil.copytree(project, root)
    before = snapshot(root)
    with test_window(binaries / "xgc-editor.exe", folder, root) as (proc, hwnd, guard, post, click):
        # 只在本次测试窗口的客户区内拖动。每次移动都核对焦点、遮挡和坐标。
        cursor = W.POINT()
        assert U.GetCursorPos(C.byref(cursor))
        try:
            window = Window(proc, 24, 1280, folder)
            click(198, 20)
            for attempt in ("cancel", "save"):
                window.point(100, 562)
                try:
                    U.mouse_event(2, 0, 0, 0, 0)
                    time.sleep(0.14)
                    for y in (572, 581, 591, 598):
                        window.point(100, y)
                    window.guard(100, 598)
                    ImageGrab.grab(window=hwnd).save(folder / f"{attempt}-preview.png")
                finally:
                    U.mouse_event(4, 0, 0, 0, 0)
                time.sleep(0.65)
                guard()
                ImageGrab.grab(window=hwnd).save(folder / f"{attempt}-draft.png")
                assert snapshot(root) == before
                if attempt == "cancel":
                    click(1124, 467)
                    assert snapshot(root) == before
                    click(198, 20)
                else:
                    click(1210, 467)
        finally:
            if U.GetForegroundWindow() == hwnd:
                U.SetCursorPos(cursor.x, cursor.y)
        post(0x10)
        assert proc.wait(timeout=10) == 0
    after = snapshot(root)
    assert {k for k in before.keys() | after.keys() if before.get(k) != after.get(k)} == {Path("project.xgc")}
    return verify(binaries, root, folder / "package", [PORT, VALLEY])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("projects", type=Path, help="XGC_ORDER_OUTPUT")
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--windows", action="store_true")
    args = parser.parse_args()
    folder = args.out.resolve()
    binaries = args.bin.resolve()
    folder.mkdir(parents=True)
    rows = []
    for width in (1280, 1440, 1920):
        root = args.projects.resolve() / f"航路 {width}"
        rows.append(verify(binaries, root, folder / f"package-{width}", [VALLEY, PORT]))
    if args.windows:
        rows.append(windows(binaries, root, folder / "windows"))
    assert all(row == rows[0] for row in rows)
    (folder / "hashes.json").write_text(json.dumps(rows, ensure_ascii=False, indent=2), encoding="utf-8")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("请启用 Python 断言")
    main()
