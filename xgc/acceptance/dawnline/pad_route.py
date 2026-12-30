"""用项目副本和两个独立的自动化账户对照键盘、手柄与 HUD。"""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess

from route import CASES, CAPTURES, PROJECT, require


def run(player, out, project, name, lines, steps, gpu):
    home = out / (name + "-data")
    home.mkdir()
    env = dict(os.environ, HOME=str(home), LOCALAPPDATA=str(home), APPDATA=str(home),
               XDG_DATA_HOME=str(home))
    recording = out / (name + ".txt")
    recording.write_text(f"frames {steps}\n" + "\n".join(lines) + "\n", encoding="utf8")
    capture = ["--capture", ",".join(map(str, CAPTURES["full"]))] if gpu else []
    result = subprocess.run([player, project, str(steps), "--replay", recording, out / name, *capture],
                            env=env, cwd=home, capture_output=True, encoding="utf8", timeout=120)
    log = result.stdout + result.stderr
    (out / (name + ".log")).write_text(log, encoding="utf8")
    require(result.returncode == 0, log[-1200:])
    return log


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("player", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--gpu", action="store_true")
    args = cli.parse_args()
    player = args.player.resolve(strict=True)
    out = args.out.resolve()
    require(not out.is_relative_to(PROJECT.resolve()), "输出目录不能在示例工程内")
    out.mkdir(parents=True)
    project = out / "Dawnline"
    shutil.copytree(PROJECT, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    controls = project / "input.ron"
    original = controls.read_text(encoding="utf8")
    mapping = original.replace("Key(Space)", "Key(Space), Pad(South)").replace(
        "Key(KeyD)", "Key(KeyD), Analog(LeftX)")
    require("Pad(South)" in mapping and "Analog(LeftX)" in mapping, "示例工程输入已改变")
    controls.write_text(mapping, encoding="utf8")

    _, steps, keys, events, _, _ = next(case for case in CASES if case[0] == "full")
    keyboard = [f"{i} {key} {edge}" for i, key, edge in keys]
    pad = ["1 pad connect"]
    for i, key, edge in keys:
        if key == "D":
            pad.append(f"{i} axis LeftX {32767 if edge == 'down' else 0}")
        else:
            require(key == "Space", f"未覆盖的路线按键 {key}")
            pad.append(f"{i} pad South {edge}")
    pad.append(f"{steps} pad disconnect")
    for name, lines in (("keyboard", keyboard), ("pad", pad)):
        log = run(player, out, project, name, lines, steps, args.gpu)
        actual = re.findall(r"^\[lua\] DAWN (.*)$", log, re.M)
        require(actual == events, f"{name} 关卡进度不同 {actual}")
    files = ["trace.txt"]
    if args.gpu:
        for n in CAPTURES["full"]:
            files.extend([f"frame-{n}.png", f"frame-{n}.hud.txt"])
    for file in files:
        expected = (out / "keyboard" / file).read_bytes()
        require(expected == (out / "pad" / file).read_bytes(), f"手柄结果不同 {file}")
    require(len((out / "pad/trace.txt").read_text(encoding="utf8").splitlines()) == steps+1,
            "轨迹不完整")
    print(f"{steps} 步两条路线一致，{events}，核对 {files}")

    # 只修改第二份临时工程。脚本断言失败时不应再产生最后一步的标记。
    probe = out / "ProbeProject"
    shutil.copytree(project, probe)
    (probe / "Scripts/Courier.lua").write_text("""
local step = 0
function update(ctx)
    step = step + 1
    if step == 1 then
        assert(pad_connected(ctx) and not pad_button_down(ctx,"a"))
        assert(pad_axis(ctx,"lx")==0 and axis(ctx,"MoveX")==0)
    elseif step == 2 then
        assert(action_pressed(ctx,"Jump") and action_released(ctx,"Jump"))
        assert(not action_down(ctx,"Jump") and not pad_button_down(ctx,"a"))
        local x = pad_axis(ctx,"left_x")
        assert(x > 0.48 and x < 0.50 and x == axis(ctx,"MoveX"))
    elseif step == 3 then
        assert(action_pressed(ctx,"Jump") and pad_button_down(ctx,"south"))
        assert(action_down(ctx,"Jump") and not action_released(ctx,"Jump"))
    elseif step == 4 then
        assert(not pad_connected(ctx) and action_released(ctx,"Jump"))
        assert(not action_down(ctx,"Jump") and axis(ctx,"MoveX")==0)
    elseif step == 5 then
        assert(not action_released(ctx,"Jump") and not action_pressed(ctx,"Jump"))
        log(ctx,"PAD OK")
    end
end
""", encoding="utf8")
    lines = ["1 pad connect", "1 axis LeftX 5000", "2 axis LeftX 20000", "2 pad South down",
             "2 pad South up", "3 pad South down", "4 pad disconnect"]
    log = run(player, out, probe, "probe", lines, 5, False)
    require("[lua] PAD OK" in log and "assertion failed" not in log, log)
    print("Lua 设备状态、短按、模拟轴和断开释放通过")

    # 用摇杆和按键同时进入游戏内菜单。恢复时上一个上下文的持续输入必须无效。
    (probe / "Scripts/Courier.lua").write_text("""
local step = 0
local function clear(ctx)
    assert(axis(ctx,"MoveX")==0 and not action_down(ctx,"Jump"))
    assert(not action_pressed(ctx,"Jump") and not pad_button_down(ctx,"a"))
end
function update(ctx)
    step = step + 1
    if step == 1 then
        assert(axis(ctx,"MoveX")==1 and action_pressed(ctx,"Jump"))
        set_game_paused(ctx,true)
    elseif step == 5 then
        clear(ctx)
    elseif step == 6 then
        assert(axis(ctx,"MoveX")==-1 and not action_down(ctx,"Jump"))
        log(ctx,"MENU OK")
    end
end
function paused_update(ctx)
    step = step + 1
    if step < 4 then
        clear(ctx)
    else
        assert(step==4 and action_pressed(ctx,"Jump"))
        set_game_paused(ctx,false)
    end
end
""", encoding="utf8")
    lines = ["1 pad connect", "1 axis LeftX 32767", "1 pad South down",
             "2 axis LeftX 30000", "3 axis LeftX 0", "3 pad South up",
             "4 pad South down", "5 axis LeftX 32767", "6 axis LeftX 0",
             "6 pad South up", "6 axis LeftX -32768"]
    log = run(player, out, probe, "menu", lines, 6, False)
    require("[lua] MENU OK" in log and "assertion failed" not in log, log)
    print("游戏内暂停和恢复未继承上一阶段的手柄输入")


if __name__ == "__main__":
    main()
