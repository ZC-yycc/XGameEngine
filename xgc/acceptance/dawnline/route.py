"""从仓库工程导出《破晓航线》，逐步对照源码与搬迁后发行包的游玩轨迹。"""
import argparse
import sys
import csv
import hashlib
import itertools
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from game_package import read_game

PROJECT = Path(__file__).resolve().parents[3] / "projects/Dawnline"
RIDGE = "scenes/Ridge.json"
SUMMIT = "scenes/Summit.json"


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def verify_font(export, notices):
    fonts = PROJECT.parents[1] / "xgc/crates/xgc-render/fonts"
    data = (fonts / "XGCUIFallback.otf").read_bytes()
    copies = (export / "Dawnline.exe").read_bytes().count(data)
    require(copies == 1, f"启动程序应内嵌一份回退字库，实际 {copies} 份")
    notice = (fonts / "OFL.txt").read_text(encoding="utf8")
    notices = notices.replace("\r\n", "\n")
    require("XGC UI Fallback" in notice and "SIL OPEN FONT LICENSE Version 1.1" in notice
            and notice in notices, "玩家包缺少回退字体的来源、版权或完整许可")


def files(root, *, project=False):
    result = {}
    # 验收时目录不可读也应报错。显式枚举，避免 glob 将扫描错误视为空目录。
    pending = [root]
    while pending:
        path = pending.pop()
        name = path.relative_to(root)
        info = path.lstat()
        reparse = getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
        require(not stat.S_ISLNK(info.st_mode) and not reparse, f"目录中不应有链接：{name}")
        if stat.S_ISDIR(info.st_mode):
            pending.extend(path.iterdir())
            continue
        if project and name == Path(".xgc-project.lock"):
            continue
        require(stat.S_ISREG(info.st_mode), f"不是普通文件：{name}")
        result[name] = hashlib.sha256(path.read_bytes()).hexdigest()
    return result


def unpack_trial(export, install, out):
    """先验原件、压缩包和落地副本，再允许启动。所有回放通过后才交接。"""
    pending = out / "待验"
    pending.mkdir()
    packet = pending / "Dawnline-Windows.zip"
    paths = sorted(install)
    names = [f"Dawnline-Windows/{path.as_posix()}" for path in paths]
    with zipfile.ZipFile(packet, "x") as archive:
        for path, name in zip(paths, names):
            data = (export / path).read_bytes()
            require(hashlib.sha256(data).hexdigest() == install[path], f"导出后文件变化：{path}")
            # 只打包已核对的相对路径。使用固定时间，避免临时文件时间戳改变摘要。
            archive.writestr(zipfile.ZipInfo(name), data, zipfile.ZIP_DEFLATED)
    digest = hashlib.sha256(packet.read_bytes()).hexdigest()
    extracted = out / "解压"
    extracted.mkdir()
    with zipfile.ZipFile(packet) as archive:
        require(archive.namelist() == names, "压缩包文件清单有差异")
        archive.extractall(extracted)
    game = (extracted / "Dawnline-Windows").rename(out / "搬迁 客户端")
    actual = files(game)
    for name in sorted(set(install) | set(actual)):
        require(actual.get(name) == install.get(name), f"启动前安装文件有差异：{name}")
    return game, packet, digest


def jumps(count, timing=None):
    events = [(16, "D", "down"), (16 + count * 60, "D", "up")]
    for i in range(count):
        t = 20 + 60 * i + (timing.get(i + 1, 0) if timing else 0)
        events.extend([(t, "Space", "down"), (t + 2, "Space", "up")])
    return sorted(events)


