"""核对三档工程，比较原生工程与独立包的输入回放、画面和跨进程存档。"""
import argparse
from io import BytesIO
import sys
import os
from pathlib import Path
import re
import subprocess

from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from game_package import read_game

from verify_projects import snapshot
from verify_native_play import COLUMN_NAMES, require


def check_trace(data, steps):
    rows = data.decode("utf-8").splitlines()
    require(len(rows) == steps + 1 and rows[0] == COLUMN_NAMES, "收集关轨迹表头或步数不符")
    hashes = set()
    for step, row in enumerate(rows[1:], 1):
        cols = row.split("\t")
        # 模板 82 个场景实体和四个临时界面实体，不切场，不播放音频。
        require(len(cols) == 8 and cols[:4] == [str(step), "0", '"scenes/Main.json"', "86"],
                f"第 {step} 步的序号、场景、代际或实体数不符")
        require(cols[5:7] == ["800", "0"] and all(
            re.fullmatch(r"[0-9a-f]{16}", value) for value in (cols[4], cols[7])),
            f"第 {step} 步缺少状态或音频记录")
        hashes.add(cols[4])
    require(len(hashes) > 1, "收集或重玩期间世界状态未改变")


def check_frame(data, count):
    # 默认 1280 × 720 游戏相机。向运动方向的侧面取样，避免飞船覆盖刚点亮的星心。
    try:
        with Image.open(BytesIO(data)) as frame:
            require(frame.format == "PNG" and frame.size == (1280, 720), "收集关截图格式或尺寸不符")
            frame.verify()
        with Image.open(BytesIO(data)) as frame:
            rgb = frame.convert("RGB")
            for index, point in enumerate(((376, 235), (889, 222), (876, 485)), 1):
                r, g, b = rgb.getpixel(point)
                expected = min(g, b) > r if index <= count else r > g > b
                require(expected, f"Star.{index} 的颜色 {(r, g, b)} 与进度 {count} 不符")
    except (OSError, SyntaxError) as error:
        raise ValueError("收集关截图损坏") from error


def check_slot(data, count):
    # 这里只核对当前模板写出的标志归属。完整读档与变换检查由 Rust 回归和后续进程负责。
    contents = data.decode("utf-8")
    entities = re.split(r"(?m)^[ \t]*id: (\d+),\r?$", contents)
    require('scene: "scenes/Main.json"' in entities[0] and len(entities) == 1 + 2 * 86,
            "收集关存档场景或实体记录不全")
    flags = [(int(entity), value) for entity, body in zip(entities[1::2], entities[2::2])
             for value in re.findall(r'"lit": Bool\((true|false)\)', body)]
    expected = [(star, "true") for star in (3, 6, 9)[:count]]
    if count == 0:
        expected = [(star, "false") for star in (3, 6, 9)]
    require(flags == expected, f"收集标志不符，期望 {expected}，实际 {flags}")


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
        check_trace(trace, steps)
        evidence[name] = trace
        for frame, count in frames.items():
            prefix = f"frame-{frame}"
            hud = (result / (prefix + ".hud.txt")).read_text(encoding="utf-8")
            expected = (['"Button"\t"loc://again"', '"Label"\t"loc://won"'] if count == 3 else
                        ['"Label"\t"loc://move"', f'"Label"\t"loc://stars?n={count}&total=3"'])
            require(sorted(hud.splitlines()) == expected, (project, name, frame, hud))
            png = (result / (prefix + ".png")).read_bytes()
            check_frame(png, count)
            evidence[(name, frame)] = png
        slot = home / "XGC" / "Automation" / game_id / "Saves" / "collect.sav"
        data = slot.read_bytes()
        check_slot(data, saved)
        evidence[(name, "save")] = data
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
        require({"scenes=1", "entities=82", "scripts=1", "problems=0"} <= set(check.split()), check)
        require("check: OK" in check and "text.system_font" not in check, check)
        manifest = (root / "project.xgc").read_text(encoding="utf-8")
        ids.append(re.search(r'game_id: "([0-9a-f]{32})"', manifest)[1])
    require(len(set(ids)) == len(roots), ids)
    game = folder / "独立游戏"
    source = roots[0]
    run(home, kit / "xgc.exe", "export-game", source, game)
    install = snapshot(game)
    receipt = read_game(game, source.name)
    require(receipt["game_id"] == ids[0] and receipt["entry"] == "scenes/Main.json", receipt)
    verify = run(home, game / (source.name + ".exe"), "--verify")
    require("verified " + receipt["package"] in verify, verify)
    package = game / (source.name + ".xgpak")
    with package.open("rb") as stream:
        for path in ("input.ron", "locales.ron", "Scripts/Collect.lua"):
            offset, size = receipt["files"][path]
            stream.seek(offset)
            require(stream.read(size) == (source / path).read_bytes(), path)
    player = kit / "xgc-player.exe"
    original = replay(player, source, folder / "source", ids[0])
    cooked = replay(player, package, folder / "package", ids[0])
    for key, data in original.items():
        require(data == cooked[key], f"原生工程与包的回放不同 {key}")
    require(install == snapshot(game), "游戏安装目录被改写")
    require(before == [snapshot(root) for root in roots], "验收改写了工程")
    print("收集关通过，4 段轨迹、10 张截图、4 份存档逐字节一致，工程和游戏文件均未改写。")


if __name__ == "__main__":
    main()
