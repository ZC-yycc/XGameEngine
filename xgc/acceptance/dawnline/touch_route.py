"""在 Dawnline 副本中对照固定步、独立窗口的双指输入和 HUD。"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess

from route import PROJECT, require

EVENTS = """frames 6
viewport 1280 720
1 touch 7 down 120 100 500
1 touch 21 down 360 180 1000
2 touch 21 move 420 190 400
3 touch 7 up 180 160 0
4 touch 21 cancel 420 190 0
5 touch 7 down 630 300 600
5 touch 7 up 630 300 0
"""

SCRIPT = """
local frame = 0
function update(ctx)
    frame = frame + 1
    local a, b = touch(ctx,7), touch(ctx,21)
    local ids = touch_ids(ctx)
    if frame == 1 then
        assert(touch_count(ctx) == 2 and #ids == 2 and ids[1] == 7 and ids[2] == 21)
        assert(a.phase == "started" and a.force == 0.5 and b.force == 1)
        assert(mouse_pressed(ctx,"left") and mouse_pos(ctx).x == 120)
    elseif frame == 2 then
        assert(touch_count(ctx) == 2 and a.phase == "stationary")
        assert(b.phase == "moved" and b.x == 420 and b.y == 190)
        assert(mouse_down(ctx,"left") and not mouse_pressed(ctx,"left"))
        assert(mouse_pos(ctx).x == 120)
    elseif frame == 3 then
        assert(touch_count(ctx) == 1 and a.phase == "ended")
        assert(b and not mouse_down(ctx,"left") and mouse_pos(ctx).x == 180)
    elseif frame == 4 then
        assert(touch_count(ctx) == 0 and a == nil and b.phase == "cancelled")
    elseif frame == 5 then
        assert(a.phase == "ended" and not b and mouse_pressed(ctx,"left"))
        assert(not mouse_down(ctx,"left") and mouse_pos(ctx).x == 630)
    elseif frame == 6 then
        assert(#ids == 0 and touch_count(ctx) == 0 and not mouse_pressed(ctx,"left"))
        log(ctx,"TOUCH OK")
    end
end
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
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
    (project / "Scripts/Courier.lua").write_text(SCRIPT, encoding="utf8")
    events = out / "touch.txt"
    events.write_text(EVENTS, encoding="utf8")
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
        require(result.returncode == 0 and "[lua] TOUCH OK" in log and
                "assertion failed" not in log, log[-1500:])
        print(role, "六步双指、压力、取消、短按与主指针通过")
    if args.window:
        names = ["trace.txt"]
        for frame in (1, 3, 6):
            names.extend([f"frame-{frame}.png", f"frame-{frame}.hud.txt"])
        for name in names:
            require((out / "headless" / name).read_bytes() ==
                    (out / "window" / name).read_bytes(), f"来源不同 {name}")
        print("无头与实窗的轨迹、画面和 HUD 一致")


if __name__ == "__main__":
    main()
