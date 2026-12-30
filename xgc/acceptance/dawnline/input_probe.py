"""用独立副本对照播放器无头与窗口入口的六步输入、画面和 HUD。"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess

from route import PROJECT, require


def compare(description, script, recording, token, message, mapping=None):
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("player", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--window", action="store_true")
    args = parser.parse_args()
    player = args.player.resolve(strict=True)
    out = args.out.resolve()
    require(not out.is_relative_to(PROJECT.resolve()), "验收输出不能在示例工程内")
    out.mkdir(parents=True)
    project = out / "Dawnline"
    shutil.copytree(PROJECT, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / "Scripts/Courier.lua").write_text(script, encoding="utf8")
    if mapping is not None:
        (project / "input.ron").write_text(mapping, encoding="utf8")
    events = out / (token.lower() + ".txt")
    events.write_text(recording, encoding="utf8")
    for role in (["headless", "window"] if args.window else ["headless"]):
        home = out / (role + "-data")
        home.mkdir()
        env = dict(os.environ, HOME=str(home), LOCALAPPDATA=str(home), APPDATA=str(home),
                   XDG_DATA_HOME=str(home))
        steps = ["6"] if role == "headless" else []
        command = [player, project, *steps, "--replay", events, out / role, "--capture", "1,3,6"]
        result = subprocess.run(command, env=env, cwd=home, capture_output=True,
                                encoding="utf8", timeout=120)
        log = result.stdout + result.stderr
        (out / (role + ".log")).write_text(log, encoding="utf8")
        require(result.returncode == 0 and f"[lua] {token} OK" in log and
                "assertion failed" not in log, log[-1500:])
        print(role, message)
    if args.window:
        names = ["trace.txt"]
        for frame in (1, 3, 6):
            names.extend([f"frame-{frame}.png", f"frame-{frame}.hud.txt"])
        for name in names:
            require((out / "headless" / name).read_bytes() ==
                    (out / "window" / name).read_bytes(), f"来源不同 {name}")
        print("无头与实窗的轨迹、画面和 HUD 一致")
