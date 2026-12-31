"""分区进度实测。原样保留五个测试进程中每一次保存、回访和读档的墙钟时间。"""
import argparse
import hashlib
import json
from pathlib import Path
import re
from statistics import median
import subprocess


def samples(record):
    assert len(bytes.fromhex(record["binary"])) == 32
    runs = record["runs"]
    assert len(runs) == 5
    seen = set()
    for trial in runs:
        assert len(trial) == 100
        for row in trial:
            assert len(row) == 4 and all(type(v) is int and v > 0 for v in row)
        series = tuple(row[0] for row in trial)
        assert series not in seen
        seen.add(series)
        *times, sizes = zip(*trial, strict=True)
        # 模拟时间的十进制表示会变化。两条迁移、一次删除的槽位不应随回访增长。
        assert max(sizes) - min(sizes) < 16
        result = {"bytes": (min(sizes), max(sizes))}
        for key, values in zip(("save", "revisit", "load"), times, strict=True):
            us = sorted(v / 1000 for v in values)
            result[key] = (median(us), us[98], us[-1])
        yield result


def capture(exe):
    def digest():
        return hashlib.sha256(exe.read_bytes()).hexdigest()

    before = digest()
    trials = []
    for _ in range(5):
        run = subprocess.run([exe, "--ignored", "--exact", "persistence::profile_modified_journey",
                              "--nocapture", "--test-threads=1"], stdout=subprocess.PIPE,
                             stderr=subprocess.PIPE, check=False)
        if run.returncode or b"1 passed" not in run.stdout:
            raise RuntimeError((run.stdout + run.stderr).decode("utf8", errors="replace"))
        row, = re.findall(rb"journey_ns=(\[\[.*?\]\])", run.stdout)
        trials.append(json.loads(row))
    assert before == digest()
    return {"binary": before, "runs": trials}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--program", type=Path)
    args = parser.parse_args()
    if args.program and args.path.exists():
        parser.error("请为新实测指定空路径")
    record = capture(args.program.resolve()) if args.program else json.loads(
        args.path.read_text(encoding="utf8"))
    reports = list(samples(record))
    if args.program:
        with args.path.open("x", encoding="utf8") as f:
            print(json.dumps(record, separators=(",", ":")), file=f)
    print(record["binary"], "P50 / P99 / max us")
    for i, report in enumerate(reports, 1):
        print(i, report)


if __name__ == "__main__":
    main()
