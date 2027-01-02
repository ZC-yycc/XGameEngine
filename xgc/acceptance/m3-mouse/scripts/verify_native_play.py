"""以独立 Player 验证可信 XGame 样例的逐步结果与生命周期。只对临时副本做故障注入。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

from verify_projects import snapshot

SCENE = "scenes/components.json"
BROKEN = "scenes/character.json"
COLUMN_NAMES = "step\tgeneration\tscene\tentities\tworld_hash\tpcm_samples\tpcm_nonzero\tpcm_hash"
PANEL = "app::hierarchy_tests::native_play::"
MODEL = "play::native_tests::"
PREFIX = "native_plugin_editor_play_"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def trust_pair(project, trust):
    # 授权只由调用者指定的可信构建提供。项目内容仅参与比对，不生成授权。
    require(not trust.resolve().is_relative_to(project.resolve()), "请提供工程外的构建授权")
    pair = trust.read_text(encoding="ascii").strip().lower()
    require(re.fullmatch(r"[0-9a-f]{64}:[0-9a-f]{64}", pair), "需要一个样例授权对")
    dll, descriptor = pair.split(":")
    require(sha(project / "Plugins/behaviors.dll") == dll, "样例 DLL 与构建授权不符")
    require(sha(project / "Plugins/behaviors.json") == descriptor, "样例描述与构建授权不符")
    return pair


def sample_loaded(pid, guard):
    guard()
    require(isinstance(pid, int) and pid > 0, "窗口进程标识无效")
    command = f"(Get-Process -Id {pid} -ErrorAction Stop).Modules.ModuleName"
    result = subprocess.run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", command],
        capture_output=True, check=True, timeout=15, creationflags=subprocess.CREATE_NO_WINDOW)
    guard()
    modules = result.stdout.lower().splitlines()
    require(b"xgc-editor.exe" in modules, "没有取得本次编辑器的模块列表")
    return b"behaviors.dll" in modules


def inject(project):
    # 沿用原本每步的旋转。E 读取已登记的坏关，R 重新打开原场景。
    script = project / "Scripts/Components/Spinner.lua"
    source = script.read_text(encoding="utf-8")
    update = "function update(ctx)"
    require(source.count(update) == 1, "无法定位 Spinner 的更新入口")
    keys = f"""
    if key_pressed(ctx, "E") then load_scene(ctx, "{BROKEN}") end
    if key_pressed(ctx, "R") then load_scene(ctx, "{SCENE}") end"""
    script.write_text(source.replace(update, update + keys), encoding="utf-8")
    require((project / BROKEN).is_file(), "找不到故障注入目标")
    (project / BROKEN).write_bytes(b"{broken")


def trace_rows(path, switch):
    header, *rows = path.read_text(encoding="utf-8").splitlines()
    require(header == COLUMN_NAMES and len(rows) == (3 if switch else 300), "轨迹表头或长度不符")
    hashes = []
    for step, row in enumerate(rows, 1):
        generation = int(switch and step >= 2)
        cols = row.split("\t")
        require(len(cols) == 8 and cols[:4] == [str(step), str(generation), f'"{SCENE}"', "4"],
                f"第 {step} 步的序号、代际、场景或实体数不符")
        require(re.fullmatch("[0-9a-f]{16}", cols[4]), f"第 {step} 步缺少状态哈希")
        hashes.append(cols[4])
    return hashes


def lifecycle(log, count, switch=False):
    # 状态不变也可能是脚本根本没发起切场。须有原世界启动、失败、销毁和新世界再次启动的实证。
    events = []
    for line in log.splitlines():
        if "native: " in line:
            hook = re.search(r"native: behaviors\.bobber entity=9 hook=(Start|Destroy)\b", line)
            require(hook, f"样例产生未知的插件日志 {line}")
            events.append(hook.group(1))
        if "scene: " in line:
            require(f"scene: 切换场景 '{BROKEN}' 失败" in line, f"意外的切场错误 {line}")
            events.append("Rejected")
    expected = ["Start", "Destroy"] * count
    if switch:
        expected.insert(1, "Rejected")
    require(events == expected, f"生命周期或切场记录不符 {events}")


def execute(out, label, argv, *, reference_test=False, **variables):
    # 每个进程独占空配置、存档与临时文件。授权只传给指定的测试进程。
    home = out / ("profile-" + label)
    home.mkdir()
    environment = {k: v for k, v in os.environ.items() if not k.upper().startswith("XGC_")}
    for key in ["TEMP", "TMP", "APPDATA", "LOCALAPPDATA", "XDG_DATA_HOME", "XDG_STATE_HOME"]:
        environment[key] = str(home)
    environment.update({k: str(v) for k, v in variables.items()})
    result = subprocess.run(argv, cwd=home, env=environment, timeout=180, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8")
    (out / (label + ".log")).write_text(result.stdout, encoding="utf-8")
    if result.returncode:
        # 固定对照程序存在已知旧断言。继续执行其他对照，最后保留失败退出码与原始日志。
        require(reference_test and result.returncode == 101 and
                "test result: FAILED. 0 passed; 1 failed" in result.stdout,
                f"{label} 失败，详见 {label}.log")
    return result.stdout


def run(args):
    project, out = args.project.resolve(strict=True), args.out.resolve()
    test, player = args.test_exe.resolve(strict=True), args.player.resolve(strict=True)
    require(not out.is_relative_to(project), "输出不能建在项目中")
    grant = trust_pair(project, args.trust_file)
    source = snapshot(project)
    if args.reference:
        receipt = json.loads((Path(__file__).resolve().parents[1] / "ui01.json").read_bytes())
        for exe, name in [(test, "xgc_editor.exe"), (player, "xgc-player.exe")]:
            require(sha(exe) == receipt["程序 SHA-256"][name], f"非 UI01 样本 {name}")
        tree = {path.as_posix(): data[1].hex() for path, data in source.items()}
        digest = hashlib.sha256(json.dumps(tree, sort_keys=True, separators=(",", ":"),
                                          ensure_ascii=False).encode()).hexdigest()
        require(digest == receipt["工程"]["projects/XGame"]["sha256"], "非 UI01 样例工程")
    out.mkdir(parents=True)
    evidence = {"player": sha(player), "editor_tests": sha(test), "passed": [], "failed": {}}

    def fixture(name, switch):
        copy = shutil.copytree(project, out / name)
        if switch:
            inject(copy)
        # 作者入口首次打开会创建工程锁，这不属于运行行为。先在测试副本中预留该文件。
        (copy / ".xgc-project.lock").touch(exist_ok=True)
        require(trust_pair(copy, args.trust_file) == grant, "授权在验证期间改变")
        return copy

    def play(label, case, runs, trace=None, switch=False, panels=False):
        sample = fixture(label, switch)
        before = snapshot(sample)
        settings = {"XGC_EDITOR_PLUGIN_TRUST": grant}
        if switch:
            settings.update(XGC_EDITOR_PLUGIN_TRANSITION=sample, XGC_EDITOR_PLUGIN_TRANSITION_TRACE=trace)
        else:
            settings["XGC_EDITOR_PLUGIN_SAMPLE"] = sample
            if panels:
                settings["XGC_EDITOR_PLUGIN_SHOTS"] = out / "panels"
            else:
                settings["XGC_EDITOR_PLUGIN_TRACE"] = trace
        log = execute(out, label, [test, "--exact", "--ignored", "--nocapture", "--test-threads=1",
                                   case], reference_test=args.reference, **settings)
        require(snapshot(sample) == before, f"{label} 修改了工程")
        require(case in log, f"测试未执行 {case}")
        if args.reference and "test result: FAILED. 0 passed; 1 failed" in log:
            evidence["failed"][case] = label + ".log"
            print(case, "失败", flush=True)
            return
        require("test result: ok. 1 passed; 0 failed" in log, f"测试未通过 {case}")
        lifecycle(log, runs, switch)
        evidence["passed"].append(case)
        print(case, "通过", flush=True)

    for switch in [False, True]:
        name = "transition" if switch else "play"
        sample = fixture("source-" + name, switch)
        before = snapshot(sample)
        recording = out / (name + ".txt")
        path = out / ("replay-" + name)
        frames = 3 if switch else 300
        keys = "1 E down\n2 E up\n2 R down\n3 R up\n" if switch else ""
        recording.write_text(f"frames {frames}\n{keys}", encoding="utf-8")
        log = execute(out, "player-" + name, [player, sample, str(frames), "--scene", SCENE,
                      "--replay", recording, path, "--trust-native-plugin", grant])
        trace = path / "trace.txt"
        hashes = trace_rows(trace, switch)
        require(f"frames={frames} entities=4 scripts=1 hash={hashes[-1]}" in log, "结尾与逐步轨迹不符")
        lifecycle(log, 2 if switch else 1, switch)
        require(snapshot(sample) == before, "Player 修改了工程")
        evidence[name] = sha(trace)
        if switch:
            module = PANEL if args.reference else MODEL
            play(name, module + PREFIX + "scene_transition", 2, trace, switch=True)
        elif args.reference:
            play(name, PANEL + PREFIX + "matches_player", 2, trace)
        else:
            play(name, MODEL + PREFIX + "matches_player", 2, trace)
    if args.reference:
        play("screens", PANEL + PREFIX + "panel_screenshots", 6, panels=True)
        if PANEL + PREFIX + "panel_screenshots" in evidence["passed"]:
            evidence["images"] = validate_screens(out)
    else:
        require(len(evidence["passed"]) == 2, "无窗口试玩检查不完整")
        evidence["scope"] = "headless"
        print("仅复核无头试玩。正式入口另用 verify_window_plugins.py 复验。")
    require(snapshot(project) == source, "原工程被修改")
    (out / "results.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")
    if evidence["failed"]:
        raise SystemExit(1)


def validate_screens(out):
    from PIL import Image
    images = {}
    for width in (1280, 1440, 1920):
        for mode in ("edit", "play", "paused"):
            image = out / "panels" / f"native-play-{mode}-{width}x720.png"
            with Image.open(image) as data:
                require(data.size == (width, 720) and data.format == "PNG" and
                        max(hi - lo for lo, hi in data.convert("RGB").getextrema()) > 32,
                        f"图像尺寸或内容异常 {image.name}")
                images[image.name] = hashlib.sha256(data.convert("RGB").tobytes()).hexdigest()
    require(len(set(images.values())) == 9, "不同状态的画面重复")
    return images


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--reference", action="store_true", help="检查 UI01 冻结程序")
    for option in ("test-exe", "player", "project", "trust-file"):
        parser.add_argument("--" + option, type=Path, required=True)
    run(parser.parse_args())
