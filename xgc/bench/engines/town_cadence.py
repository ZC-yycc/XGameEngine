"""石廊实窗逐帧重算固定步采样、下一次重绘截止和重复画面。"""
import argparse
import json
from collections import Counter
from math import ceil
from pathlib import Path
from statistics import median

import cell_route
import cell_town
import town_reuse
import town_window


def cadence(run, delayed, corrected):
    trace = run["cadence"]
    step = trace["steps_ns"]
    if trace["delayed"] != delayed or not 16_666_660 <= step <= 16_666_670:
        raise ValueError("压力档或固定步长错误")
    rows = trace["rows"]
    frames = run["frames"]
    carry, next_delay = 0, 12
    early, timers, requests, samples, delays = [], [], [], [], []
    injected = repeated = early_repeats = untimed = 0
    for i, (f, parts, row) in enumerate(zip(frames, run["stages"], rows, strict=True)):
        start, end, a, b = f[:4]
        timer, request, tick, wait, due, delay = row
        if min(row) < 0 or not start+delay+parts[0] <= tick <= end:
            raise ValueError(f"第 {i} 帧取图顺序错误")
        if delayed and a >= next_delay:
            if not delay:
                raise ValueError("遗漏等待注入")
            next_delay += 24
            delays.append(delay)
        elif delay:
            raise ValueError("额外的等待注入")
        elapsed = tick-rows[i-1][2] if i else 0
        count, carry = divmod(min(carry+elapsed, 4*step), step)
        if b-a != count or wait != step-carry:
            raise ValueError(f"第 {i} 帧固定步或剩余时间错误")
        error = tick + wait - due
        if corrected:
            if error != 0:
                raise ValueError(f"第 {i} 帧定时提前 {error} ns")
        elif not parts[0]+delay <= error <= tick-start:
            raise ValueError(f"第 {i} 帧原始截止与取图起点不符")
        if not i:
            continue
        prev = rows[i-1]
        target = prev[2]+prev[3]
        if timer:
            if not frames[i-1][1] <= timer <= start:
                raise ValueError("定时唤醒越出重绘间隔")
            timers.append(timer-prev[4])
        if request:
            if not max(frames[i-1][1], prev[4]) <= request <= start:
                raise ValueError("重绘请求早于截止或晚于重绘")
            requests.append(request-target)
        else:
            untimed += 1
        samples.append(tick-target)
        early.append(error)
        if prev[5]:
            injected += a == b
        if a == b:
            repeated += 1
            early_repeats += request != 0 and request < target
    if delayed and len(delays) != 52:
        raise ValueError("压力位置数量异常")
    def ms(xs):
        return [round(v/1e6, 5) for v in (median(xs), sorted(xs)[ceil(.99*len(xs))-1], max(xs))] if xs else []
    return dict(repeated=repeated, early_repeats=early_repeats, repeat_after_delay=injected,
                too_early=sum(v < 0 for v in requests), no_request=untimed, wakes=len(timers),
                offset_ms=ms(early), wake_ms=ms(timers), request_ms=ms(requests),
                sample_ms=ms(samples), delay_ms=ms(delays))


def schedule():
    for i in range(5):
        for mode in (("normal", "delay") if i % 2 == 0 else ("delay", "normal")):
            for j in range(2):
                yield mode, i, ("before", "after")[(i+j) % 2]


def capture(programs, package, root):
    root.mkdir()

    def hashes():
        return dict(archive=cell_town.digest(package),
                    **{k: cell_town.digest(v) for k, v in programs.items()})

    start = hashes()
    trials = []
    for mode, i, name in schedule():
        run = town_window.play(programs[name], package, root / f"{mode}-{name}-{i}", cadence=mode)
        trials.append(dict(mode=mode, iteration=i, version=name, run=run))
        stats = town_window.summary(run)
        print(mode, i, name, stats["repeat"], stats["catchup"], stats["p99_ms"], flush=True)
    if hashes() != start:
        raise ValueError("程序或独立包发生变化")
    return dict(sha256=start, trials=trials)


