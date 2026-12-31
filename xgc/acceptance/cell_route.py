"""真实导出后移走工程与目录包，对照三个入口跨界、读档、重启的轨迹和 GPU 回读。"""
import argparse
import csv
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

from PIL import Image, ImageChops

from game_package import read_game


def run(home, log, *cmd):
    home.mkdir(exist_ok=True)
    env = dict(os.environ, LOCALAPPDATA=str(home), APPDATA=str(home))
    result = subprocess.run(cmd, cwd=home, env=env, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, timeout=120)
    log.write_bytes(result.stdout)
    text = result.stdout.decode("utf8", errors="replace")
    if result.returncode:
        raise RuntimeError(f"{log}\n{text[-2000:]}")
    return text


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def replay(player, asset, root):
    root.mkdir()
    home = root / "profile"
    result = {}
    for name, expected in [("travel", [9, 9, 13, 13, 13, 9, 13, 9]), ("reload", [13, 9])]:
        count = len(expected)
        script, out = root / f"{name}.txt", root / name
        script.write_text(f"frames {count}\n", encoding="utf8")
        capture = ",".join(str(i) for i in range(1, count + 1))
        log = run(home, root / f"{name}.log", player, asset, str(count),
                  "--replay", script, out, "--capture", capture)
        if "已读档 'ride'" not in log:
            raise ValueError(f"{asset} {name} 未恢复进度")
        with (out / "trace.txt").open(encoding="utf8") as f:
            rows = list(csv.DictReader(f, delimiter="\t"))
        if [int(row["entities"]) for row in rows] != expected:
            raise ValueError(f"{asset} {name} 驻留数量错误")
        slot, = home.glob("XGC/Automation/*/Saves/ride.sav")
        if not re.search(r"origin:\s*\(\s*x:\s*2,\s*z:\s*0", slot.read_text(encoding="utf8")):
            raise ValueError("存档没有记录第二区原点")
        images = [digest(out / f"frame-{i}.png") for i in range(1, count + 1)]
        result[name] = dict(trace=digest(out / "trace.txt"), save=digest(slot), frames=images,
                            gpu=(out / "gpu.txt").read_text(encoding="utf8").splitlines())
    trip, restart = result["travel"], result["reload"]
    if trip["save"] != restart["save"] or len(set(trip["frames"][::2])) < 3:
        raise ValueError("读档改写了原件或沿途画面无变化")
    return result


def verify_restored(report):
    trip = report["travel"]["frames"]
    restart = report["reload"]["frames"]
    if trip[4] != trip[6] or trip[4] != restart[0]:
        raise ValueError("读档首帧与保存帧不同")
    if trip[0] != trip[7] or trip[0] != restart[1]:
        raise ValueError("返回起点时画面不同")


def controls(player, project, out):
    results = {}
    for name in ("identity", "unshadowed"):
        root = out / name
        root.mkdir()
        source = root / "Ridge"
        shutil.copytree(project, source)
        if name == "identity":
            (source / "Shaders/Wet.wgsl").write_text(
                "fn xgc_surface(s: XgcSurface) -> XgcMaterial { return s.material; }\n", encoding="utf8")
        else:
            path = source / "scenes/main.json"
            scene = json.loads(path.read_text(encoding="utf8"))
            scene["payload"]["environment"]["lights"][0]["casts_shadow"] = False
            path.write_text(json.dumps(scene), encoding="utf8")
        script = root / "control.txt"
        script.write_text("frames 5\n", encoding="utf8")
        run(root / "profile", root / "control.log", player, source, "5", "--replay", script,
            root / "frames", "--capture", "1,2,3,4,5")
        changes = []
        for i in [1, 3, 5]:
            filename = f"frame-{i}.png"
            with Image.open(out / "native/travel" / filename) as a, Image.open(root / "frames" / filename) as b:
                diff = ImageChops.difference(a.convert("RGB"), b.convert("RGB"))
                bands = diff.split()
                changed = ImageChops.lighter(ImageChops.lighter(*bands[:2]), bands[2])
                changes.append(a.width * a.height - changed.histogram()[0])
        if not changes[2] or (name == "identity" and changes[:2] != [0, 0]):
            raise ValueError(f"{name} 未得到预期像素变化 {changes}")
        results[name] = changes
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bin", type=Path)
    parser.add_argument("project", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    tools, original, out = args.bin.resolve(), args.project.resolve(), args.out.resolve()
    if out.is_relative_to(original) or out.is_relative_to(tools):
        raise ValueError("输出须在工程和工具包外")
    out.mkdir(parents=True)
    cli, player = tools / "xgc.exe", tools / "xgc-player.exe"
    project, cooked, home = out / "Ridge", out / "cooked", out / "author"
    shutil.copytree(original, project)
    run(home, out / "pack.log", cli, "pack", project, cooked)
    run(home, out / "export.log", cli, "export-game", project, out / "export")
    native = replay(player, project, out / "native")
    verify_restored(native)
    changes = controls(player, project, out)
    project.rename(out / "offline")
    directory = replay(player, cooked, out / "directory")
    cooked.rename(out / "unmounted")
    game = (out / "export").rename(out / "搬迁 客户端")
    packet, = game.glob("*.xgpak")
    launcher = packet.with_suffix(".exe")
    package = read_game(game, packet.stem)["package"]
    check = run(home, out / "verify.log", launcher, "--verify")
    if not any(line.startswith(f"verified {package} ") for line in check.splitlines()):
        raise ValueError("独立程序没有确认单文件包")
    (game / "Cells").mkdir()
    (game / "Cells/2.json").write_bytes(b"decoy")
    archive = replay(player, packet, out / "archive")
    if native != directory or native != archive:
        raise ValueError("轨迹、GPU、存档或截图不一致")
    results = dict(changed_pixels=changes, verified=package, files={p.name: digest(p) for p in [cli, player, launcher, packet]},
                   **native)
    (out / "evidence.json").write_text(json.dumps(results, indent=2) + "\n", encoding="utf8")
    print("三个入口的 8 步穿越和 2 步重启逐帧一致", native["travel"]["gpu"])


if __name__ == "__main__":
    main()
