"""跨区纹理和表面程序。逐帧保留模拟、提交、等待及完整往返的画面和驻留数据。"""
import argparse
from hashlib import sha256
import json
from math import ceil
import os
from pathlib import Path
from statistics import median
import subprocess

from cell_packages import peak

FRAMES = (1, 25, 41, 80, 209, 273, 481, 561, 769, 897, 1105, 1249)


def order():
    for i in range(5):
        for j, source in enumerate(("native", "archive")):
            for k in range(2):
                yield source, i, ("before", "after")[(i + j + k) % 2]


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def capture(project, package, programs, home, schedule=order):
    home.mkdir()

    def hashes():
        files = sorted(p for p in project.rglob("*") if p.is_file())
        native = {p.relative_to(project).as_posix(): digest(p) for p in files}
        return dict(native=sha256(json.dumps(native).encode()).hexdigest(), archive=digest(package),
                    **{k: digest(p) for k, p in programs.items()})

    start = hashes()
    trials = []
    for source, iteration, version in schedule():
        target = home / f"{source}-{iteration}-{version}"
        data = project if source == "native" else package
        env = dict(os.environ, XGC_TOWN=str(data), XGC_IMAGES=str(target),
                   XGC_THREADS="1", RUST_TEST_THREADS="1", XGC_STEPS="1249",
                   LOCALAPPDATA=str(target.with_suffix(".profile")))
        cmd = [programs[version], "--ignored", "--exact", "view::town::travel", "--nocapture"]
        with subprocess.Popen(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as proc:
            try:
                log = proc.communicate(timeout=180)[0]
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.communicate()
                raise
            if proc.returncode or b"1 passed" not in log:
                raise RuntimeError(log.decode("utf8", errors="replace")[-2000:])
            trial = json.loads((target / "run.json").read_text(encoding="utf8"))
            trial.update(source=source, iteration=iteration, version=version, peak_ws=peak(proc))
        trials.append(trial)
        print(source, iteration, version, f"{sum(trial['rows'][24])/1e6:.3f} ms", flush=True)
    if hashes() != start:
        raise ValueError("测量期间程序或项目有变化")
    return dict(sha256=start, trials=trials)


def verify(data, schedule=order, lazy="before"):
    stamps = data["sha256"]
    if stamps["before"] == stamps["after"] or not all(len(stamps[k]) == 64 for k in
                                                      ("before", "after", "native", "archive")):
        raise ValueError("程序或项目摘要异常")
    ref, series, groups = None, set(), {}
    for expected, t in zip(schedule(), data["trials"], strict=True):
        key = t["source"], t["iteration"], t["version"]
        if key != expected:
            raise ValueError("配对顺序错误")
        source, _, version = key
        rows, cells = t["rows"], t["cells"]
        if len(rows) != 1249 or not all(len(r) == 3 and min(r) >= 0 and sum(r) > 0 for r in rows):
            raise ValueError("分段时间错误")
        times = tuple(map(tuple, rows))
        if times in series:
            raise ValueError("重复计时")
        series.add(times)
        if [cells[k] for k in ("jobs", "activated", "unloaded", "failures", "canceled", "stale")] != [
                243, 243, 234, 0, 0, 0] or cells["peak_source_bytes"] > 2 << 20 or cells["peak_slots"] > 12:
            raise ValueError("分区工作量或预算错误")
        if source == "native" and cells["lock_wait_ns"]:
            raise ValueError("原生工程不应等包锁")
        if len(t["surfaces"]) != 2:
            raise ValueError("材质更新次数异常")
        for index, (step, builds, stats, size) in enumerate(t["surfaces"]):
            compiled = index == 0 or version == lazy
            if (step, builds, size) != ((1, 25)[index], 1 + int(index == 1 and compiled), 1048572 * (index + 1)):
                raise ValueError("管线创建或纹理驻留错误")
            if bool(stats["pipeline_us"]) != compiled or stats["decoded_layers"] != 3 or (
                stats["uploaded_bytes"] != 786432 or stats["copied_layers"] != index * 3
            ):
                raise ValueError("编译和上传工作量错误")
        trip = t["travel"]
        for step, row in zip(FRAMES, trip, strict=True):
            models = 6 if step == 1 else 7
            draws = 7 if step in (25, 41) else 6
            if row[0] != step or len(row[4]) != 64 or row[5:7] != [models, models] or (
                row[8:] != [1152, draws, 4, 4 * draws]
            ):
                raise ValueError(f"第 {step} 步模型、主视图或阴影不符")
        if trip[0][1:5] != trip[-1][1:5] or trip[7][1:5] != trip[-2][1:5]:
            raise ValueError("回访状态或像素有变化")
        same = t["adapter"], trip, cells["bytes_read"]
        ref = ref or same
        if same != ref:
            raise ValueError(f"{key} 设备、画面、状态或工作量不一致")
        groups.setdefault((source, version), []).append(t)
    return groups


def measures(t):
    totals = [sum(r) for r in t["rows"]]
    drive = totals[1:]
    return [t["load_ns"] + totals[0], totals[24], totals[25], totals[40], max(drive),
            sorted(drive)[ceil(len(drive)*0.99)-1], sum(drive), sum(r * 60 > 10**9 for r in drive)]


def report(data):
    groups = verify(data)
    print("来源 版本 首帧 新区 首见 过渡 回路最慢 P99 累计 ms 超期帧 峰值MiB")
    for (source, version), trials in groups.items():
        print(source, version)
        for trial in trials:
            *times, late = measures(trial)
            print(" ".join(f"{t/1e6:.4f}" for t in times), late, round((trial["peak_ws"] or 0)/2**20, 2))
        print("跨区中位数", median(measures(t)[1] for t in trials)/1e6)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("output", type=Path)
    for name in ("project", "package", "before", "after"):
        p.add_argument("--"+name, type=Path)
    a = p.parse_args()
    if a.project:
        result = capture(a.project.resolve(), a.package.resolve(),
                         dict(before=a.before.resolve(), after=a.after.resolve()),
                         a.output.resolve().with_suffix(".work"))
        with a.output.open("x", encoding="utf8") as out:
            out.write(json.dumps(result, separators=(",", ":"))+"\n")
    report(json.loads(a.output.read_text(encoding="utf8")))
