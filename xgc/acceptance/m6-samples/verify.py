"""在一键发布的 XGC 中逐场景对照原生项目与整包回放。"""

import argparse
import hashlib
import json
import re
import subprocess
import time
from pathlib import Path


# 录制文件名只用来定位输入；播放器必须按清单里的逻辑场景名启动。
SAMPLES = {
    "showcase": ("scenes/showcase.json", 300, (1, 150, 200, 300)),
    "character": ("scenes/character.json", 264, (1, 85, 105, 179, 264)),
    "components": ("scenes/components.json", 300, (1, 60, 150, 300)),
    "sandbox": ("scenes/sandbox.json", 300, (1, 150, 300)),
}
INPUTS = Path(__file__).resolve().with_name("inputs")


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check_reference(trace, scene, frames):
    # 两个入口误开同一默认场景，或同时提前退出，摘要仍可能相同。
    lines = trace.read_text(encoding="utf-8").splitlines()
    if len(lines) != frames + 1:
        raise RuntimeError(f"{scene} 轨迹应有 {frames} 步")
    audible = False
    for step, line in enumerate(lines[1:], 1):
        fields = line.split("\t")
        if (len(fields) != 8 or fields[0] != str(step) or fields[2] != json.dumps(scene)
                or int(fields[3]) <= 0 or int(fields[5]) <= 0):
            raise RuntimeError(f"{scene} 第 {step} 步的场景、实体或 PCM 轨迹异常")
        audible |= int(fields[6]) > 0
    if scene == "scenes/showcase.json" and not audible:
        raise RuntimeError(f"{scene} 全程静音")


def check_log(label, scene, log):
    if scene == "scenes/components.json":
        hooks = re.findall(r"^native: behaviors\.bobber entity=([1-9]\d*) hook=(Start|Destroy) ", log, re.M)
        if len(hooks) != 2 or hooks != [(hooks[0][0], "Start"), (hooks[0][0], "Destroy")]:
            raise RuntimeError(f"{label} 未确认同一实体的行为插件依次启动、销毁各一次")
    if scene == "scenes/character.json":
        if not re.search(r"进入触发区：Player.*离开触发区：Player", log, re.S):
            raise RuntimeError(f"{label} 缺少角色进入和离开触发区的记录")


def check_window(label, run, scene, frames, log):
    timing = re.search(r"replay window: elapsed_s=([\d.]+) renders=(\d+) audio_active=(true|false)", log)
    if timing is None:
        raise RuntimeError(f"{label} 缺少实窗计时和设备状态")
    elapsed, renders, audio_active = timing.groups()
    run["window"] = {"elapsed_seconds": float(elapsed), "renders": int(renders),
                     "audio_active": audio_active == "true"}
    if float(elapsed) < frames / 60 or int(renders) < frames / 4:
        raise RuntimeError(f"{label} 窗口未运行完整固定步时长")
    if scene == "scenes/showcase.json" and audio_active != "true":
        raise RuntimeError(f"{label} 音频设备未启用")


def verify(release, out, grant, cpu_only):
    player = release / "xgc-player.exe"
    sources = {"project": release / "projects/XGame", "package": release / "package"}
    modes = ("cpu",) if cpu_only else ("cpu", "gpu", "window")
    receipt = {"passed": False, "modes": modes, "plugin_grant": grant, "samples": {}}
    try:
        receipt["player_sha256"] = sha256(player)
        for name, (scene, frames, steps) in SAMPLES.items():
            recording = INPUTS / f"{name}.input.txt"
            details = {"scene": scene, "frames": frames, "input_sha256": sha256(recording), "runs": {}}
            receipt["samples"][name] = details
            reference = None
            graphics = None
            for mode in modes:
                for source, path in sources.items():
                    label = f"{name}-{source}-{mode}"
                    target = out / label
                    args = [str(player), str(path)]
                    if mode != "window":
                        args.append(str(frames))
                    args += ["--scene", scene, "--trust-native-plugin", grant,
                             "--replay", str(recording), str(target)]
                    files = ["trace.txt"]
                    if mode != "cpu":
                        args += ["--capture", ",".join(map(str, steps))]
                        files.append("gpu.txt")
                        for step in steps:
                            files += [f"frame-{step}.png", f"frame-{step}.hud.txt"]
                    started = time.monotonic()
                    error_log = out / f"{label}.stderr.log"
                    with (out / f"{label}.stdout.log").open("wb") as stdout, error_log.open("wb") as stderr:
                        completed = subprocess.run(args, stdout=stdout, stderr=stderr, timeout=120)
                    run = {"exit": completed.returncode,
                           "elapsed_seconds": round(time.monotonic() - started, 3)}
                    details["runs"][label] = run
                    if completed.returncode != 0:
                        raise RuntimeError(f"{label} exit {completed.returncode}，见 {error_log.name}")
                    log = error_log.read_text(encoding="utf-8", errors="replace")
                    check_log(label, scene, log)
                    hashes = {file: sha256(target / file) for file in files}
                    run["sha256"] = hashes
                    if reference is None:
                        check_reference(target / "trace.txt", scene, frames)
                        reference = hashes["trace.txt"]
                        details["expected_trace_sha256"] = reference
                    elif hashes["trace.txt"] != reference:
                        raise RuntimeError(f"{label} 轨迹与首轮原生 CPU 回放不同")
                    if mode != "cpu":
                        if graphics is None:
                            graphics = hashes
                        elif graphics != hashes:
                            different = [file for file in files if graphics[file] != hashes[file]]
                            raise RuntimeError(f"{label} GPU/HUD/截图对照不同：{different}")
                    if mode == "window":
                        check_window(label, run, scene, frames, log)
                    print(f"{label}: PASS", flush=True)
        receipt["passed"] = True
    except (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as error:
        receipt["error"] = str(error)
        print(error, flush=True)
    finally:
        (out / "receipt.json").write_text(json.dumps(receipt, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return 0 if receipt["passed"] else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("release", type=Path, help="一键发布目录，如 dist/XGC")
    parser.add_argument("out", type=Path, help="发布目录以外的新证据目录")
    parser.add_argument("--plugin-grant", required=True, help="已确认的行为插件 DLL:描述 SHA-256")
    parser.add_argument("--cpu-only", action="store_true", help="只比较两种来源的 CPU 轨迹，不启动 GPU 和窗口")
    args = parser.parse_args()
    release, out = args.release.resolve(), args.out.resolve()
    if not re.fullmatch(r"[0-9a-f]{64}:[0-9a-f]{64}", args.plugin_grant):
        parser.error("--plugin-grant 需要两个以冒号分隔的 64 位小写十六进制摘要")
    if out == release or release in out.parents:
        parser.error("证据不得写入发布目录")
    try:
        out.mkdir(parents=True)
    except OSError as error:
        parser.error(str(error))
    return verify(release, out, args.plugin_grant, args.cpu_only)


if __name__ == "__main__":
    raise SystemExit(main())
