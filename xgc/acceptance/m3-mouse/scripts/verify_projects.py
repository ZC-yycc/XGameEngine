"""对三档编辑器生成的双场景工程做只读体检，并在新目录核对原生与烘焙选关。"""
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


def verify(binaries, root, package):
    def run(name, *args):
        exe = binaries / (name + (".exe" if os.name == "nt" else ""))
        return subprocess.run([exe, *args], capture_output=True, text=True, encoding="utf-8",
                              timeout=90, check=True).stdout.strip()

    def play(folder, *args):
        result = run("xgc-player", folder, "60", *args)
        match = re.search(r"frames=60 entities=1 scripts=0 hash=([0-9a-f]+)", result)
        assert match, result
        return match[1]

    before = snapshot(root)
    check = run("xgc", "check", root)
    assert "scenes=2 entities=2" in check and "problems=0" in check and "check: OK" in check, check
    loaded = run("xgc-editor", root, "--headless")
    assert loaded.replace("\\", "/").endswith(FIRST), loaded
    run("xgc", "pack", root, package)
    manifest = json.loads((package / "cook.json").read_bytes())
    controls = manifest["runtime"].get("input")
    assert controls == "input.ron", f"{root.name} 未随包登记基础键位"
    assert (package / controls).read_bytes() == (root / controls).read_bytes()
    content = manifest["content"]
    catalog = content["scene_catalog"]
    assert content["next_entity_id"] == 3, content
    assert catalog["entry_scene"] == FIRST and catalog["build_order"] == [END, FIRST], catalog
    assert {f["scene"] for f in catalog["files"]} == {FIRST, END}
    hashes = []
    for folder in [root, package]:
        entry = play(folder)
        assert play(folder, "--scene", FIRST) == entry
        other = play(folder, "--scene", END)
        assert other != entry
        hashes.append((entry, other))
    assert hashes[0] == hashes[1] and snapshot(root) == before
    return {"project": root.name, "entry": hashes[0][0], "other": hashes[0][1],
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
