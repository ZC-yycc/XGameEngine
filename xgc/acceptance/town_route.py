"""检查原生项目和搬迁的独立包，分离湿润函数、法线贴图与级联阴影的画面贡献。"""
import argparse
import json
from pathlib import Path
import shutil

from PIL import Image, ImageChops
from cell_route import digest, read_game, run

STEPS = (1, *range(25, 42), 80, 209, 273, 481, 561, 769, 897, 1105, 1249)


def changed(a, b):
    with Image.open(a) as image, Image.open(b) as other:
        if image.size != (1280, 720) or image.size != other.size:
            raise ValueError("回读尺寸变化")
        diff = ImageChops.difference(image.convert("RGB"), other.convert("RGB"))
        r, g, blue = diff.split()
        return image.width * image.height - ImageChops.lighter(ImageChops.lighter(r, g), blue).histogram()[0]


def capture(player, source, root, steps):
    root.mkdir()
    script = root / "script.txt"
    script.write_text(f"frames {steps[-1]}\n", encoding="utf8")
    frames = root / "frames"
    run(root / "profile", root / "run.log", player, source, str(steps[-1]), "--replay", script,
        frames, "--capture", ",".join(map(str, steps)))
    return dict(trace=digest(frames / "trace.txt"),
                gpu=(frames / "gpu.txt").read_text(encoding="utf8").splitlines(),
                png=[digest(frames / f"frame-{step}.png") for step in steps])


def verify(data):
    steps = data["steps"]
    if steps != list(STEPS) or len(data["native"]["png"]) != len(steps) or data["archive"] != data["native"]:
        raise ValueError("独立包与工程逐帧对照失败")
    hashes = data["native"]["png"]
    if hashes[0] != hashes[-1] or hashes[steps.index(561)] != hashes[steps.index(1105)]:
        raise ValueError("重复视点不同")
    for name in ("identity", "normal", "shadow"):
        pixels = data[name]
        if len(pixels) != steps.index(80)+1 or not 0 < pixels[-1] <= 1280*720:
            raise ValueError("缺少画面对照")
        if name == "shadow":
            if min(pixels) <= 0:
                raise ValueError("阴影缺失")
        elif pixels[:2] != [0, 0] or min(pixels[2:]) <= 0:
            raise ValueError("湿铜效果应从第 26 步开始影响画面")


def check(tools, original, root):
    if root.is_relative_to(original) or root.is_relative_to(tools):
        raise ValueError("输出须在工程和工具包外")
    root.mkdir()
    player, cli = tools / "xgc-player.exe", tools / "xgc.exe"
    project = root / "Portico"
    shutil.copytree(original, project)
    run(root / "author", root / "export.log", cli, "export-game", project, root / "game")
    result = dict(steps=list(STEPS), native=capture(player, project, root / "native", STEPS))
    steps = STEPS[:STEPS.index(80)+1]
    for name in ("identity", "normal", "shadow"):
        source = root / f"test-{name}"
        shutil.copytree(project, source)
        if name == "identity":
            (source / "Shaders/Wet.wgsl").write_text(
                "fn xgc_surface(s: XgcSurface) -> XgcMaterial { return s.material; }\n", encoding="utf8")
        elif name == "normal":
            path = source / "Wet.mat"
            lines = path.read_text(encoding="utf8").splitlines()
            path.write_text("\n".join(line for line in lines if "normal:" not in line), encoding="utf8")
        else:
            path = source / "scenes/main.json"
            scene = json.loads(path.read_text(encoding="utf8"))
            scene["payload"]["environment"]["lights"][0]["casts_shadow"] = False
            path.write_text(json.dumps(scene), encoding="utf8")
        capture(player, source, root / name, steps)
        result[name] = [changed(root / "native/frames" / f"frame-{step}.png",
                                root / name / "frames" / f"frame-{step}.png") for step in steps]
        print(name, result[name], flush=True)
    project.rename(root / "offline")
    game = (root / "game").rename(root / "石廊 回访")
    packet, = game.glob("*.xgpak")
    launcher = packet.with_suffix(".exe")
    package = read_game(game, packet.stem)["package"]
    log = run(root / "author", root / "verify.log", launcher, "--verify")
    if not any(line.startswith(f"verified {package} ") for line in log.splitlines()):
        raise ValueError("独立程序验包失败")
    result["files"] = {f.name: digest(f) for f in (cli, player, launcher, packet)}
    result["archive"] = capture(player, packet, root / "archive", STEPS)
    verify(result)
    (root / "evidence.json").write_text(json.dumps(result, indent=2)+"\n", encoding="utf8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ("tools", "project", "output"):
        parser.add_argument(field, type=Path)
    args = parser.parse_args()
    check(args.tools.resolve(), args.project.resolve(), args.output.resolve())
