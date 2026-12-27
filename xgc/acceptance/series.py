"""五轮 Release 计时与另五轮按 PID 轮询的采集协议。场景负责校验实际工作量和画面。"""

import hashlib
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import tempfile

from program_image import checked_image, digest
from wddm import combined_peak

HERE = Path(__file__).resolve().parent
ROUNDS = range(1, 6)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def percentile(values, p):
    return sorted(values)[math.ceil(len(values) * p / 100) - 1]


def nanoseconds(line, label, count, *, extremes=False):
    fields = r"(\d+) p50_ms=([\d.]+) p95_ms=([\d.]+) p99_ms=([\d.]+)"
    if extremes:
        fields += r" min_ms=([\d.]+) max_ms=([\d.]+)"
    match = re.fullmatch(fields + r" raw_ns=(?P<raw>\[.*\])", line)
    require(match and int(match[1]) == count, f"{label} 缺少 {count} 个纳秒样本")
    values = json.loads(match["raw"])
    require(isinstance(values, list) and len(values) == count and
            all(type(t) is int and t > 0 for t in values), f"{label} 样本无效")
    # 毫秒只供阅读。允许打印到小数点后三位的半个单位误差，预算始终用原值。
    for index, p in enumerate((50, 95, 99), 2):
        require(abs(float(match[index]) * 1e6 - percentile(values, p)) <= 500.0001,
                f"{label} p{p} 与原始样本不符")
    if extremes:
        require(abs(float(match[5]) * 1e6 - min(values)) <= 500.0001 and
                abs(float(match[6]) * 1e6 - max(values)) <= 500.0001, f"{label} 极值与原始样本不符")
    return values


def check_passes(starts, elapsed_by_pass, totals, spans):
    require(isinstance(starts, list) and len(starts) == len(totals), "缺少 GPU 时间戳")
    for i, offsets in enumerate(starts):
        require(isinstance(offsets, list) and len(offsets) == len(elapsed_by_pass)
                and all(type(t) is int and t >= 0 for t in offsets)
                and min(offsets) == 0, "通道时间戳异常")
        elapsed = [values[i] for values in elapsed_by_pass]
        require(sum(elapsed) == totals[i], "通道之和错误")
        # 通道可以重叠。跨度按同一帧最早开始到最晚结束算，不能用各项之和代替。
        require(max(t + d for t, d in zip(offsets, elapsed)) == spans[i], "GPU 时间跨度错误")


def sha(data):
    return hashlib.sha256(data).hexdigest()


def executable(args, target):
    cmd = ["cargo", *args, "--locked", "--offline", "--message-format=json"]
    output = subprocess.check_output(cmd, cwd=HERE.parent, encoding="utf8")
    exe, = [msg["executable"] for msg in map(json.loads, output.splitlines())
            if msg.get("executable") and msg["target"]["name"] == target]
    return Path(exe)


def build(names):
    # 整批编译结束后才开始首帧采集。S1、S3 复用同一个播放器和打包工具。
    tests = {
        "render": ("xgc-render", "static_city"),
        "window": ("xgc-host", "static_city_window"),
        "player": ("xgc-player", None),
        "physics_yard": ("xgc-sim", "physics_yard"),
        "system_gpu": ("xgc-host", "system_gpu"),
        "script_city": ("xgc-host", "script_city"),
        "crowd": ("xgc-host", "crowd"),
        "streaming": ("xgc-host", "streaming"),
        "editor": ("xgc-editor", None),
    }
    programs = {}
    for name in dict.fromkeys(names):
        if name == "cli":
            programs[name] = executable(["build", "-p", "xgc-cli"], "xgc")
        else:
            package, target = tests[name]
            test = ["--test", target] if target else ["--lib"]
            programs[name] = executable(["test", "-p", package, "--release", "--no-run", *test],
                                        target or package.replace("-", "_"))
    return programs


