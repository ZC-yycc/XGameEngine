"""S1 静态城的原生与发布包首帧、离屏、WDDM、实窗联合验收。"""

import argparse
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
import zipfile

from program_image import checked_image
from s1 import startup, window
from series import check_passes, digest, executable, frame_hash, percentile, require, sha
from systems import check_case, single
from wddm import check_samples, dedicated_peak

HERE = Path(__file__).resolve().parent
EVIDENCE = HERE / "s1/evidence/city-20261228.zip"
VRAM_BUDGET = 3_000_000_000
SAMPLES = 20
PASSES = (*(f"directional_cascade_{i}" for i in range(4)), "instanced", "msaa_resolve", "tone_map")
IMAGES = ("lit", "no-shadow", "no-points")
CPU = "cpu_renderer_entry_through_submit"
WAIT = "host_post_submit_queue_wait"
WALL = "host_frame_start_to_queue_complete"


def protocol():
    # 时钟开销与显存轮询各用独立进程。预热与计量窗口在两档上保持相同。
    for kind in ("cpu", "gpu", "memory", "window"):
        for i, count in enumerate(window.ORDER, 1):
            yield kind, count, f"{kind}-{i:02d}.log"


def sample(path, exe, kind, count, env):
    if kind == "window":
        window.sample(path, exe, count, env)
        return
    if kind == "memory":
        cmd = ["pwsh", "-NoProfile", "-File", HERE / "measure-memory.ps1",
               "-Executable", exe, "-Instances", str(count)]
    else:
        env.update(XGC_S1_WARMUP="100", XGC_S1_SAMPLES=str(SAMPLES),
                   XGC_S1_RGBA8_OUT=str(Path(env["XGC_S1_ASSET_ROOT"]) / "frame.lit"))
        if kind == "gpu":
            env["XGC_S1_GPU_TIMESTAMPS"] = "1"
        cmd = [exe, "static_city", "--exact", "--ignored", "--nocapture", "--test-threads=1"]
    with path.open("xb") as log:
        subprocess.run(cmd, cwd=HERE.parent, stdout=log, env=env, check=True)


