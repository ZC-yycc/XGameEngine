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


def trace_hashes(trace, scene, final):
    # 三个空场景的世界状态完全相同。必须核对每一步实际选中的名称，不能从哈希推断身份。
    header, *lines = trace.read_text(encoding="utf-8").splitlines()
    assert header.split("\t")[:5] == ["step", "generation", "scene", "entities", "world_hash"]
    assert len(lines) == 60, (scene, len(lines))
    hashes = []
    for step, line in enumerate(lines, 1):
        fields = line.split("\t")
        assert len(fields) >= 5 and fields[:2] == [str(step), "0"], (scene, step, fields)
        actual = json.loads(fields[2])
        assert actual == scene, f"第 {step} 步场景不符，预期 {scene}，实际 {actual}"
        assert re.fullmatch("[0-9a-f]{16}", fields[4]), (scene, step, fields[4])
        hashes.append(fields[4])
    assert hashes[-1] == final, (scene, hashes[-1], final)
    return hashes


def verify(binaries, project, out, indices):
    before = snapshot(project)

    def run(name, *args):
        exe = binaries / (name + (".exe" if os.name == "nt" else ""))
        proc = subprocess.run([exe, *args], capture_output=True, text=True,
                              encoding="utf-8", timeout=90)
        assert proc.returncode == 0, (args, proc.stdout, proc.stderr)
        return proc.stdout.strip()

    traces = out.with_name(out.name + "-replay")
    traces.mkdir(parents=True)
    recording = traces / "input.txt"
    recording.write_text("frames 60\n", encoding="utf-8")

    def play(path, label, scene=None):
        args = ["--scene", scene] if scene else []
        target = traces / (label + "-" + (Path(scene).stem if scene else "default"))
        response = run("xgc-player", path, "60", *args, "--replay", recording, target)
        match = re.search(r"frames=60 .*hash=([0-9a-f]+)", response)
        assert match, response
        return trace_hashes(target / "trace.txt", scene or ENTRY, match[1])

    check = run("xgc", "check", project)
    assert "scenes=4 " in check and "problems=0" in check, check
    run("xgc", "pack", project, out)
    content = json.loads((out / "cook.json").read_bytes())["content"]
    catalog = content["scene_catalog"]
    assert catalog["entry_scene"] == ENTRY
    assert catalog["build_order"] == indices, catalog
    assert {f["scene"] for f in catalog["files"]} == {ENTRY, VALLEY, PORT, END}
    results = []
    for label, path in [("source", project), ("packed", out)]:
        baseline = play(path, label)
        hashes = {name: play(path, label, name) for name in (ENTRY, VALLEY, PORT, END)}
        assert hashes[ENTRY] == baseline and baseline[-1] != hashes[END][-1]
        results.append(hashes)
    assert results[0] == results[1] and snapshot(project) == before
    final = {name: frames[-1] for name, frames in results[0].items()}
    print(project.name, "入口", ENTRY, "顺序", indices, "入包", len(final), final)
    return final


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
