"""复核 S1 首帧提交对照。渲染入口的分配与计时不代替 cold.py 的读盘验收。"""

import argparse
import json
import math
import sys
from pathlib import Path
from statistics import median

# S1 和 S3 共用上一级的日志解析器。可见性基线仍由本目录维护。
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from cold import record


def verify(directory):
    reference = json.loads((HERE / "evidence/s1-visibility-20261226.json").read_text(encoding="utf8"))["runs"]

    def load(name, size, warmup):
        path = directory / name
        row = record(path, "S1_RESULT ")
        base = reference["after1" if size == 200000 else "after50g"]
        for key in ("adapter", "workload", "draw_calls", "submitted_instances", "evidence"):
            if row[key] != base[key]:
                raise ValueError(f"{name} 的 {key} 与离屏基线不一致")
        if (row["warmup"], row["samples"]) != (warmup, 20):
            raise ValueError(f"{name} 的预热或采样次数不符")
        return row

    for size in (50000, 200000):
        for stage in ("before", "after"):
            rows = [load(f"{stage}-{size}-{i}.log", size, 3) for i in range(1, 4)]
            allocations = [r["memory"]["cold_test_thread_allocations"] for r in rows]
            times = [r["ms"]["cold_renderer_entry_through_submit"] for r in rows]
            if not all(0 < t < math.inf for t in times):
                raise ValueError(f"{stage} {size} 首帧时间无效")
            print(f"{stage} {size} calls={median(a['calls'] for a in allocations)} "
                  f"bytes={median(a['bytes'] for a in allocations)} submit_ms={median(times):.4f}")

    # 冷启动对照只预热三帧。稳态 GPU 限值单独用预热百帧的进程判定。
    for i in range(1, 6):
        gpu = load(f"warm-{i}.log", 200000, 100)["gpu"]
        for key in ("pass_sum_ms", "first_begin_to_last_end_ms"):
            samples = gpu[key]["samples"]
            if (len(samples) != 20 or not all(0 < x <= 11 for x in samples)
                    or max(samples) != gpu[key]["p99"]):
                raise ValueError(f"第 {i} 轮 {key} 样本无效或 p99 超出 11 ms")
        print(f"warm {i} sum_ms={gpu['pass_sum_ms']['p99']:.4f} "
              f"span_ms={gpu['first_begin_to_last_end_ms']['p99']:.4f}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    verify(parser.parse_args().directory)
