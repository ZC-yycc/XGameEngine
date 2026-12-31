"""两个构建交替运行相同的实窗场景。按固定步请求保存，逐次核对呈现和写入回执。"""
import argparse
import hashlib
import json
from math import ceil
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import tempfile

from save_phases import DISK, STAGES
from surface_report import compare

CASE = "window::display::save_window::presented_checkpoints"


def run(program, interval, parent):
    with tempfile.TemporaryDirectory(prefix="savewin-", dir=parent) as home:
        env = dict(os.environ, LOCALAPPDATA=home, XGC_SAVE_TRIAL=home,
                   XGC_SAVE_INTERVAL=str(interval))
        p = subprocess.run([program, "--ignored", "--exact", CASE, "--nocapture",
                            "--test-threads=1"], capture_output=True, env=env, timeout=55)
        if p.returncode or b"1 passed" not in p.stdout:
            raise RuntimeError((p.stdout + p.stderr).decode("utf8", errors="replace"))
        raw, = re.findall(rb"presented=(\{.+\})", p.stdout)
        sample = json.loads(raw)
        paths = list(Path(home).glob("XGC/Player/*/Saves/drive.sav"))
        slot, = paths
        assert slot.stat().st_size == sample["bytes"]
        assert sample["interval"] == interval
        return sample


def metrics(sample):
    interval = sample["interval"]
    frames = sample["frames"]
    assert interval in (3, 30) and sample["entities"] == 258
    assert sample["gpu"][2:] == [1280, 720]
    assert sample["bytes"] > 0 and len(bytes.fromhex(sample["digest"])) == 32
    previous, ended, pending, moved = 0, 0, False, 0
    saves, gaps, calls, movement, steps = [], [], [], [], []
    repeats = blocked = catchups = overlap = 0
    start = earliest = latest = 0
    for row, stages in zip(frames, sample["stages"], strict=True):
        begin, end, before, after, entering, leaving, success = row
        assert ended <= begin < end and previous == before
        assert pending == entering and 0 <= after - before <= 4
        assert len(stages) == 5 and min(stages) >= 0 and sum(stages) <= end - begin
        if leaving:
            assert not success
        expected = 60 + interval * len(saves)
        if expected < 360 and after >= expected:
            assert leaving and after == expected
            saves.append(after)
            # 快照在 tick 内捕获，以实测的取帧、渲染和界面用时夹住它的起点。
            if len(saves) == 1:
                start = end
            earliest, latest = begin + stages[0], end - sum(stages[2:])
        if 60 <= before < 360:
            gaps.append(end - ended)
            calls.append(end - begin)
            steps.append(stages[1])
            repeats += int(after == before)
            blocked += int(entering and leaving and after == before)
            overlap += int(entering and leaving and after > before and after != expected)
            catchups += int(after - before > 1)
            if after > before:
                movement.append(end - moved)
        if after > before:
            moved = end
        previous, ended, pending = after, end, leaving
    assert previous >= 360 and saves == list(range(60, 360, interval))
    assert frames[-1][6] != pending
    assert sum(movement) == sum(gaps)
    writes = sample["writes"]
    assert len(writes) == len(saves) and writes[-1]["write"]["bytes"] == sample["bytes"]
    for t in writes:
        file = t["write"]
        assert file["replaced"] and file["bytes"] > 0
        times = [(file if k in DISK else t)[k + "_ns"] for k in STAGES]
        assert all(type(v) is int and v >= 0 for v in times)
        assert 0 < sum(times) <= t["total_ns"] <= frames[-1][1]

    # 窗口达标与末次写完取较晚时刻。此处不含退出、销毁设备或脚本读取验证。
    assert start > 0 and earliest <= latest and ended - start == sum(gaps)
    final = writes[-1]["total_ns"]
    assert pending or earliest + final <= ended

    def p99(values):
        return sorted(values)[ceil(len(values) * .99) - 1] / 1e6

    return dict(draws=len(gaps), repeated=repeats, pending=blocked, overlap=overlap,
                catchup=catchups, gap_p99=p99(gaps), gap_max=max(gaps) / 1e6,
                gap_over25=sum(v > 25_000_000 for v in gaps), draw_p99=p99(calls),
                movement_p99=p99(movement), movement_max=max(movement) / 1e6,
                step_p99=p99(steps), step_max=max(steps) / 1e6,
                disk_p99=p99([w["total_ns"] for w in writes]),
                sync_p99=p99([w["write"]["sync_ns"] for w in writes]),
                elapsed_ms=sum(gaps) / 1e6,
                ready_min_ms=(max(ended, earliest + final) - start) / 1e6,
                ready_max_ms=(max(ended, latest + final) - start) / 1e6)


