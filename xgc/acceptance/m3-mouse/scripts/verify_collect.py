"""检查三档面板生成的收集关，并对比源码与独立包的跨进程续玩。"""
import argparse
import sys
import os
from pathlib import Path
import re
import subprocess

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from game_package import read_game

from verify_projects import snapshot


def run(home, exe, *args):
    home.mkdir(exist_ok=True, parents=True)
    env = dict(os.environ, LOCALAPPDATA=str(home), APPDATA=str(home), XDG_DATA_HOME=str(home))
    result = subprocess.run([exe, *args], cwd=home, env=env, timeout=120,
                            text=True, encoding="utf-8", capture_output=True)
    if result.returncode:
        raise RuntimeError(f"{exe.name} 退出码 {result.returncode}\n{result.stdout}\n{result.stderr}")
    return result.stdout.strip()


def replay(player, project, folder, game_id):
    evidence = {}

    def play(profile, name, steps, keys, frames, saved):
        home = folder / profile
        path = folder / (name + ".txt")
        path.write_text(f"frames {steps}\n" + keys + "\n", encoding="utf-8")
        result = folder / name
        run(home, player, project, str(steps), "--replay", path, result,
            "--capture", ",".join(str(frame) for frame in frames))
        trace = (result / "trace.txt").read_bytes()
        assert len(trace.splitlines()) == steps + 1, name
        evidence[name] = trace
        for frame, count in frames.items():
            prefix = f"frame-{frame}"
            hud = (result / (prefix + ".hud.txt")).read_text(encoding="utf-8")
            expected = (['"Button"\t"loc://again"', '"Label"\t"loc://won"'] if count == 3 else
                        ['"Label"\t"loc://move"', f'"Label"\t"loc://stars?n={count}&total=3"'])
            assert sorted(hud.splitlines()) == expected, (project, name, frame, hud)
            png = (result / (prefix + ".png")).read_bytes()
            assert png.startswith(b"\x89PNG\r\n\x1a\n"), prefix
            evidence[(name, frame)] = png
        slot = home / "XGC" / "Automation" / game_id / "Saves" / "collect.sav"
        contents = slot.read_text(encoding="utf-8")
        assert contents.count('"lit": Bool(true)') == saved, (name, slot)
        print(f"{folder.name}/{name}  帧数 {steps}  进度 {list(frames.values())}  存档 {saved}/3")

    folder.mkdir()
    first = "10 W down\n58 W up"
    play("new", "full", 235, first + "\n62 D down\n158 D up\n162 S down\n210 S up",
         {1: 0, 60: 1, 159: 2, 215: 3}, 3)
    # 存档发生在进入收集半径的第一帧。重启后继续上移七帧才到目标中心。
    play("resume", "first", 65, first, {60: 1}, 1)
    play("resume", "finish", 190, "10 W down\n17 W up\n20 D down\n116 D up\n120 S down\n168 S up",
         {5: 1, 118: 2, 175: 3}, 3)
    play("resume", "again", 30, "12 E down\n14 E up", {5: 3, 23: 0}, 0)
    return evidence


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("projects", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, required=True)
    args = parser.parse_args()
    folder, kit = args.out.resolve(), args.bin.resolve()
    roots = [args.projects.resolve() / f"拾光 {width}" for width in (1280, 1440, 1920)]
    if any(folder.is_relative_to(root) for root in roots):
        parser.error("输出目录须位于工程之外")
    folder.mkdir(parents=True)
    home = folder / "tools"
    before = [snapshot(root) for root in roots]
    ids = []
    for root in roots:
        check = run(home, kit / "xgc.exe", "check", root)
        print(check)
        assert "scenes=1" in check and "scripts=1" in check and "problems=0" in check, check
        assert "check: OK" in check and "text.system_font" not in check, check
        manifest = (root / "project.xgc").read_text(encoding="utf-8")
        ids.append(re.search(r'game_id: "([0-9a-f]{32})"', manifest)[1])
    assert len(set(ids)) == len(roots), ids
    game = folder / "独立游戏"
    source = roots[0]
    run(home, kit / "xgc.exe", "export-game", source, game)
    install = snapshot(game)
    receipt = read_game(game, source.name)
    assert receipt["game_id"] == ids[0] and receipt["entry"] == "scenes/Main.json", receipt
    verify = run(home, game / (source.name + ".exe"), "--verify")
    assert "verified " + receipt["package"] in verify, verify
    package = game / (source.name + ".xgpak")
    with package.open("rb") as stream:
        for path in ("input.ron", "locales.ron", "Scripts/Collect.lua"):
            offset, size = receipt["files"][path]
            stream.seek(offset)
            assert stream.read(size) == (source / path).read_bytes(), path
    player = kit / "xgc-player.exe"
    original = replay(player, source, folder / "source", ids[0])
    cooked = replay(player, package, folder / "package", ids[0])
    for key, data in original.items():
        assert data == cooked[key], f"源码与包的回放不同 {key}"
    assert install == snapshot(game), "游戏安装目录被改写"
    assert before == [snapshot(root) for root in roots], "验收改写了工程"
    print("收集关通过，4 段轨迹、10 张截图逐字节一致，工程和游戏文件均未改写。")


if __name__ == "__main__":
    main()