def verify(data):
    groups = {"normal": [], "delay": []}
    ref, seen = None, set()
    for expected, trial in zip(schedule(), data["trials"], strict=True):
        mode, version, run = trial["mode"], trial["version"], trial["run"]
        if (mode, trial["iteration"], version) != expected:
            raise ValueError("档位或执行顺序不符")
        check = run["gpu"], run["state"], run["cells"]["bytes_read"]
        ref = ref or check
        series = tuple(tuple(f[:2]) for f in run["frames"])
        if check != ref or series in seen:
            raise ValueError("跨档状态错误或重复计时")
        seen.add(series)
        groups[mode].append(trial)
    results = {}
    for mode, trials in groups.items():
        summaries = town_reuse.verify_window(dict(sha256=data["sha256"], trials=trials))
        for t in trials:
            version = t["version"]
            row = summaries[version][t["iteration"]]
            row["timing"] = cadence(t["run"], mode == "delay", version == "after")
            if row["timing"]["repeated"] != row["repeat"]:
                raise ValueError("重复帧计数不符")
        results[mode] = summaries
    return results


def route_crossings():
    # 共用一米路线。脚本从第一个位置起每隔八米采样，完成步数从 1 开始。
    return {1 + (m+7)//8 for m, *_ in cell_route.STEPS[1:]}


def matched_tail(trials):
    """每轮先取最长 1% 的相邻返回间隔，再按同一对模拟步找其他轮的对照。"""
    rows = []
    for trial in trials:
        if trial["mode"] != "normal" or trial["version"] != "after":
            continue
        frames, stages = trial["run"]["frames"], trial["run"]["stages"]
        row = []
        for i in range(1, len(frames)):
            start, end, a, b = frames[i][:4]
            prev = frames[i-1]
            times = end-prev[1], start-prev[0], *stages[i], stages[i-1][2]
            row.append(((a, b), times))
        rows.append(row)
    if len(rows) != 5:
        raise ValueError("需要五轮修正后的正常实窗")
    # 同一轮的同一次推进最多出现一次。重复画面进入慢帧排序，单列为不可配对。
    maps = [{k: t for k, t in row if k[0] < k[1]} for row in rows]
    cross = route_crossings()
    counts = Counter()
    tail, control = [], []
    missing = fewer = 0
    for i, row in enumerate(rows):
        for key, times in sorted(row, key=lambda entry: -entry[1][0])[:ceil(len(row)/100)]:
            peers = [m[key] for j, m in enumerate(maps) if i != j and key in m]
            if len(peers) < 3:
                missing += 1
                continue
            fewer += len(peers) < 4
            tail.append(times)
            control.append(tuple(map(median, zip(*peers))))
            counts[key[1]] += 1

    def ms(rows):
        return [round(median(xs)/1e6, 4) for xs in zip(*rows)]

    return dict(total=sum(map(len, rows)), paired=len(tail), missing=missing, three=fewer,
                crossing=sum(counts[s] for s in cross), following=sum(counts[s+1] for s in cross),
                unique=len(counts), repeated=sorted(s for s, n in counts.items() if n > 1),
                slower=[sum(x > y for x, y in zip(a, b)) for a, b in zip(zip(*tail), zip(*control))],
                tail_ms=ms(tail), control_ms=ms(control))


def report(data):
    for mode, groups in verify(data).items():
        for version, samples in groups.items():
            print(mode, version)
            for s in samples:
                print(s["repeat"], s["catchup"], *s["p99_ms"], s["max_ms"], s["timing"])
        for i, title in ((0, "相邻返回"), (1, "画面推进"), (3, "取图"), (5, "场景绘制")):
            a, b = [[x["p99_ms"][i] for x in groups[name]] for name in ("before", "after")]
            print(mode, title, "P99 中位数、配对变化百分比和下降轮数", median(a), median(b),
                  town_reuse.comparison(a, b))
    print("修正版正常档最长 1% 同步数配对", matched_tail(data["trials"]))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("output", type=Path)
    for name in ("package", "before", "after"):
        p.add_argument("--"+name, type=Path)
    args = p.parse_args()
    if args.package:
        exes = {k: getattr(args, k).resolve() for k in ("before", "after")}
        result = capture(exes, args.package.resolve(), args.output.resolve().with_suffix(".work"))
        with args.output.open("x", encoding="utf8") as out:
            out.write(json.dumps(result, separators=(",", ":"))+"\n")
    report(json.loads(args.output.read_text(encoding="utf8")))