def capture(out):
    out.mkdir(parents=True, exist_ok=False)
    programs = {
        "player": executable(["test", "-p", "xgc-player", "--release", "--lib", "--no-run"], "xgc_player"),
        "render": executable(["test", "-p", "xgc-render", "--release", "--test", "static_city",
                              "--no-run"], "static_city"),
        "window": executable(["test", "-p", "xgc-host", "--release", "--test", "static_city_window",
                              "--no-run"], "static_city_window"),
    }
    cli = executable(["build", "-p", "xgc-cli"], "xgc")
    binaries = {k: digest(p) for k, p in programs.items()}
    with checked_image(programs["player"], binaries["player"], out / "player-check.json"), \
            checked_image(cli, digest(cli), out / "cli-check.json"):
        startup.capture(out / "load", programs["player"], cli)
    runs = {}
    for kind, count, name in protocol():
        print(name, count, flush=True)
        key = "window" if kind == "window" else "render"
        exe = programs[key]
        with tempfile.TemporaryDirectory(prefix="xgc-s1-") as tmp:
            env = dict(os.environ, XGC_S1_ASSET_ROOT=tmp, XGC_S1_INSTANCES=str(count))
            for var in ("XGC_S1_GPU_TIMESTAMPS", "XGC_S1_RGBA8_OUT"):
                env.pop(var, None)
            path = out / name
            with checked_image(exe, binaries[key], out / f"{name}.image-check.json"):
                sample(path, exe, kind, count, env)
            fixture, = Path(tmp).glob("*/assets-*")
            images = {}
            if kind in ("cpu", "gpu"):
                for label in IMAGES:
                    data = (Path(tmp) / f"frame.{label}").read_bytes()
                    ref = out / f"{count}-{label}.rgba8"
                    if not ref.exists():
                        ref.write_bytes(data)
                    require(data == ref.read_bytes(), f"{name} 的 {label} 对照图不同")
                    images[label] = sha(data)
            runs[name] = dict(log_sha256=digest(path), fixture=fixture.name,
                              materials=startup.materials(fixture), images=images)
    require(binaries == {k: digest(p) for k, p in programs.items()}, "采集结束时程序改变")
    inputs = {p.relative_to(out).as_posix(): digest(p) for p in (out / "load").rglob("*") if p.is_file()}
    receipt = dict(binaries=binaries, runs=runs, load=inputs)
    (out / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf8")


def distribution(record, label):
    # Rust 序列化的毫秒数来自 Duration。只容许浮点表示误差，按整数纳秒复核各段。
    raw = record["samples"]
    require(len(raw) == SAMPLES and all(type(x) in (float, int) and math.isfinite(x) and x > 0
                                       for x in raw), f"{label} 样本缺失或无效")
    values = [round(x * 1e6) for x in raw]
    require(min(values) > 0 and all(abs(x * 1e6 - n) < 0.0001 for x, n in zip(raw, values)),
            f"{label} 纳秒精度异常")
    for field, p in (("min", 1), ("p50", 50), ("p95", 95), ("p99", 99), ("max", 100)):
        require(abs(record[field] * 1e6 - percentile(values, p)) < 0.0001, f"{label} {field} 不符")
    return values


def timings(row, kind):
    data = {k: distribution(row["ms"][k], k) for k in (CPU, WAIT, WALL, "cpu_draw_list_extract")}
    require([a + b for a, b in zip(data[CPU], data[WAIT])] == data[WALL], "CPU 逐帧区间不闭合")
    gpu = row["gpu"]
    if kind == "cpu":
        require(gpu is None, "CPU 进程开启了时间戳")
        return {"cpu": percentile(data[CPU], 99)}
    require(gpu and gpu["passes_per_frame"] == 7 and set(gpu["pass_ms"]) == set(PASSES)
            and 0 < gpu["timestamp_period_ns"] < math.inf, "GPU 时间戳或七通道不完整")
    channels = [distribution(gpu["pass_ms"][key], key) for key in PASSES]
    totals = distribution(gpu["pass_sum_ms"], "GPU 合计")
    spans = distribution(gpu["first_begin_to_last_end_ms"], "GPU 跨度")
    check_passes(gpu["offsets_ns"], channels, totals, spans)
    return {"gpu_sum": percentile(totals, 99), "gpu_span": percentile(spans, 99)}


def inspect(text, kind, count, reference, adapter, pid):
    if kind == "memory":
        memory = json.loads(text)
        require(memory["pid"] == pid, "显存与渲染进程不符")
        text = "\n".join(memory["benchmark_log"])
    check_case(text, "static_city")
    row = json.loads(single(text, r"(?m)^S1_RESULT (.+)$"))
    require(row["adapter_info"] == adapter and row["adapter"]["device_type"] in
            ("DiscreteGpu", "IntegratedGpu"), "离屏进程与播放器设备不同")
    require((row["warmup"], row["samples"]) == (100, SAMPLES), "预热或采样不足")
    for key in ("workload", "submitted_instances", "draw_calls", "evidence"):
        require(row[key] == reference[key], f"{count} {key} 与静态城基线不一致")
    actual = row["memory"]
    allocations = actual["test_thread_allocation_samples"]
    require(len(allocations) == 3 and actual["process_peak_working_set_bytes_before_readback"] > 0,
            "缺少分配样本或工作集")
    for sample in [actual["cold_test_thread_allocations"], *allocations]:
        require(all(type(sample[k]) is int and sample[k] >= 0 for k in ("calls", "bytes")), "分配统计异常")
    metrics = timings(row, kind)
    if kind != "memory":
        return metrics
    peak = dedicated_peak(memory, VRAM_BUDGET, str(count))
    check_samples(memory, sum(row["ms"][WALL]["samples"]))
    return {"vram": peak}


def pixels(root, count, reference, expected):
    data = {label: (root / f"{count}-{label}.rgba8").read_bytes() for label in IMAGES}
    require(all(len(x) == 1920 * 1080 * 4 for x in data.values()), "画面尺寸错误")
    hashes = {label: sha(raw) for label, raw in data.items()}
    lit = data["lit"]
    require(hashes["lit"] == expected["sha256"] and frame_hash(lit) == reference["frame_rgba8_hash"],
            "静态城画面哈希不符")
    for key in ("shadow", "points"):
        # 按像素比较四个通道，不能把一个像素的三次颜色改变当作三个像素。
        pairs = zip(memoryview(lit).cast("I"), memoryview(data["no-" + key]).cast("I"))
        require(sum(a != b for a, b in pairs) == reference[key + "_changed_pixels"] > 0,
                f"{key} 灯光像素对照不符")
    return hashes


def load_files(folder):
    # 只遍历实际收据目录，避免按外部清单中提供的任意路径去读文件。
    def visit(path, prefix):
        for child in path.iterdir():
            name = prefix + child.name
            if child.is_dir():
                yield from visit(child, name + "/")
            else:
                yield name, sha(child.read_bytes())

    return dict(visit(folder, "load/"))


def check_budget(count, key, values):
    limits = {"cpu": 6_700_000, "gpu_sum": 11_000_000, "gpu_span": 11_000_000,
              "window_start_to_present": 6_700_000, "window_gpu_sum": 11_000_000,
              "window_gpu_span": 11_000_000, "vram": VRAM_BUDGET}
    require(len(values) == 5, f"{count} {key} 轮次不足")
    require(max(values) <= limits[key], f"{count} {key} 超预算 {values}")


def verify(root):
    receipt = json.loads((root / "receipt.json").read_bytes())
    binaries = receipt["binaries"]
    require(set(binaries) == {"render", "window", "player"} and len(set(binaries.values())) == 3
            and all(re.fullmatch("[0-9a-f]{64}", h) for h in binaries.values()), "程序摘要异常")
    require(receipt["load"] == load_files(root / "load"), "启动记录或文件摘要改变")
    adapter, materials, last = startup.verify(root / "load", binaries["player"])
    baseline = json.loads((HERE / "s1/evidence/s1-visibility-20261226.json").read_bytes())
    refs = {50000: baseline["runs"]["after50g"], 200000: baseline["runs"]["after1"]}
    images = {n: pixels(root, n, ref["evidence"], baseline["comparison"][str(n)]) for n, ref in refs.items()}
    require(set(receipt["runs"]) == {name for _, _, name in protocol()}, "缺少静态城进程")
    stats = {count: {} for count in refs}
    windows = []
    for kind, count, name in protocol():
        entry = receipt["runs"][name]
        raw = (root / name).read_bytes()
        text = raw.decode("utf8").replace("\r\n", "\n")
        fixture = single(text, r"S1_FIXTURE (assets-[1-9]\d*-[1-9]\d*)\b")
        _, pid, nonce = fixture.split("-")
        require(int(nonce) > last, f"{name} 重复或乱序")
        last = int(nonce)
        require(fixture == entry["fixture"] and entry["materials"] == materials,
                f"{name} 资产目录或材质不同")
        require(entry["images"] == (images[count] if kind in ("cpu", "gpu") else {}),
                f"{name} 灯光对照图不符")
        if kind == "window":
            check_case(text, "static_city_window")
            require(single(text, r"(?m)^S1_WINDOW .* adapter=(.+)$") == adapter, "实窗设备不同")
            result = window.verify(text, name, count, refs[count])
            windows.append(result)
            values = result["ms_p50_p95_p99"]
            metrics = {"window_" + k: round(values[k][2] * 1e6)
                       for k in ("start_to_present", "gpu_sum", "gpu_span")}
        else:
            metrics = inspect(text, kind, count, refs[count], adapter, int(pid))
        for metric, value in metrics.items():
            stats[count].setdefault(metric, []).append(value)
        require(sha(raw) == entry["log_sha256"], f"{name} 日志摘要不符")
    window.check_budget(windows)
    # 沿用两档既有严格门槛。保留五个 p99 和中位数，但不让中位数掩盖超限的单轮。
    for count, groups in stats.items():
        for key, values in groups.items():
            check_budget(count, key, values)
            divisor = 1 if key == "vram" else 1e6
            print(count, key, "B" if divisor == 1 else "ms", [v / divisor for v in values],
                  "median", statistics.median(values) / divisor)
    print("实窗帧数", sum(row["frames"] for row in windows),
          "超过下一次固定步期限", sum(row["missed_slots"] for row in windows))
    return stats


def review(path):
    if path.is_dir():
        return verify(path)
    with zipfile.ZipFile(path) as archive:
        require(len(archive.namelist()) == len(set(archive.namelist())), "归档存在重复文件")
        return verify(zipfile.Path(archive))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", nargs="?", type=Path, help="默认复核仓库收据")
    parser.add_argument("--capture", action="store_true", help="在全新目录采集并复核")
    args = parser.parse_args()
    if args.capture:
        if not args.path:
            parser.error("采集须指定新目录")
        capture(args.path.resolve())
    review(args.path or EVIDENCE)
