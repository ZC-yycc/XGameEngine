"""在有显卡的 Windows 上串行采集 S6，或在 CI 上复算同一组原始收据。"""

import argparse
import gzip
import hashlib
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import tempfile

from systems import check_case, single
from wddm import combined_peak

HERE = Path(__file__).resolve().parent
EVIDENCE = HERE / "s6/evidence/editor-20261228"
CASE = "app::editor_city_tests::editor_city_50k"
ROUNDS = range(1, 6)
UI = ("idle", "select", "inspector_edit", "undo", "redo")
PASSES = ("shadow_cascade_0", "shadow_cascade_1", "shadow_cascade_2", "shadow_cascade_3",
          "instanced", "msaa_resolve", "tone_map")
BUDGET = 1_000_000_000
LOAD = "project_open_post_write_and_warm_cache"
SUBMIT = "viewport_timestamped_cpu_submit"
WALL = "viewport_timestamped_submit_through_queue_completion_wall"
SPAN = "viewport_gpu_first_begin_to_last_end"
TOTAL = "viewport_gpu_pass_sum"
LIMIT_MS = {**{name + "_cpu": 8 for name in UI}, SUBMIT: 8, LOAD: 500, SPAN: 4, TOTAL: 4}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def percentile(values, p):
    return sorted(values)[math.ceil(len(values) * p / 100) - 1]


def samples(text, label, count):
    line = single(text, rf"(?m)^s6 {label} n=(.+)$")
    match = re.fullmatch(r"(\d+) p50_ms=([\d.]+) p95_ms=([\d.]+) p99_ms=([\d.]+) raw_ns=(\[.*\])", line)
    require(match and int(match[1]) == count, f"{label} 缺少 {count} 个纳秒样本")
    values = json.loads(match[5])
    require(isinstance(values, list) and len(values) == count and
            all(type(t) is int and t > 0 for t in values), f"{label} 样本无效")
    # 毫秒只供阅读。允许打印到小数点后三位的半个单位误差，预算始终用原值。
    for index, p in enumerate((50, 95, 99), 2):
        require(abs(float(match[index]) * 1e6 - percentile(values, p)) <= 500.0001,
                f"{label} p{p} 与原始样本不符")
    return values


def timings(text):
    data = {LOAD: samples(text, LOAD, 5)}
    for name in UI:
        count = 32 if name == "idle" else 10
        for stage in ("cpu", "layout", "tessellation"):
            key = f"{name}_{stage}"
            data[key] = samples(text, key, count)
        require(data[name + "_cpu"] == [a + b for a, b in zip(data[name + "_layout"],
                                                               data[name + "_tessellation"])],
                f"{name} 布局和网格耗时与 UI 总时长不符")
    passes = ["viewport_gpu_" + name for name in PASSES]
    for name in [SUBMIT, WALL, *passes, TOTAL, SPAN]:
        data[name] = samples(text, name, 30)
    require(all(cpu <= wall for cpu, wall in zip(data[SUBMIT], data[WALL])), "队列完成早于提交")
    starts = json.loads(single(text, r"(?m)^s6 viewport_gpu_offsets_ns=(.+)$"))
    require(len(starts) == 30, "缺少视口时间戳")
    for i, offsets in enumerate(starts):
        require(len(offsets) == len(PASSES) and all(type(t) is int and t >= 0 for t in offsets)
                and min(offsets) == 0, "通道时间戳异常")
        elapsed = [data[key][i] for key in passes]
        require(sum(elapsed) == data[TOTAL][i], "七个通道之和错误")
        # 通道可以重叠。跨度按同一帧最早开始到最晚结束算，不能用七项之和代替。
        require(max(t + d for t, d in zip(offsets, elapsed)) == data[SPAN][i], "视口时间跨度错误")
    return data


