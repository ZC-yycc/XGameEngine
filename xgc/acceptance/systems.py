"""在 Windows 验收机串行采集 S2 / S4，或只用标准库复核已归档的五轮结果。"""

import argparse
import json
import math
import os
import re
import statistics
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROUNDS = range(1, 6)
GPU = ("physics_yard_gpu", "script_city_gpu")
CASES = {
    "system_gpu": GPU,
    "script_city": ("script_city_batch_10k",),
    "physics_yard": ("physics_yard_mid", "physics_yard_mid_systems"),
}
BUDGET = {"step_ms": 6.7, "physics_ms": 4, "script_ms": 0.5, "gpu_ms": 4,
          "peak_bytes": 1_000_000_000, "cpu_working_set": 1_000_000_000, "load_ms": 200}


def build(target):
    package = "xgc-sim" if target == "physics_yard" else "xgc-host"
    cmd = ["cargo", "test", "--release", "--locked", "--offline", "--no-run",
           "-p", package, "--test", target, "--message-format=json"]
    messages = subprocess.check_output(cmd, cwd=HERE.parent, encoding="utf8")
    (exe,) = [row["executable"] for row in map(json.loads, messages.splitlines())
              if row.get("executable") and row["target"]["name"] == target]
    return exe


def capture(out):
    # 先完成所有编译。计时进程和轮询进程分开，任何进程失败均保留文件并阻止放行。
    out.mkdir(parents=True, exist_ok=False)
    bins = {target: build(target) for target in CASES}
    env = dict(os.environ, XGC_S2_SAMPLES="24")
    for i in ROUNDS:
        for target, cases in CASES.items():
            for case in cases:
                with (out / f"{case}-{i}.log").open("xb") as log:
                    subprocess.run([bins[target], case, "--exact", "--ignored", "--nocapture",
                                    "--test-threads=1"], cwd=HERE.parent, env=env, stdout=log,
                                   stderr=subprocess.STDOUT, check=True)
    for i in ROUNDS:
        for case in GPU:
            with (out / f"{case}-memory-{i}.json").open("xb") as log:
                subprocess.run(["pwsh", "-NoProfile", "-File", HERE / "measure-memory.ps1",
                                "-Executable", bins["system_gpu"], "-SystemTest", case],
                               cwd=HERE.parent, stdout=log, check=True)


def single(text, pattern):
    matches = re.findall(pattern, text)
    if len(matches) != 1:
        raise ValueError(f"缺少唯一记录 {pattern}")
    return matches[0]


def check_case(text, case):
    single(text, rf"(?m)^test {case} \.\.\.")
    single(text, r"(?m)^test result: ok\. 1 passed; 0 failed; 0 ignored;")
    return text


def timing(text, prefix):
    fields = single(text, re.escape(prefix) +
                    r" p50_ms=([\d.]+) p95_ms=([\d.]+) p99_ms=([\d.]+)\b")
    p50, p95, p99 = map(float, fields)
    if not 0 < p50 <= p95 <= p99:
        raise ValueError(f"延迟分布异常 {prefix}")
    return p99


def cpu(log, yard):
    if yard:
        step = log("physics_yard_mid")
        part = log("physics_yard_mid_systems")
        single(step, r"entities=25000 dynamic=5000 static=20000 ")
        single(step, r"warmup=18 initial_hash=7918e27c891574d5 warmup_hash=d7fe20bac91574d5 "
                     r"end_hash=d7fe20bac91574d5 ")
        for text in (step, part):
            single(text, r" allocations=0 bytes=0\b")
        setup, first = single(step, r"setup_ms=([\d.]+) first_step_ms=([\d.]+) ")
        return dict(step_ms=timing(step, "S2 mid default step: samples=24"),
                    physics_ms=timing(part, "S2 mid Rapier prepare+run isolated: samples=24"),
                    load_ms=round(float(setup) + float(first), 3))
    script = log("script_city_batch_10k")
    single(script, r"S4 entities=10000 warmup=32 debug_assertions=false ")
    single(script, r"S4 verified entities=10000 steps=272 host_script_hash=ddb35c3a8cba6fe5\b")
    return dict(step_ms=timing(script, "S4 host_step samples=240"),
                script_ms=timing(script, "S4 script_phase samples=240"),
                load_ms=float(single(script, r"load_to_first_step_ms=([\d.]+) ")),
                cpu_working_set=int(single(script, r"S4 peak_working_set_bytes=Some\((\d+)\)")))


