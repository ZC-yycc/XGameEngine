"""同一山路交替运行独立进程。按实际触发的跨界步复算驻留、等待、提交与进程峰值。"""
import argparse
import ctypes
from hashlib import sha256
import json
from math import ceil
import os
from pathlib import Path
import re
from statistics import median
import subprocess

SOURCES = ("native", "directory", "archive")
THREADS = (1, 2, 4)


def order():
    for i in range(5):
        for k in range(3):
            for j in (range(3) if i % 2 == 0 else reversed(range(3))):
                yield i, THREADS[(i + j) % 3], SOURCES[(j + i + k) % 3]


def peak(process):
    # Windows PROCESS_MEMORY_COUNTERS，进程全程峰值含启动验包和装载。
    if os.name != "nt":
        return None

    class Counters(ctypes.Structure):
        _fields_ = [("cb", ctypes.c_uint32), ("faults", ctypes.c_uint32),
                    ("values", ctypes.c_size_t * 8)]

    info = Counters()
    info.cb = ctypes.sizeof(info)
    handle = ctypes.c_void_p(int(process._handle))
    if not ctypes.windll.psapi.GetProcessMemoryInfo(handle, ctypes.byref(info), info.cb):
        raise ctypes.WinError()
    return info.values[0]


def run(exe, root, workers, source):
    env = dict(os.environ, XGC_TRAIL=str(root / str(workers)), XGC_WORKERS=str(workers),
               XGC_TRIAL=source, RUST_TEST_THREADS="1")
    cmd = [exe, "--ignored", "--exact", "route::measure", "--nocapture"]
    with subprocess.Popen(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as proc:
        log = proc.communicate()[0]
        if proc.returncode or b"1 passed" not in log:
            raise RuntimeError(log.decode("utf8", errors="replace")[-2500:])
        if source == "setup":
            return
        row, = re.findall(rb"TRAIL (\{.+\})", log)
        return dict(json.loads(row), peak_ws=peak(proc))


def capture(exe, root, before):
    root.mkdir()
    cli = exe.parent.parent / ("xgc.exe" if os.name == "nt" else "xgc")
    programs = [exe] if before is None else [exe, before]

    def hashes():
        return [sha256(f.read_bytes()).hexdigest() for f in [*programs, cli]]

    initial = hashes()
    for n in THREADS:
        run(exe, root, n, "setup")
    groups = [dict(sha256=[h, initial[-1]], trials=[], offset_metres=0.1) for h in initial[:-1]]
    for index, (i, n, source) in enumerate(order()):
        sequence = list(zip(programs, groups))
        if index % 2 == 0:
            sequence.reverse()
        for position, (program, data) in enumerate(sequence):
            result = run(program, root, n, source)
            data["trials"].append(dict(result, position=position, iteration=i, workers=n, source=source))
    if initial != hashes():
        raise ValueError("运行期间测试或打包程序发生变化")
    return groups


def verify(data):
    groups = {}
    reference = None
    for actual, trial in zip(order(), data["trials"], strict=True):
        if tuple(trial[k] for k in ("iteration", "workers", "source")) != actual:
            raise ValueError("顺序或重复次数错误")
        s, rows = trial["stats"], trial["events"]
        if trial["steps"] != 1249 or len(rows) != 78 or s["jobs"] != 243:
            raise ValueError("山路未走完")
        same = (s["bytes_read"], [r[0] for r in rows])
        reference = reference or same
        if same != reference or not s["bytes_read"] or s["jobs"] != 9 + 3 * len(rows):
            raise ValueError("路线或读取量不一致")
        if s["failures"] or s["canceled"] or s["stale"] or s["peak_slots"] > 12 or (
            s["peak_entities"] > 1536 or s["peak_source_bytes"] > 1_600_000
        ):
            raise ValueError("分区读取失败或超预算")
        if s["lock_wait_ns"] > s["read_ns"] or (trial["source"] != "archive" and s["lock_wait_ns"]):
            raise ValueError("等待包文件锁的计时错误")
        if any(min(w, c) < 0 or w + c > elapsed for _, w, c, elapsed in rows):
            raise ValueError("跨界步计时不一致")
        if s["activated"] != 243 or s["unloaded"] != 234:
            raise ValueError("分区装卸次数不一致")
        groups.setdefault((trial["source"], trial["workers"]), []).append(trial)
    return groups


def paired(before, after):
    if before["sha256"][1] != after["sha256"][1] or before["sha256"][0] == after["sha256"][0]:
        raise ValueError("需要同一个打包程序和两个不同的运行时")
    verify(before)
    verify(after)
    samples = {}
    for i, (old, new) in enumerate(zip(before["trials"], after["trials"], strict=True)):
        if old["position"] != i % 2 or new["position"] != 1 - i % 2:
            raise ValueError("基线与候选没有交替执行")
        if old["stats"]["bytes_read"] != new["stats"]["bytes_read"]:
            raise ValueError("配对数据读取量不一致")
        for a, b in zip(old["events"], new["events"], strict=True):
            if a[0] != b[0]:
                raise ValueError("配对跨界步不同")
        samples.setdefault((old["source"], old["workers"]), []).append(
            (old["stats"]["commit_ns"], new["stats"]["commit_ns"]))
    return samples


def report(groups):
    print("来源 线程   整步P99 跨界P99 等待P99 提交P99 轮最差提交  锁累计  队列  读取  解码 ms   峰值MiB")
    for key, trials in sorted(groups.items()):
        def p99(t, column):
            a = sorted(r[column] for r in t["events"])
            return a[ceil(0.99 * len(a)) - 1]

        values = [median(t["step_p99_ns"] for t in trials)]
        values.extend(median(p99(t, k) for t in trials) for k in [3, 1, 2])
        values.append(max(p99(t, 2) for t in trials))
        values.extend(median(t["stats"][k] for t in trials)
                      for k in ("lock_wait_ns", "queue_ns", "read_ns", "decode_ns"))
        print(*key, *(f"{v / 1e6:.3f}" for v in values),
              round(max(t["peak_ws"] or 0 for t in trials) / (1 << 20), 2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("result", type=Path)
    parser.add_argument("--exe", type=Path)
    parser.add_argument("--before", type=Path, help="同一份文件上交替运行的基线程序")
    args = parser.parse_args()
    if args.exe:
        groups = capture(args.exe.resolve(), args.result.resolve().with_suffix(".work"),
                         args.before.resolve() if args.before else None)
        for data, path in zip(groups, [args.result, args.result.with_suffix(".before.json")]):
            verify(data)
            with path.open("x", encoding="utf8") as out:
                json.dump(data, out, separators=(",", ":"))
                out.write("\n")
    final = json.loads(args.result.read_text(encoding="utf8"))
    report(verify(final))
    prior = args.result.with_suffix(".before.json")
    if prior.is_file():
        samples = paired(json.loads(prior.read_text(encoding="utf8")), final)
        for key, pairs in sorted(samples.items()):
            print(*key, "单轮累计提交中位数 ms", *(round(median(col) / 1e6, 3) for col in zip(*pairs)))
