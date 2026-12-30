"""串行实测或复核静态城 1080p 交换链。计量边界与离屏收据分开。"""

import argparse
import json
import os
import re
import subprocess
from collections import defaultdict
from pathlib import Path


CURRENT = Path(__file__).resolve().parent / "evidence" / "s1-lights-20261230.json"
VISIBILITY = CURRENT.with_name("s1-visibility-20261226.json")

ORDER = (50000, 200000, 200000, 50000) * 2 + (50000, 200000)
PASSES = ("csm0", "csm1", "csm2", "csm3", "instanced", "resolve", "tone", "window")
FRAMES = 240


def percentiles(values):
    ordered = sorted(values)
    return [ordered[(len(values) * rank + 99) // 100 - 1] / 1e6 for rank in (50, 95, 99)]


def verify(text, name, count, reference):

    def require(valid, reason):
        if not valid:
            raise ValueError(f"{name} 未通过{reason}")

    require("test result: ok. 1 passed; 0 failed" in text, "实窗测试")
    require("window=1920x1080 surface=" in text and "present_mode=Fifo" in text, "交换链规格")
    expected = reference["evidence"]
    require(f"S1_WINDOW instances={count} world={expected['world_state_hash']} "
            f"materials={[count // 8] * 8} points=8 packed_points={reference['workload']['packed_points_from_source']} msaa=4 shadow=2048 "
            f"warmup=100 frames={FRAMES} fixed_hz=60 " in text, "场景和固定步配置")
    require(re.search(r"device_type: (Discrete|Integrated)Gpu", text), "硬件设备")
    submitted = reference["submitted_instances"]
    require(f"S1_DRAWS main=1 sun=4 main_instances={submitted['main']} "
            f"sun_instances={submitted['directional_total']}\n" in text, "四级阴影和视口绘制")
    pixels = re.findall(r"^S1_PIXELS scene=(\w+) window=([0-9a-f]{16}) max_rgb_delta=(\d+)$",
                        text, re.MULTILINE)
    require(len(pixels) == 2 and pixels[0] == pixels[1] and int(pixels[0][2]) <= 1
            and pixels[0][0] == expected["frame_rgba8_hash"], "采样前后视口和交换链像素对照")
    rows = [list(map(int, line.split()[1:])) for line in text.splitlines()
            if line.startswith("S1_FRAME ")]
    require(len(rows) == FRAMES, "帧数")
    ns = defaultdict(list)
    last = 0
    for i, row in enumerate(rows):
        frame, start, acquire, begin, finish, compose, present, end, *ticks = row
        require(frame == i and len(ticks) == len(PASSES) * 2, f"第 {i} 帧序号及时间戳数量")
        deadline = round(i * 1e9 / 60)
        require(start + 1 >= deadline, f"第 {i} 帧固定步起点")
        require(last <= start and 0 < acquire <= begin - start and begin < finish
                and min(compose, present) > 0 and compose + present <= end - finish,
                f"第 {i} 帧主机时钟")
        if i:
            ns["gap"].append(end - last)
        last = end
        ns["render"].append(finish - begin)
        ns["acquire"].append(acquire)
        ns["compose_submit"].append(compose)
        ns["present"].append(present)
        ns["start_to_present"].append(end - start)
        ns["step_to_present"].append(end - deadline)
        for label, a, b in zip(PASSES, ticks[::2], ticks[1::2]):
            require(0 <= a < b, f"第 {i} 帧 {label} 设备时钟")
            ns[label].append(b - a)
        ns["gpu_sum"].append(sum(ticks[1::2]) - sum(ticks[::2]))
        ns["gpu_span"].append(max(ticks[1::2]) - min(ticks[::2]))
    ms = {key: percentiles(values) for key, values in ns.items()}
    return {
        "instances": count, "frames": len(rows), "window_hash": pixels[0][1],
        "elapsed_ms": last / 1e6, "missed_slots": sum(t * 60 > 1e9 for t in ns["step_to_present"]),
        "ms_p50_p95_p99": ms,
    }


def sample(path, exe, count, env):
    with path.open("xb") as out:
        subprocess.run(
            [exe.resolve(), "static_city_window", "--exact", "--ignored",
             "--nocapture", "--test-threads=1"], check=True, stdout=out,
            stderr=subprocess.STDOUT, env=dict(env, XGC_S1_INSTANCES=str(count)))


def check_budget(results):
    for i, result in enumerate(results, 1):
        ms = result["ms_p50_p95_p99"]
        if (result["elapsed_ms"] > FRAMES * 1000 / 60 or ms["start_to_present"][2] > 6.7
                or ms["gpu_sum"][2] > 11 or ms["gpu_span"][2] > 11):
            raise SystemExit(f"第 {i} 轮未达固定步吞吐或 CPU / GPU 预算")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--capture", type=Path, help="static_city_window 的 Release 测试可执行文件")
    parser.add_argument("--dec26", action="store_true", help="仅复核 12 月 26 日的可见性基准")
    args = parser.parse_args()
    if args.capture and args.dec26:
        parser.error("重新采集只能使用当前基准")
    if args.capture:
        args.directory.mkdir(parents=True, exist_ok=False)
    baseline = VISIBILITY if args.dec26 else CURRENT
    references = json.loads(baseline.read_text(encoding="utf8"))["runs"]
    results = []
    for i, count in enumerate(ORDER, 1):
        path = args.directory / f"run-{i}.log"
        if args.capture:
            sample(path, args.capture, count, os.environ)
        reference = references["after1" if count == 200000 else "after50g"]
        results.append(verify(path.read_text(encoding="utf8"), path.name, count, reference))
    print(json.dumps(results, indent=2))
    check_budget(results)


if __name__ == "__main__":
    main()
