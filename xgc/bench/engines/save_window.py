"""实窗测量。使用同一测试程序、真实固定步和 Fifo 呈现，独立用户目录。"""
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
    previous, ended, pending = 0, 0, False
    saves, gaps, calls = [], [], []
    repeats = blocked = catchups = 0
    for begin, end, before, after, entering, leaving, success in frames:
        assert ended <= begin < end and previous == before
        assert pending == entering and 0 <= after - before <= 4
        if leaving:
            assert not success
            if after > before:
                saves.append(after)
        if 60 <= before < 360:
            gaps.append(end - ended)
            calls.append(end - begin)
            repeats += int(after == before)
            blocked += int(entering and leaving and after == before)
            catchups += int(after - before > 1)
        previous, ended, pending = after, end, leaving
    assert previous >= 360 and saves == list(range(60, 360, interval))
    assert frames[-1][6] and not pending

    def p99(values):
        return sorted(values)[ceil(len(values) * .99) - 1] / 1e6

    return dict(draws=len(gaps), repeated=repeats, pending=blocked, catchup=catchups,
                gap_p99=p99(gaps), gap_max=max(gaps) / 1e6,
                gap_over25=sum(v > 25_000_000 for v in gaps),
                draw_p99=p99(calls), draw_max=max(calls) / 1e6,
                elapsed_ms=sum(gaps) / 1e6)


def verify(data):
    assert len(bytes.fromhex(data["binary"])) == 32 and len(data["runs"]) == 10
    seen = set()
    end_states = {}
    results = {30: [], 3: []}
    for i, sample in enumerate(data["runs"]):
        interval = (30, 3)[(i // 2 + i % 2) % 2]
        assert sample["interval"] == interval and sample["gpu"] == data["runs"][0]["gpu"]
        assert end_states.setdefault(interval, sample["digest"]) == sample["digest"]
        times = tuple(row[1] for row in sample["frames"])
        assert times not in seen
        seen.add(times)
        results[interval].append(metrics(sample))
    assert end_states[3] != end_states[30]
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--program", type=Path)
    args = parser.parse_args()
    if args.program:
        if args.path.exists():
            parser.error("结果文件已存在")
        exe = args.program.resolve()
        digest = hashlib.sha256(exe.read_bytes()).hexdigest()
        runs = []
        for pair in range(5):
            for interval in ((3, 30) if pair % 2 else (30, 3)):
                row = run(exe, interval, args.path.resolve().parent)
                runs.append(row)
                print(pair, interval, metrics(row), flush=True)
        assert digest == hashlib.sha256(exe.read_bytes()).hexdigest()
        data = dict(binary=digest, runs=runs)
        with args.path.open("x", encoding="utf8") as out:
            print(json.dumps(data, separators=(",", ":")), file=out)
    else:
        data = json.loads(args.path.read_text(encoding="utf8"))
    groups = verify(data)
    print(data["runs"][0]["gpu"])
    for field in groups[30][0]:
        pairs = [(a[field], b[field]) for a, b in zip(*groups.values(), strict=True)]
        change = compare(pairs) if all(a for a, _ in pairs) else ()
        print(field, *map(median, zip(*pairs)), [round(x, 2) for x in change], pairs)


if __name__ == "__main__":
    main()
