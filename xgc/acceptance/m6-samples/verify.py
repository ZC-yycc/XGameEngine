"""串行复跑三个独立迁移示例的原生/整包、无头 GPU/窗口入口。"""

import argparse
import hashlib
import json
import re
import subprocess
import time
from pathlib import Path


SAMPLES = {
    "SampleScene": (300, (1, 150, 200, 300)),
    "CharacterDemo": (264, (1, 85, 105, 179, 264)),
    "BehaviorsDemo": (300, (1, 60, 150, 300)),
}
INPUTS = Path(__file__).resolve().with_name("inputs")


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verify(prepared, out, player, grant):
    # 复用已经体检、迁移并打包的输入以及 CPU 基准轨迹，不修改任何原始目录。
    out.mkdir()
    receipt = {"player_sha256": sha256(player), "samples": {}}
    receipt_path = out / "receipt.json"
    try:
        for name, (frames, steps) in SAMPLES.items():
            expected_trace = sha256(prepared / f"{name}-native-cpu" / "trace.txt")
            details = {"expected_trace_sha256": expected_trace, "runs": {}}
            receipt["samples"][name] = details
            previous = None
            for source in ("native", "cooked"):
                for mode in ("gpu", "window"):
                    label = f"{name}-{source}-{mode}"
                    target = out / label
                    args = [str(player), str(prepared / f"{name}-{source}")]
                    if mode == "gpu":
                        args.append(str(frames))
                    args += ["--replay", str(INPUTS / f"{name}.input.txt"), str(target),
                             "--capture", ",".join(map(str, steps))]
                    if name == "BehaviorsDemo":
                        args += ["--trust-native-plugin", grant]
                    started = time.monotonic()
                    with (out / f"{label}.stdout.log").open("wb") as stdout, \
                            (out / f"{label}.stderr.log").open("wb") as stderr:
                        completed = subprocess.run(args, stdout=stdout, stderr=stderr, timeout=120)
                    run = {"exit": completed.returncode,
                           "elapsed_seconds": round(time.monotonic() - started, 3)}
                    details["runs"][label] = run
                    if completed.returncode != 0:
                        raise RuntimeError(f"{label} exit {completed.returncode}")
                    files = ["trace.txt", "gpu.txt"]
                    for step in steps:
                        files += [f"frame-{step}.png", f"frame-{step}.hud.txt"]
                    hashes = {file: sha256(target / file) for file in files}
                    run["sha256"] = hashes
                    if hashes["trace.txt"] != expected_trace:
                        raise RuntimeError(f"{label} trace 与 CPU 基准不同")
                    if previous is not None and previous != hashes:
                        different = [file for file in files if previous[file] != hashes[file]]
                        raise RuntimeError(f"{label} GPU/HUD/轨迹对照不同：{different}")
                    previous = hashes
                    if mode == "window":
                        log = (out / f"{label}.stderr.log").read_text(encoding="utf-8", errors="replace")
                        timing = re.search(r"replay window: elapsed_s=([\d.]+) renders=(\d+) audio_active=(true|false)", log)
                        if timing is None:
                            raise RuntimeError(f"{label} 缺少实窗计时和设备状态")
                        elapsed, renders, audio_active = timing.groups()
                        run["window"] = {"elapsed_seconds": float(elapsed), "renders": int(renders),
                                         "audio_active": audio_active == "true"}
                        if float(elapsed) < frames / 60 or int(renders) < frames / 4:
                            raise RuntimeError(f"{label} 窗口未运行完整固定步时长")
                        if name == "SampleScene" and audio_active != "true":
                            raise RuntimeError(f"{label} 音频设备未启用")
                    print(f"{label}: PASS", flush=True)
        receipt["passed"] = True
    except (OSError, RuntimeError, subprocess.TimeoutExpired) as error:
        receipt["passed"] = False
        receipt["error"] = str(error)
        print(error, flush=True)
    finally:
        receipt_path.write_text(json.dumps(receipt, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return 0 if receipt["passed"] else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("prepared", type=Path, help="含三个迁出项目、包和 CPU 轨迹的准备目录")
    parser.add_argument("out", type=Path, help="新的证据目录")
    parser.add_argument("--player", type=Path, required=True)
    parser.add_argument("--plugin-grant", required=True, help="已确认的 BehaviorsDemo DLL:描述 SHA-256")
    args = parser.parse_args()
    return verify(args.prepared.resolve(), args.out.resolve(), args.player.resolve(), args.plugin_grant)


if __name__ == "__main__":
    raise SystemExit(main())