WALK = [(12, "D", "down"), (45, "D", "up")]
# 每行启动新进程。坏档和两种整关节奏各用独立的数据目录。
# 名称、步数、输入、预期事件、落盘进度、依次进入的场景。
CASES = [
    ("walk", 185, WALK, ["start 0", "route.fell 0"], None, [RIDGE]),
    ("first", 162, jumps(2), ["start 0", "lamp 1"], 1, [RIDGE]),
    ("fall", 185, WALK, ["route.resume 1", "route.fell 1"], 1, [RIDGE]),
    ("rescue", 90, [(22, "R", "down"), (24, "R", "up")],
     ["route.resume 1", "route.reset 1"], 1, [RIDGE]),
    ("second", 225, jumps(3), ["route.resume 1", "lamp 2"], 2, [RIDGE]),
    ("finish", 225, jumps(3), ["route.resume 2", "lamp 3", "crossing 3", "summit"],
     3, [RIDGE, SUMMIT]),
    ("completed", 45, [], ["crossing 3", "summit"], 3, [RIDGE, SUMMIT]),
    ("again", 70, [(25, "E", "down"), (28, "E", "up")],
     ["crossing 3", "summit", "restart 0"], 0, [RIDGE, SUMMIT, RIDGE]),
    ("zero", 50, [], ["route.resume 0"], 0, [RIDGE]),
    ("damaged", 45, [], ["unreadable"], None, [RIDGE]),
    ("full", 555, jumps(8), ["start 0", "lamp 1", "lamp 2", "lamp 3", "crossing 3", "summit"],
     3, [RIDGE, SUMMIT]),
    # 下坡时滞空更久。两次下坡都晚 6 步起跳，随后提前 6 步按下并在落地前松开。
    ("rhythm", 555, jumps(8, {3: 6, 4: -6, 6: 6, 7: -6}),
     ["start 0", "lamp 1", "lamp 2", "lamp 3", "crossing 3", "summit"], 3, [RIDGE, SUMMIT]),
]
CAPTURES = {"full": (1, 135, 507), "damaged": (20,)}


def execute(home, log, *cmd):
    home.mkdir(exist_ok=True)
    env = dict(os.environ, LOCALAPPDATA=str(home), APPDATA=str(home))
    result = subprocess.run(cmd, env=env, cwd=home, capture_output=True, encoding="utf8", timeout=120)
    text = result.stdout + "\n" + result.stderr
    log.write_text(text, encoding="utf8")
    require(result.returncode == 0, f"{log} 执行失败\n{text[-1200:]}")
    return text