def inspect(log):
    text = check_case(log, CASE)
    pid, nonce = single(text, r"(?m)^s6 fixture=project-([1-9]\d*)-([1-9]\d*) entities=50000 "
                        r"parents=49949 mesh_entities=2000 scene_file_bytes=19780357 "
                        r"initial_hash=ac57d14b6fbfaecc$")
    single(text, r"(?m)^s6 final_hash=ac57d14b6fbfaecc$")
    single(text, r"(?m)^s6 viewport_gpu_timestamp=measured capture_off_on_rgba_equal_bytes=1440000 "
                 r"egui_gpu_compositor=unmeasured native_surface=unmeasured$")
    adapter, period = single(text, r"(?m)^s6 viewport_gpu_adapter=(AdapterInfo \{ .+ \}) "
                             r"resolved_msaa=4 shadow_resolution=2048 timestamp_period_ns=([\d.]+)$")
    single(adapter, r"device_type: (?:DiscreteGpu|IntegratedGpu)\b")
    require(math.isfinite(float(period)) and float(period) > 0, "GPU 时间戳周期异常")
    single(text, "(?m)^s6 viewport_fingerprint=" + re.escape(adapter) + "$")
    covered, stats = single(text, r"(?m)^s6 viewport=800x450 covered_pixels=(\d+) stats=RenderStats \{ (.+) \}$")
    for key, expected in (("draws", 2000), ("draw_calls", 1), ("passes", 2),
                          ("directional_shadow_passes", 4), ("directional_shadow_draw_calls", 4)):
        require(int(single(stats, rf"\b{key}: (\d+)\b")) == expected, f"{key} 绘制数异常")
    for label in ["project_open", "viewport_cpu_submit",
                  *(f"{name}_{part}" for name in UI for part in ("layout", "tessellation"))]:
        single(text, rf"(?m)^s6 {label} rust_test_thread_alloc_calls=\d+ rust_requested_bytes=\d+$")
    peak = int(single(text, r"(?m)^s6 after_viewport process_working_set_bytes=\d+ "
                      r"process_lifetime_peak_working_set_bytes=([1-9]\d*) "))
    return (int(pid), int(nonce)), (adapter, period, int(covered)), peak, timings(text)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def build():
    command = ["cargo", "test", "--locked", "--offline", "--release", "--no-run",
               "--message-format=json", "-p", "xgc-editor", "--lib"]
    result = subprocess.check_output(command, cwd=HERE.parent, encoding="utf8")
    (exe,) = [r["executable"] for r in map(json.loads, result.splitlines())
              if r.get("executable") and r["target"]["name"] == "xgc_editor"]
    return Path(exe)


def logs(out):
    for polled in (False, True):
        for i in ROUNDS:
            yield polled, out / (f"memory-{i}.json" if polled else f"timing-{i}.log")


def read_run(path, polled):
    text = path.read_text(encoding="utf8")
    # 摘要与指标必须来自同一次读取。文本统一换行，以免 Git 检出改变 CRLF。
    memory = json.loads(text) if polled else None
    parsed = inspect("\n".join(memory["benchmark_log"]) if polled else text)
    return sha(text.encode()), memory, parsed

# 原生世界 v7 与项目清单 v4，由未改计时器的 245c854 生成。
INPUTS = {"project.xgc": "e9943731cff656b792e530e2eadaa614804c116fb66cd05e2bdc34a913c105d0",
          "scenes/city.json": "5b600dfe81410ef5519e6d86158359b8efc54e7a773b14a64372c0ba66ecbc24"}