def logs(out):
    for polled in (False, True):
        for i in ROUNDS:
            yield polled, out / (f"memory-{i}.json" if polled else f"timing-{i}.log")


def read_run(path, polled, inspect):
    text = path.read_text(encoding="utf8")
    # 摘要与指标必须来自同一次读取。文本统一换行，以免 Git 检出改变 CRLF。
    memory = json.loads(text) if polled else None
    parsed = inspect("\n".join(memory["benchmark_log"]) if polled else text)
    return sha(text.encode()), memory, parsed


def capture(out, exe, *, scene, case, switch, inspect, collect):
    binary = digest(exe)
    records = {}
    for polled, path in logs(out):
        print(path.name, flush=True)
        with tempfile.TemporaryDirectory(prefix=f"xgc-{scene}-") as temp:
            env = dict(os.environ)
            env[f"XGC_{scene}_GPU_TIMESTAMPS"] = "1"
            env[f"XGC_{scene}_OUTPUT_ROOT"] = temp
            if polled:
                cmd = ["pwsh", "-NoProfile", "-File", HERE / "measure-memory.ps1",
                       "-Executable", exe, switch]
            else:
                cmd = [exe, case, "--exact", "--ignored", "--nocapture", "--test-threads=1"]
            with checked_image(exe, binary, out / "image-check.json"), path.open("xb") as log:
                subprocess.run(cmd, cwd=HERE.parent, stdout=log, env=env, check=True)
            log_sha, _, ((pid, nonce), _, _, _) = read_run(path, polled, inspect)
            records[path.name] = dict(log_sha256=log_sha, **collect(Path(temp), pid, nonce))
    return dict(exe_sha256=binary, runs=records)


def review(root, receipt, *, inspect, budget, limits, inputs, rgba_sha):
    require(re.fullmatch(r"[0-9a-f]{64}", receipt["exe_sha256"]), "缺少程序摘要")
    require(set(receipt["runs"]) == {path.name for _, path in logs(root)}, "需要五轮计时及五轮内存")
    frames, peaks, timed = set(), [], []
    starts = []
    for polled, path in logs(root):
        entry = receipt["runs"][path.name]
        log_sha, memory, ((pid, nonce), frame, inner, data) = read_run(path, polled, inspect)
        require(nonce > (starts[-1] if starts else 0), f"{path.name} 进程重复或乱序")
        starts.append(nonce)
        require(entry["inputs"] == inputs and entry["rgba8_sha256"] == rgba_sha, f"{path.name} 夹具或画面不符")
        frames.add(frame)
        if polled:
            require(memory["pid"] == pid, f"{path.name} 进程与采样不符")
            peaks.append(combined_peak(memory, inner, budget, path.name))
        else:
            require(inner <= budget, f"{path.name} 工作集超限")
            timed.append(data)
        require(log_sha == entry["log_sha256"],
                f"{path.name} 原始收据摘要不符")
    require(len(frames) == 1, "不能混用不同适配器、时间戳周期或画面")
    require(max(peaks) <= budget, f"峰值工作集与专用显存之和超过 {budget} B：{peaks}")
    # 各进程先取 p99，按同一场景的五轮中位判定。内存任一轮超限都要拒绝。
    summary = {}
    for name in timed[0]:
        values = [percentile(data[name], 99) for data in timed]
        median = statistics.median(values)
        if name in limits:
            require(median <= limits[name] * 1_000_000, f"{name} p99 超预算，五轮纳秒值 {values}")
        summary[name] = {"min": min(values) / 1e6, "median": median / 1e6, "max": max(values) / 1e6}
    return {"peak_bytes": peaks, "p99_ms": summary, "observed_ns": starts}, frames.pop()


def frame_hash(rgba):
    # 与宿主逐字节 FNV-1a 对照。不能仅核对十条日志中的字符串相同。
    value = 0xcbf29ce484222325
    for byte in rgba:
        value = ((value ^ byte) * 0x100000001b3) & 0xffffffffffffffff
    return f"{value:016x}"
