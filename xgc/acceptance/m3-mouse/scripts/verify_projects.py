"""对编辑器生成的双场景工程做只读体检，并在新目录核对原生与烘焙选关。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import time

FIRST = "scenes/跳台关.json"
END = "scenes/通关 画面.json"


def snapshot(root):
    return {p.relative_to(root): (p.stat().st_mtime_ns, hashlib.sha256(p.read_bytes()).digest())
            for p in root.rglob("*") if p.is_file()}


def trace_hashes(trace, scene, final):
    # 不同场景可能包含相同的世界。必须核对每一步实际选中的名称，不能从哈希推断身份。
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


def run_binary(binaries, name, *args):
    exe = binaries / (name + (".exe" if os.name == "nt" else ""))
    proc = subprocess.run([exe, *args], capture_output=True, text=True, encoding="utf-8", timeout=90)
    assert proc.returncode == 0, (args, proc.stdout, proc.stderr)
    return proc.stdout.strip()


def replay_scenes(binaries, source, package, entry, scenes, summary):
    traces = package.with_name(package.name + "-replay")
    traces.mkdir(parents=True)
    recording = traces / "input.txt"
    recording.write_text("frames 60\n", encoding="utf-8")

    def play(path, label, scene=None):
        args = ["--scene", scene] if scene else []
        target = traces / (label + "-" + (Path(scene).stem if scene else "default"))
        response = run_binary(binaries, "xgc-player", path, "60", *args, "--replay", recording, target)
        match = re.search(summary + r" hash=([0-9a-f]{16})\b", response)
        assert match, response
        return trace_hashes(target / "trace.txt", scene or entry, match[1])

    original = {}
    for label, path in [("source", source), ("packed", package)]:
        baseline = play(path, label)
        for scene in scenes:
            frames = play(path, label, scene)
            if scene == entry:
                assert frames == baseline, (path, scene, "默认入口与显式选关不一致")
            if label == "source":
                original[scene] = frames
            else:
                for step, (a, b) in enumerate(zip(original[scene], frames, strict=True), 1):
                    assert a == b, (scene, step, a, b)
    return {scene: frames[-1] for scene, frames in original.items()}


def verify(binaries, root, package):
    before = snapshot(root)
    check = run_binary(binaries, "xgc", "check", root)
    assert "scenes=2 entities=2" in check and "problems=0" in check and "check: OK" in check, check
    loaded = run_binary(binaries, "xgc-editor", root, "--headless")
    assert loaded.replace("\\", "/").endswith(FIRST), loaded
    run_binary(binaries, "xgc", "pack", root, package)
    manifest = json.loads((package / "cook.json").read_bytes())
    controls = manifest["runtime"].get("input")
    assert controls == "input.ron", f"{root.name} 未随包登记基础键位"
    assert (package / controls).read_bytes() == (root / controls).read_bytes()
    content = manifest["content"]
    catalog = content["scene_catalog"]
    assert content["next_entity_id"] == 3, content
    assert catalog["entry_scene"] == FIRST and catalog["build_order"] == [END, FIRST], catalog
    assert {f["scene"] for f in catalog["files"]} == {FIRST, END}
    hashes = replay_scenes(binaries, root, package, FIRST, (FIRST, END), "frames=60 entities=1 scripts=0")
    assert hashes[FIRST] != hashes[END] and snapshot(root) == before
    return {"project": root.name, "entry": hashes[FIRST], "other": hashes[END],
            "input_sha256": before[Path(controls)][1].hex(), "check": check}


def reopen_windows(editor, project, folder):
    from verify_close import C, U, test_window

    # 两个独立进程共用测试用配置。原始工程保持只读。
    root = folder / "XGame"
    shutil.copytree(project, root)
    recent = folder / "XGC/Editor/recent-projects.txt"
    old = (root / FIRST).read_bytes()
    scene = root / END
    before = scene.read_bytes()
    for use_recent in [False, True]:
        args = [] if use_recent else [root]
        with test_window(editor, folder, *args) as (proc, hwnd, check_window, post, click):
            if use_recent:
                click(114, 20)  # 工程
                click(1210, 421)  # 最近工程的第一行
            # 载入工程和下一次绘制完成后才更新标题。只等已投递的打开操作，不重试点击。
            title = C.create_unicode_buffer(2048)
            deadline = time.monotonic() + 10
            while True:
                check_window()
                U.GetWindowTextW(hwnd, title, len(title))
                if str(root) in title.value and "Standalone" in title.value:
                    break
                assert time.monotonic() < deadline, title.value
                time.sleep(0.1)
            if not use_recent:
                click(198, 20)  # 场景管理
                click(1075, 562)  # 设为入口
                click(1210, 468)  # 保存设置
                assert f'entry_scene: "{END}"' in (root / "project.xgc").read_text(encoding="utf-8")
            else:
                click(418, 54)  # Play
                click(265, 55)  # Entity
                click(42, 55)  # Save
                assert scene.read_bytes() == before
                click(631, 54)  # Stop
                click(265, 55)
                click(42, 55)
                assert len(json.loads(scene.read_bytes())["payload"]["entities"]) == 2
                assert (root / FIRST).read_bytes() == old
            post(0x10)  # WM_CLOSE
            assert proc.wait(timeout=10) == 0
        assert recent.read_text(encoding="utf-8").splitlines() == [str(root)]
    print("Windows 双进程切换入口、最近工程、Play 和停止后保存均通过。")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("projects", type=Path, help="XGC_CREATE_OUTPUT 指定的目录")
    parser.add_argument("out", type=Path, help="新的包输出目录")
    parser.add_argument("--windows", action="store_true", help="另用 Win32 窗口验证重开工程")
    parser.add_argument("--bin", type=Path, default=Path(__file__).resolve().parents[3] / "target/debug")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    results = [verify(args.bin.resolve(), args.projects.resolve() / f"跳台 试作 {width}",
                      args.out.resolve() / f"package-{width}") for width in (1280, 1440, 1920)]
    assert len({(item["entry"], item["other"]) for item in results}) == 1
    if args.windows:
        reopen_windows(args.bin.resolve() / "xgc-editor.exe", args.projects / results[0]["project"],
                       args.out.resolve() / "windows")
    text = json.dumps(results, indent=2, ensure_ascii=False)
    (args.out / "results.json").write_text(text + "\n", encoding="utf-8")
    print(text)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("请启用 Python 断言")
    main()
