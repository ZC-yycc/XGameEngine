"""无父链传播的 Release 对照。先跑三个基线进程，配对时交替执行两份程序。"""
import argparse
import json
import re
import subprocess
from pathlib import Path
from statistics import median

from parallel import digest


CASES = [(100000, False, 0, False), (50000, True, 0, False),
         (175000, False, 0, False), (175000, True, 0, False),
         (175000, True, 256, False), (50000, True, 1, False),
         (50000, True, 0, True)]
LINE = re.compile(r"grid count=(\d+) moving=(true|false) gap=(\d+) reuse=(true|false) "
                  r"changes=(\d+) hash=([0-9a-f]{16}) cold=(\d+) ns=(\[[^\n]+\])")


def parse(output):
    data = []
    for n, moving, gap, reuse, changes, world, cold, ns in LINE.findall(output):
        data.append(dict(count=int(n), moving=moving == "true", gap=int(gap), reuse=reuse == "true",
                         changes=int(changes), world=world, cold=int(cold), ns=json.loads(ns)))
    if len(data) != len(CASES):
        raise ValueError("缺少层级场景或重复输出")
    return data


def order(programs):
    if not 1 <= len(programs) <= 2 or len(set(programs.values())) != len(programs):
        raise ValueError("需要一份基线，或两份不同版本")
    for trial in range(1, 4 if len(programs) == 1 else 6):
        for name in (programs if trial % 2 else reversed(programs)):
            yield trial, name


def verify(path, programs, reference=None):
    trials = {side: [] for side in programs}
    records = map(json.loads, path.read_text(encoding="utf8").splitlines())
    for row, (i, name) in zip(records, order(programs), strict=True):
        if (row["round"], row["side"], row["binary"]) != (i, name, programs[name]):
            raise ValueError("轮次、顺序或程序摘要不符")
        cases = row["cases"]
        for data, spec in zip(cases, CASES, strict=True):
            if ((data["count"], data["moving"], data["gap"], data["reuse"]) != spec
                    or data["changes"] != 100 * spec[1] or not re.fullmatch("[0-9a-f]{16}", data["world"])
                    or len(data["ns"]) != 100
                    or not all(type(x) is int and x > 0 for x in [*data["ns"], data["cold"]])):
                raise ValueError("场景、变换列版本或层级耗时不符")
        worlds = [data["world"] for data in cases]
        if reference is None:
            reference = worlds
        if worlds != reference:
            raise ValueError("层级传播后的世界哈希变化")
        trials[name].append(cases)
    return trials


def report(trials, baseline, candidate):
    """每轮先取各自的分位数，再按同轮计算变化率。首帧包含建立拓扑缓存。"""
    for col, spec in enumerate(CASES):
        print(spec, end=" ")
        for label, pick in [("P50", lambda r: median(r["ns"])),
                            ("P99", lambda r: sorted(r["ns"])[98]), ("首帧", lambda r: r["cold"])]:
            a, b = [[pick(cases[col]) for cases in trials[side]] for side in (baseline, candidate)]
            diff = [(y/x - 1)*100 for x, y in zip(a, b, strict=True)]
            print(f"{label} {median(a):g}→{median(b):g} ns {median(diff):+.2f}% "
                  f"({sum(v < 0 for v in diff)}/{len(diff)})", end=" ")
        print()


def measure(path, baseline, candidate=None, reverse=False):
    if reverse and candidate is None:
        raise ValueError("交换先发顺序需要两份程序")
    sources = [baseline] if candidate is None else [baseline, candidate]
    files = {p.stem: p.resolve(strict=True) for p in (reversed(sources) if reverse else sources)}
    if len(files) != len(sources):
        raise ValueError("请用不同程序名")
    programs = {side: digest(exe) for side, exe in files.items()}
    with path.open("x", encoding="utf8", newline="\n") as out:
        for i, side in order(programs):
            exe = files[side]
            if programs[side] != digest(exe):
                raise ValueError("测试前程序摘要已变化")
            job = subprocess.run([exe, "--ignored", "--nocapture", "--test-threads=1",
                                  "--exact", "hierarchy_grid"], capture_output=True, text=True, timeout=240)
            if job.returncode or "1 passed" not in job.stdout or digest(exe) != programs[side]:
                raise ValueError((exe, job.stdout[-500:], job.stderr[-500:]))
            row = dict(binary=programs[side], round=i, side=side, cases=parse(job.stderr))
            print(json.dumps(row, separators=(",", ":")), file=out, flush=True)
    trials = verify(path, programs)
    if candidate:
        report(trials, baseline.stem, candidate.stem)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path, nargs="?")
    parser.add_argument("--reverse", action="store_true", help="奇数轮由候选先执行")
    opts = parser.parse_args()
    measure(opts.path, opts.baseline, opts.candidate, opts.reverse)