def movement_tail(sample):
    """取同一个 P99 推进区间，合计其间所有重绘的耗时，禁止相加各段独立 P99。"""
    spans = []
    total = [0] * 7
    last = 0
    for frame, stages in zip(sample["frames"], sample["stages"], strict=True):
        begin, end, before, after = frame[:4]
        if 60 <= before < 360:
            parts = (begin - last, *stages, end - begin - sum(stages))
            total = [a + b for a, b in zip(total, parts, strict=True)]
            if before < after:
                spans.append((sum(total), after, total))
                total = [0] * 7
        last = end
    length, step, parts = sorted(spans)[ceil(len(spans) * .99) - 1]
    keys = ("idle", "acquire", "tick", "scene", "overlay", "present", "other")
    return step, length / 1e6, {k: v / 1e6 for k, v in zip(keys, parts, strict=True)}


def order():
    for pair in range(5):
        for interval in ((3, 30) if pair % 2 else (30, 3)):
            for program in ((1, 0) if pair % 2 else (0, 1)):
                yield pair, interval, program


def verify(data):
    assert len(set(data["binaries"])) == len(data["binaries"]) == 2
    assert all(len(bytes.fromhex(h)) == 32 for h in data["binaries"])
    seen = set()
    end_states = {}
    results = {30: [[], []], 3: [[], []]}
    for expected, sample in zip(order(), data["runs"], strict=True):
        pair, interval, program = expected
        assert (sample["pair"], sample["interval"], sample["program"]) == expected
        assert sample["gpu"] == data["runs"][0]["gpu"]
        assert sample["volume"] == data["runs"][0]["volume"]
        assert end_states.setdefault(interval, sample["digest"]) == sample["digest"]
        times = tuple(row[1] for row in sample["frames"])
        assert times not in seen
        seen.add(times)
        results[interval][program].append(metrics(sample))
    assert end_states[3] != end_states[30]
    return results


def capture(programs, parent):
    def hashes():
        return [hashlib.sha256(p.read_bytes()).hexdigest() for p in programs]

    binaries = hashes()
    assert len(set(binaries)) == 2
    runs = []
    for pair, interval, program in order():
        row = run(programs[program].resolve(), interval, parent)
        row.update(pair=pair, program=program, volume=parent.drive)
        runs.append(row)
        print(pair, interval, program, metrics(row), flush=True)
    assert binaries == hashes()
    return dict(binaries=binaries, runs=runs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--programs", nargs=2, type=Path)
    parser.add_argument("--temp", action="store_true", help="把独立工程和槽位放在系统临时目录")
    args = parser.parse_args()
    if args.programs:
        if args.path.exists():
            parser.error("结果文件已存在")
        parent = Path(tempfile.gettempdir()) if args.temp else args.path.resolve().parent
        data = capture(args.programs, parent)
        with args.path.open("x", encoding="utf8") as out:
            print(json.dumps(data, separators=(",", ":")), file=out)
    else:
        data = json.loads(args.path.read_text(encoding="utf8"))
    groups = verify(data)
    print(data["runs"][0]["gpu"], data["runs"][0]["volume"])
    for row in data["runs"]:
        print("movement_p99_ms", row["pair"], row["interval"], row["program"], *movement_tail(row))
    for interval, variants in groups.items():
        for field in variants[0][0]:
            pairs = [(a[field], b[field]) for a, b in zip(*variants, strict=True)]
            change = compare(pairs) if all(a for a, _ in pairs) else ()
            print(interval, field, *map(median, zip(*pairs)), [round(x, 2) for x in change], pairs)


if __name__ == "__main__":
    main()
