"""核对 S5 GPU pass 时间戳和窗口 present 计量。"""

import argparse
import csv
import json
from pathlib import Path


def percentile(values, rank):
    values = sorted(values)
    return values[(len(values) * rank + 99) // 100 - 1]


def distribution(values):
    ordered = sorted(values)
    return dict(samples=len(ordered), max_ms=ordered[-1] / 1e6,
                **{f"p{p}_ms": ordered[(len(ordered) * p + 99) // 100 - 1] / 1e6 for p in (50, 95, 99)})


def read_rows(path):
    with path.open(encoding="utf8", newline="") as stream:
        return list(csv.DictReader(stream, delimiter="\t"))


def verify(run, window):
    return verify_tables(read_rows(run / "gpu.tsv"),
                         read_rows(run / "present.tsv") if window else None,
                         read_rows(run / "frames.tsv"))


TAIL = {"readback_end_ns", "checkpoint_end_ns", "gpu_finish_ns", "gpu_begin_ns", "writer_ns"}


def later_gap(present, frames, first_draw):
    """从首次可见之后取最长相邻呈现间隔，单列预取，避免它与提交重复计时。"""
    def interval(step):
        return int(present[step]["end_ns"]) - int(present[step - 1]["end_ns"])

    step = max(range(first_draw + 1, len(frames)), key=interval)
    before, now, frame = present[step - 1], present[step], frames[step]
    # 全部使用主线程时钟。上一帧异步日志写入、GPU 时间戳与这段时间重叠。
    submit = int(frame["step_to_submit_ns"])
    wait = int(frame["prefetch_wait_ns"])
    step_start = int(now["readback_end_ns"]) - int(frame["step_to_readback_ns"])
    display = {k: int(now[k + "_ns"]) for k in ("acquire", "compose_submit", "present")}
    parts = dict(
        previous_readback=int(before["readback_end_ns"]) - int(before["end_ns"]),
        previous_checkpoint=int(before["checkpoint_end_ns"]) - int(before["readback_end_ns"]),
        between_frames=int(now["start_ns"]) - int(before["checkpoint_end_ns"]),
        before_step=step_start - int(now["start_ns"]),
        prefetch=wait, other_submit=submit - wait, **display,
        remainder=int(now["end_ns"]) - step_start - submit - sum(display.values()),
    )
    assert min(parts.values()) >= 0 and sum(parts.values()) == interval(step)
    return dict(step=step, zone=int(frame["zone"]) if frame["zone"] else None,
                phase=frame["phase"], ns=interval(step), parts_ns=parts)


def check_tail(present, frames, worst):
    """分段以同一份主线程时钟为准。写线程的并发耗时不能加到呈现间隔。"""
    assert len(frames) == len(present)
    first_draw = next(i for i, frame in enumerate(frames) if int(frame["draws"]))
    waits, tails, starts, finishes, writes = [], [], [], [], []
    previous = None
    for step, (row, frame) in enumerate(zip(present, frames)):
        assert TAIL <= row.keys() and "prefetch_wait_ns" in frame, step
        start, end = int(row["start_ns"]), int(row["end_ns"])
        readback, done = int(row["readback_end_ns"]), int(row["checkpoint_end_ns"])
        begin, finish, writer = (int(row[k]) for k in ("gpu_begin_ns", "gpu_finish_ns", "writer_ns"))
        wait = int(frame["prefetch_wait_ns"])
        assert end <= readback <= done, step
        # 同一时钟上从回读结束倒推固定步入口。窗口事件泵在入口前，不能占用提交与取帧的时间。
        step_start = readback - int(frame["step_to_readback_ns"])
        display = sum(int(row[k]) for k in ("acquire_ns", "compose_submit_ns", "present_ns"))
        assert start <= step_start <= end - display - int(frame["step_to_submit_ns"]), step
        if previous is not None:
            assert previous + begin <= start, step
        assert min(begin, finish, writer) >= 0 and finish <= done - readback, step
        last = step == len(present) - 1
        assert bool(begin) == (step % 120 == 0), step
        assert bool(finish) == (last or (step+1) % 120 == 0), step
        assert bool(writer) == (last or step in (0, first_draw) or (step+1) % 60 == 0), step
        previous = done
        waits.append(wait)
        tails.append(done - readback)
        starts.append(begin)
        finishes.append(finish)
        writes.append(writer)
    return dict(
        prefetch_wait_max_ms=max(waits) / 1e6,
        prefetch_wait_above_4ms=sum(wait > 4_000_000 for wait in waits),
        checkpoint_max_ms=max(tails) / 1e6,
        gpu_begin_max_ms=max(starts) / 1e6, gpu_finish_max_ms=max(finishes) / 1e6,
        writer_max_ms=max(writes) / 1e6, writer_total_ms=sum(writes) / 1e6,
        last_checkpoint_ms=previous / 1e6,
        gap_prefetch_wait_ms=waits[worst] / 1e6,
        gap_previous_checkpoint_ms=tails[worst - 1] / 1e6,
        later_gap=later_gap(present, frames, first_draw),
    )


STAGES = ("prefetch_queue_ns", "prefetch_read_ns", "prefetch_decode_ns",
          "prefetch_upload_ns", "prefetch_other_ns")


def wait_breakdown(frames):
    # 一次只等一个可见模型，多个等待也不能让各阶段相加超过本帧等待。
    # 历史归档只提供总量，不为缺失的分段补零。
    if not frames or not any(key in row for row in frames for key in STAGES):
        return {}
    totals = dict.fromkeys(STAGES, 0)
    longest = None
    for step, frame in enumerate(frames):
        assert all(k in frame for k in STAGES) and "prefetch_wait_ns" in frame, step
        parts = {key: int(frame[key]) for key in STAGES}
        wait = int(frame["prefetch_wait_ns"])
        assert min(parts.values()) >= 0 and sum(parts.values()) == wait, step
        for key, value in parts.items():
            totals[key] += value
        if wait and (longest is None or wait > longest["wait_ns"]):
            longest = dict(step=step, wait_ns=wait, **parts)
    return dict(wait_totals_ns=totals, longest_wait=longest)


def verify_tables(gpu, present, frames=None):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    window = present is not None
    stride = 3 if window else 2
    assert len(gpu) == 3600 * stride
    if frames is not None:
        assert len(frames) == 3600
    spans = []
    sums = []
    by_pass = {}
    for step in range(3600):
        # 时间戳按命令录制顺序落表。逐步检查通道和帧号，整张表的名字集合无法检出串帧。
        rows = gpu[step * stride:(step + 1) * stride]
        assert all(int(row["step"]) == step for row in rows), step
        scene = rows[0]["pass"]
        if frames is not None:
            drawn = int(frames[step]["draws"])
            # 等模型属于场景提交，离屏没有呈现表也要核对同一上限。
            if "prefetch_wait_ns" in frames[step]:
                wait = int(frames[step]["prefetch_wait_ns"])
                assert 0 <= wait <= int(frames[step]["render_to_submit_ns"]), step
                assert drawn or not wait, step
            assert scene == ("xgc-instanced-pass" if drawn else "xgc-clear-scene-pass"), step
        assert rows[1]["pass"] == "xgc-tone-map-pass", step
        if window:
            assert rows[2]["pass"] == "xgc-s5-window-pass", step
        starts = [int(row["begin_ns"]) for row in rows]
        ends = [int(row["end_ns"]) for row in rows]
        durations = [end - start for start, end in zip(starts, ends)]
        assert min(starts) >= 0 and min(durations) >= 0 and sum(durations) > 0, step
        spans.append(max(ends) - min(starts))
        sums.append(sum(durations))
        for row, ns in zip(rows, durations):
            by_pass.setdefault(row["pass"], []).append(ns)
    expected = {"xgc-clear-scene-pass", "xgc-instanced-pass", "xgc-tone-map-pass"}
    if window:
        expected.add("xgc-s5-window-pass")
    assert by_pass.keys() == expected
    result = {
        "steps": 3600,
        "passes_per_frame": 3 if window else 2,
        "gpu_passes": {
            label: dict(samples=len(ns), p50_ms=percentile(ns, 50) / 1e6,
                        p95_ms=percentile(ns, 95) / 1e6, p99_ms=percentile(ns, 99) / 1e6)
            for label, ns in by_pass.items()
        },
        "gpu_pass_budget_ms": 11.0,
    }
    result["latency"] = {"gpu_pass_sum": distribution(sums), "gpu_span": distribution(spans)}
    for name, fields in result["latency"].items():
        result.update({f"{name}_{key}": value for key, value in fields.items() if key != "samples"})
    assert result["gpu_pass_sum_p99_ms"] <= result["gpu_pass_budget_ms"]
    result.update(wait_breakdown(frames))
    if window:
        assert len(present) == 3600
        last = 0
        for step, row in enumerate(present):
            assert int(row["step"]) == step, step
            start, end = int(row["start_ns"]), int(row["end_ns"])
            assert last <= start < end, step
            costs = [int(row[k]) for k in ("acquire_ns", "compose_submit_ns", "present_ns")]
            assert min(costs) >= 0 and sum(costs) <= end - start, step
            # 这个夹具的取帧在场景提交之后，回读在 present 之后，下一帧等回读结束。
            if frames is not None:
                submit = int(frames[step]["step_to_submit_ns"])
                readback = int(frames[step]["step_to_readback_ns"])
                assert submit + sum(costs) <= min(end - start, readback), step
                if step + 1 < len(present):
                    assert start + readback <= int(present[step + 1]["start_ns"]), step
            last = end
        gaps = [
            int(present[i]["end_ns"]) - int(present[i - 1]["end_ns"])
            for i in range(1, len(present))
        ]
        # 间隔以相邻两次 present 返回为界。前段包含上一帧回读与检查点，
        # 后段才包括本帧场景提交。两段都计入总间隔，平手取时间最早的一帧。
        worst = gaps.index(max(gaps)) + 1
        start = int(present[worst]["start_ns"])
        before = start - int(present[worst - 1]["end_ns"])
        frame = int(present[worst]["end_ns"]) - start
        # 每 120 步切换一批时间戳。前后两种记录都能复核批次边界，到本帧开始为止。
        def before_start(i):
            return int(present[i]["start_ns"]) - int(present[i-1]["end_ns"])

        boundary = max(range(120, len(present), 120), key=before_start)
        if TAIL.intersection(present[0]) or (frames and "prefetch_wait_ns" in frames[0]):
            assert frames is not None
            result.update(check_tail(present, frames, worst))
        result["latency"]["present_gap"] = distribution(gaps)
        result["latency"]["start_to_present"] = distribution(
            int(row["end_ns"]) - int(row["start_ns"]) for row in present)
        result.update(
            present_frames=len(present),
            batch_before_start_max_step=boundary,
            batch_before_start_max_ms=before_start(boundary) / 1e6,
            present_gap_max_ms=gaps[worst - 1] / 1e6,
            present_gap_max_step=worst,
            gap_before_start_ms=before / 1e6,
            gap_start_to_end_ms=frame / 1e6,
            present_p99_ms=percentile(
                [int(row["present_ns"]) for row in present], 99
            )
            / 1e6,
            present_gap_p99_ms=result["latency"]["present_gap"]["p99_ms"],
            start_to_present_p99_ms=result["latency"]["start_to_present"]["p99_ms"],
        )
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("run", type=Path)
    parser.add_argument("--window", action="store_true")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    result = verify(args.run, args.window)
    text = json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    if args.output:
        args.output.write_text(text, encoding="utf8", newline="\n")
    print(text, end="")


if __name__ == "__main__":
    main()
