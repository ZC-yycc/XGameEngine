"""分解实窗调用线程时间。诊断进程记录首帧和预热，不替代独立的帧率对照。"""
import argparse
import json
import os
from unittest.mock import patch
from pathlib import Path
from statistics import median

from parallel import check_workers, digest
from run import PROGRAMS, plan, run
from stability import frame_stats
import window_shadows

WARM = 24
CASES = (plan(["200000d"], WARM, 1200) + plan(["100000s"], WARM, 1000)
         + window_shadows.plan(16128, 600))
COMMON = "update hierarchy acquire list visibility shadows prepare upload main finish present events".split()
MOVING = COMMON[:3] + ["mapping", "rigid", "clusters"] + COMMON[3:]


def read_points(path, key, frames):
    rows = [[] for _ in range(WARM + frames)]
    for frame, name, at in json.loads(path.read_text()):
        if not 0 <= frame < len(rows):
            raise ValueError(frame)
        rows[frame].append((name, at))
    # 数据表按阶段名称对齐。另存主绘制结束到开始取帧的间隔，可无损重建真实顺序。
    result, ready = [], []
    deferred = any(k == "ready" for row in rows for k, _ in row)
    for frame, row in enumerate(rows):
        expected = MOVING if frame and key.endswith("-1") else COMMON
        order = expected
        if deferred:
            order = expected[:2] + expected[3:-3] + ["ready", "acquire"] + expected[-3:]
        if [k for k, _ in row] != order:
            raise ValueError((key, frame, row))
        start, elapsed = 0, []
        for _, at in row:
            if type(at) is not int or at < start:
                raise ValueError((key, frame, row))
            elapsed.append(at - start)
            start = at
        if deferred:
            parts = dict(zip(order, elapsed, strict=True))
            ready.append(parts["ready"])
            parts["finish"] += parts.pop("ready")
            elapsed = [parts[k] for k in expected]
        result.append(elapsed)
    if deferred:
        return dict(phase_ns=result, pre_acquire_ns=ready)
    return dict(phase_ns=result)


def validate(row, *, threads=8):
    key = row["case"]
    times, steps = row["frame_us"], row["phase_ns"]
    check_workers(key, row["workers"], threads, len(times))
    if len(steps) != WARM + len(times) or row["draws"] != (3 if key.endswith("-3") else 1):
        raise ValueError(key)
    for i, values in enumerate(steps):
        expected = MOVING if i and key.endswith("-1") else COMMON
        if len(values) != len(expected) or min(values) < 0:
            raise ValueError((key, i))
    if "pre_acquire_ns" in row:
        if any(type(ns) is not int or not 0 <= ns <= phases[-3]
               for ns, phases in zip(row["pre_acquire_ns"], steps, strict=True)):
            raise ValueError("取帧前的收尾间隔无效")
    for values, frame, update in zip(steps[WARM:], times, row["update_us"], strict=True):
        # 帧时在下帧开始时取整，最后一个标记略早。更新列先读时钟再插标记。
        if not 0 <= update <= values[0] // 1000 or sum(values) // 1000 > frame:
            raise ValueError((key, frame, update, values))
    if any(row[k] != value for k, value in frame_stats(times).items()):
        raise ValueError(key)


def present_intervals_ns(row, *, threads=8):
    """同一进程相邻 present 返回标记的间隔下界。帧起点差截断到整微秒，误差小于 1 微秒。"""
    validate(row, threads=threads)
    offsets = [sum(phases[:-1]) for phases in row["phase_ns"][WARM:]]
    spans = [duration * 1000 + right - left for duration, left, right
             in zip(row["frame_us"][:-1], offsets[:-1], offsets[1:], strict=True)]
    if any(span <= 0 for span in spans):
        raise ValueError("窗口呈现标记没有递增")
    return spans

def summarize(row):
    key = row["case"]
    times = row["frame_us"]
    steps = row["phase_ns"][WARM:]
    labels = MOVING if key.endswith("-1") else COMMON
    print(key, "首帧至事件泵 ms", round(sum(row["phase_ns"][0]) / 1e6, 3),
          "超时", row["late"], "P99 us", row["p99_us"])
    tail = [d for t, d in zip(times, steps, strict=True) if t >= row["p99_us"]]
    for label, s, slow in zip(labels, zip(*steps), zip(*tail), strict=True):
        print(f"{label:12s} 中位 us {median(s)/1000:8.1f}  慢帧中位 us {median(slow)/1000:8.1f}")


def measure(root, exe, cases_plan=CASES, *, threads=8):
    if threads not in (1, 8):
        raise ValueError("实窗分段只测默认单线程和八线程")
    binary = digest(exe)
    PROGRAMS["xgc"] = exe.resolve()
    with patch.dict(os.environ, XGC_GRID_TRACE="1"):
        # 单线程必须走播放器默认值，避免显式设置掩盖默认值变化。
        report = run(root, "xgc", cases_plan, 300, None if threads == 1 else threads)
    if binary != digest(exe):
        raise ValueError(exe)
    cases = report.pop("cases")
    with (root / "samples.jsonl").open("x", encoding="utf-8", newline="\n") as out:
        def write(**row):
            print(json.dumps(row, separators=(",", ":")), file=out)
        write(binary=binary, plan=cases_plan, common=COMMON, moving=MOVING, **report)
        for key, sample in cases.items():
            lines = (root / f"{key}.csv").read_text().splitlines()
            dt, updates = zip(*(map(int, line.split(",")) for line in lines[1:]))
            uploaded = json.loads((root / f"{key}.uploads").read_text())
            data = dict(case=key, draws=sample["draws"], png_sha256=digest(root / f"{key}.png"),
                        setup_us=int(lines[0].split(",")[0]),
                        workers=json.loads((root / f"{key}.workers").read_text()),
                        frame_us=dt, update_us=updates, upload_bytes=uploaded,
                        **read_points(root / f"{key}.trace", key, len(dt)), **frame_stats(dt))
            validate(data, threads=threads)
            write(**data)
            summarize(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--threads", type=int, default=8, choices=(1, 8))
    args = parser.parse_args()
    measure(args.root, args.exe, threads=args.threads)