def replay(player, source, work, game_id, gpu):
    work.mkdir()
    reports = {}
    for name, steps, keys, expected, leg, scenes in CASES:
        home = work / (f"fresh-{name}" if name in ("full", "rhythm", "damaged") else "continuation")
        slot = home / "XGC/Automation" / game_id / "Saves/ridge.sav"
        if name == "damaged":
            slot.parent.mkdir(parents=True)
            slot.write_bytes(b"(format_version: 3,")
        before = slot.read_bytes() if slot.exists() else None
        script, result = work / (name + ".txt"), work / name
        script.write_text(f"frames {steps}\n" + "".join("%s %s %s\n" % row for row in keys),
                          encoding="utf8")
        capture = []
        if gpu and name in CAPTURES:
            capture = ["--capture", ",".join(map(str, CAPTURES[name]))]
        log = execute(home, work / (name + ".log"), player, source, str(steps),
                      "--replay", script, result, *capture)
        events = re.findall(r"^\[lua\] DAWN (.*)$", log, re.M)
        require(events == expected, f"{result} 事件不符 {events}")
        if name == "damaged":
            require(before == slot.read_bytes(), "读档失败后改写了损坏的原件")
            if gpu:
                hud = (result / "frame-20.hud.txt").read_text(encoding="utf8")
                require("loc://route.unreadable" in hud, "未向玩家提示读档失败")
        elif leg is None:
            require(not slot.exists(), "未点亮信标就产生进度")
        else:
            saved = slot.read_text(encoding="utf8")
            require(re.search(r"\bformat_version:\s*3,", saved), f"{result} 存档版本不符")
            require(re.search(r"\borigin:\s*\(\s*x:\s*0,\s*z:\s*0,?\s*\)", saved),
                    f"{result} 关卡存档未保留零点")
            require(re.search(r'\bcells:\s*\(\s*catalog:\s*"",\s*resident:\s*\[\s*\],'
                              r'\s*removed:\s*\[\s*\],\s*changed:\s*\[\s*\],?\s*\)', saved),
                    f"{result} 无分区场景不应出现分区进度")
            match = re.search(r'"leg": Number\((\d+)(?:\.0)?\)', saved)
            require(match and int(match[1]) == leg, f"{result} 落盘进度应为 {leg}")
            if name in ("fall", "rescue", "completed", "zero"):
                require(before == slot.read_bytes(), f"{result} 意外改写存档")
        with (result / "trace.txt").open(encoding="utf8", newline="") as stream:
            rows = list(csv.DictReader(stream, delimiter="\t"))
        require(len(rows) == steps and all(
            int(row["step"]) == n and int(row["entities"]) > 0 and int(row["pcm_samples"]) > 0
            for n, row in enumerate(rows, 1)), f"{result} 轨迹缺失")
        actual = [scene for scene, _ in itertools.groupby(row["scene"] for row in rows)]
        require(actual == scenes, f"{result} 场景错误 {actual}")
        if name == "full":
            for scene in scenes:
                require(any(r["scene"] == scene and int(r["pcm_nonzero"]) > 0 for r in rows),
                        f"{scene} 全程静音")
        reports[name] = dict(steps=steps, end=rows[-1]["world_hash"], progress=leg, events=events,
                             save_sha256=hashlib.sha256(slot.read_bytes()).hexdigest() if slot.exists() else None)
    require(not list(work.rglob("Player")), "回放写入了玩家域")
    return reports


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bin", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--gpu", action="store_true", help="额外逐字节对照整关和坏档画面及 HUD")
    args = parser.parse_args()
    tools, out = args.bin.resolve(), args.out.resolve()
    require(not out.is_relative_to(PROJECT) and not out.is_relative_to(tools), "输出须在工程和工具包外")
    out.mkdir(parents=True)
    source, home = out / "空目录工程", out / "author"
    original = files(PROJECT, project=True)
    # 按文件复制，覆盖新检出时空目录不存在的情况。
    for path in original:
        (source / path).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(PROJECT / path, source / path)
    require(files(source) == original, "复制工程后文件有差异")
    cli, player = tools / "xgc.exe", tools / "xgc-player.exe"
    execute(home, out / "check.log", cli, "check", source)
    execute(home, out / "editor.log", tools / "xgc-editor.exe", source, "--headless")
    export = out / "Dawnline-Windows"
    execute(home, out / "export.log", cli, "export-game", source, export)
    manifest = read_game(export, "Dawnline")
    game_id = manifest["game_id"]
    require(re.fullmatch("[0-9a-f]{32}", game_id) and manifest["entry"] == RIDGE,
            "游戏身份或入口不符")
    verify_font(export, manifest["notices"])
    install = files(export)
    reports = replay(player, source, out / "source", game_id, args.gpu)
    require(files(source, project=True) == original == files(PROJECT, project=True),
            "检查、导出或游玩改动了工程")
    source.rename(out / "已移走的工程")
    game, packet, digest = unpack_trial(export, install, out)
    verify = execute(out / "player", out / "verify.log", game / "Dawnline.exe", "--verify")
    require("verified " + manifest["package"] in verify, "独立启动程序未确认包摘要")
    cooked = replay(player, game / "Dawnline.xgpak", out / "package", game_id, args.gpu)
    require(reports == cooked, "回放结果不同")
    artifacts_sha256 = {}
    for name in reports:
        artifacts = ["trace.txt"]
        if args.gpu:
            for n in CAPTURES.get(name, ()):
                artifacts.extend([f"frame-{n}.png", f"frame-{n}.hud.txt"])
        for file in artifacts:
            data = (out / "source" / name / file).read_bytes()
            require(data == (out / "package" / name / file).read_bytes(), f"{name}/{file} 不一致")
            artifacts_sha256[f"{name}/{file}"] = hashlib.sha256(data).hexdigest()
    require(files(game) == install, "游玩改动了安装文件")
    require(hashlib.sha256(packet.read_bytes()).hexdigest() == digest, "验收期间压缩包变化")
    packet.with_suffix(".zip.sha256").write_text(f"{digest}  {packet.name}\n", encoding="ascii")
    delivery = out / "交接"
    summary = dict(package=manifest["package"], version=manifest["version"],
                   zip_path=(delivery / packet.name).relative_to(out).as_posix(),
                   zip_sha256=digest, gpu=args.gpu, runs=reports, artifacts_sha256=artifacts_sha256)
    (out / "results.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf8")
    packet.parent.rename(delivery)
    print("Dawnline OK", len(reports), "cases x 2", reports["full"]["end"], manifest["package"])
    print("Dawnline-Windows.zip SHA-256", digest)


if __name__ == "__main__":
    main()