def capture(out):
    out.mkdir(parents=True, exist_ok=False)
    exe = build()
    binary = digest(exe)
    records = {}
    control = None
    for polled, path in logs(out):
        print(path.name, flush=True)
        require(digest(exe) == binary, "采集期间测试程序改变")
        with tempfile.TemporaryDirectory(prefix="xgc-s6-") as temp:
            env = dict(os.environ, XGC_S6_GPU_TIMESTAMPS="1", XGC_S6_OUTPUT_ROOT=temp)
            if polled:
                cmd = ["pwsh", "-NoProfile", "-File", HERE / "measure-memory.ps1",
                       "-Executable", exe, "-Editor"]
            else:
                cmd = [exe, CASE, "--exact", "--ignored", "--nocapture", "--test-threads=1"]
            with path.open("xb") as log:
                subprocess.run(cmd, cwd=HERE.parent, stdout=log, env=env, check=True)
            log_sha, _, ((pid, nonce), _, _, _) = read_run(path, polled)
            project = Path(temp) / f"project-{pid}-{nonce}"
            inputs = {p: digest(project / p) for p in INPUTS}
            require(inputs == INPUTS, "项目清单或场景内容不符")
            rgba = (project / "viewport.rgba8").read_bytes()
            if control is None:
                control = rgba
                (out / "viewport.rgba8.gz").write_bytes(gzip.compress(rgba, mtime=0))
            require(control == rgba, f"{path.name} 视口逐字节比对失败")
            records[path.name] = dict(log_sha256=log_sha, inputs=inputs, rgba8_sha256=sha(rgba))
    require(digest(exe) == binary, "最后一轮测试程序改变")
    receipt = dict(exe_sha256=binary, runs=records)
    (out / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf8")


def verify(root=EVIDENCE):
    receipt = json.loads((root / "receipt.json").read_bytes())
    require(re.fullmatch(r"[0-9a-f]{64}", receipt["exe_sha256"]), "缺少程序摘要")
    require(set(receipt["runs"]) == {path.name for _, path in logs(root)}, "需要五轮计时及五轮内存")
    rgba = gzip.decompress((root / "viewport.rgba8.gz").read_bytes())
    require(len(rgba) == 800 * 450 * 4, "视口尺寸不符")
    coverage = sum(rgba[i:i+4] != rgba[:4] for i in range(0, len(rgba), 4))
    require(coverage >= 2000, "覆盖像素过少")
    frames, peaks, timed = set(), [], []
    previous = 0
    for polled, path in logs(root):
        entry = receipt["runs"][path.name]
        log_sha, memory, ((pid, nonce), frame, inner, data) = read_run(path, polled)
        require(previous < nonce, f"{path.name} 进程重复或乱序")
        previous = nonce
        require(entry["inputs"] == INPUTS and entry["rgba8_sha256"] == sha(rgba)
                and frame[2] == coverage, f"{path.name} 夹具或画面不符")
        frames.add(frame)
        if polled:
            require(memory["pid"] == pid, f"{path.name} 进程与采样不符")
            peaks.append(combined_peak(memory, inner, BUDGET, path.name))
        else:
            require(inner <= BUDGET, f"{path.name} 工作集超限")
            timed.append(data)
        require(log_sha == entry["log_sha256"],
                f"{path.name} 原始收据摘要不符")
    require(len(frames) == 1, "不能混用不同适配器或时间戳周期")
    require(max(peaks) <= BUDGET, f"峰值工作集与专用显存之和超过 {BUDGET} B：{peaks}")
    # 各进程先取 p99，按同一场景的五轮中位判定。内存任一轮超限都要拒绝。
    summary = {}
    for name in timed[0]:
        values = [percentile(data[name], 99) for data in timed]
        median = statistics.median(values)
        if name in LIMIT_MS:
            require(median <= LIMIT_MS[name] * 1_000_000, f"{name} p99 超预算，五轮纳秒值 {values}")
        summary[name] = {"min": min(values) / 1e6, "median": median / 1e6, "max": max(values) / 1e6}
    return {"peak_bytes": peaks, "covered_pixels": coverage, "p99_ms": summary}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", nargs="?", type=Path, help="缺省复核仓库收据")
    parser.add_argument("--capture", action="store_true", help="在全新目录采集并复核")
    args = parser.parse_args()
    if args.capture:
        if not args.folder:
            parser.error("采集须指定新目录")
        capture(args.folder.resolve())
    print(json.dumps(verify(args.folder or EVIDENCE), indent=2))