def frame(text, yard):
    shape = ("Yard instances=25000 draw_calls=1 warmup=18 samples=24" if yard else
             "City instances=10000 draw_calls=1 warmup=32 samples=240")
    single(text, r"S2 verified dynamic=5000 static=20000 .* hash=d7fe20bac91574d5\b" if yard
           else r"S4 verified scripts=10000 hash=ddb35c3a8cba6fe5\b")
    identity = single(text, f"GPU {shape} size=1920x1080 msaa=1 " +
                      r"pixels=([1-9]\d*) rgba8=([a-f0-9]{16}) period_ns=([\d.]+) adapter=(.+)")
    if int(identity[0]) <= (25000 if yard else 10000) or not 0 < float(identity[2]) < math.inf:
        raise ValueError("缺少有效画面或时间戳")
    single(identity[-1], r"device_type: (?:DiscreteGpu|IntegratedGpu)\b")
    single(text, r"GPU peak_working_set_bytes=Some\([1-9]\d*\)")
    return identity


def review(folder, yard, adapters):
    case = GPU[0 if yard else 1]
    frames = set()
    runs = []
    for i in ROUNDS:
        def log(name):
            return check_case((folder / f"{name}-{i}.log").read_text(encoding="utf8"), name)

        row = cpu(log, yard)
        gpu = log(case)
        memory = json.loads((folder / f"{case}-memory-{i}.json").read_text(encoding="utf8"))
        replay = check_case("\n".join(memory["benchmark_log"]), case)
        frames.update((frame(gpu, yard), frame(replay, yard)))
        dedicated = memory["peak_sampled_bytes"]
        working = memory["peak_working_set_bytes"]
        inner = int(single(replay, r"GPU peak_working_set_bytes=Some\(([1-9]\d*)\)"))
        if (memory["counter"] != r"GPU Process Memory\Dedicated Usage" or
                not 10 <= memory["nonzero_polls"] <= memory["polls"] or
                dedicated != max(delta["dedicated_bytes"] for delta in memory["changes"]) or
                not dedicated > 0 or working < inner):
            raise ValueError(f"{case} 第 {i} 轮内存记录无效")
        row.update(gpu_ms=timing(gpu, "GPU pass_sum"), span_ms=timing(gpu, "GPU span"),
                   geometry_ms=timing(gpu, "GPU geometry"), peak_bytes=working + dedicated)
        if not all(math.isfinite(value) and value > 0 for value in row.values()):
            raise ValueError(f"{case} 第 {i} 轮数据无效")
        runs.append(row)
    if len(frames) != 1:
        raise ValueError(f"{case} 计时或内存复跑画面不一致")
    adapters.add(frames.pop()[-1])
    summary = {}
    for key in runs[0]:
        values = [row[key] for row in runs]
        summary[key] = dict(min=min(values), median=statistics.median(values), max=max(values))
        metric = "max" if key in ("peak_bytes", "cpu_working_set") else "median"
        measured = summary[key][metric]
        if key in BUDGET and measured > BUDGET[key]:
            raise ValueError(f"{case} {key} 超过预算 {BUDGET[key]}，实测 {values}")
    return summary


def verify(root=None):
    adapters = set()
    results = {scene: review(root or HERE / scene / "evidence/geometry-20261226",
                             scene == "s2", adapters) for scene in ("s2", "s4")}
    if len(adapters) != 1:
        raise ValueError("两组使用了不同的适配器")
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", nargs="?", type=Path, help="缺省复核仓库收据")
    parser.add_argument("--capture", action="store_true", help="在新目录生成并复核")
    args = parser.parse_args()
    if args.capture:
        if not args.folder:
            parser.error("采样需指定新目录")
        capture(args.folder)
    print(json.dumps(verify(args.folder), indent=2))
