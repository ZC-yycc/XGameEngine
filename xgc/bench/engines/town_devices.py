"""石廊实窗的线程、提交、通道时间戳和贴图事件。时间戳只在设备自己的时钟内比较。"""
from math import ceil, isfinite
from statistics import median

PASSES = ["xgc-shadow-pass"]*4 + [
    "xgc-instanced-pass", "xgc-sky-pass", "xgc-tone-map-pass", "xgc-fxaa-pass"]
CALLS = ["shadows", "main", "sky", "tone_map", "fxaa"]


def measure(run, tail, crossing):
    device = run["devices"]
    if not (isfinite(device["period_ns"]) and device["period_ns"] > 0):
        raise ValueError("无有效的时间戳周期")
    if device["pass_labels"] != PASSES or device["submit_labels"] != CALLS:
        raise ValueError("主视图或阴影录制顺序异常")
    if len(device["textures"]) != 2:
        raise ValueError("贴图事件缺失")
    for index, (at, size, stats) in enumerate(device["textures"]):
        if at != [0, crossing][index] or size != 1048572*(index+1) or (
            stats["decoded_layers"], stats["uploaded_bytes"], stats["copied_layers"]
        ) != (3, 786432, index*3) or bool(stats["pipeline_us"]) != (index == 0):
            raise ValueError("实窗贴图装入帧或工作量变化")
    rows, gaps = [], []
    previous = -1
    for parts, phases, thread, calls, passes in zip(
            run["stages"], run["scene_parts"], device["thread"], device["submit_ns"],
            device["pass_ns"], strict=True):
        if len(thread) != 3 or min(thread) < 0 or thread[0] == 0:
            raise ValueError("线程时钟错误")
        if len(calls) != 5 or min(calls) < 0 or (
                calls[0] > phases[2] or calls[1] > phases[5] or sum(calls[2:]) > phases[6]):
            raise ValueError("提交时间超出对应阶段")
        if len(passes) != 8 or any(a < 0 or b <= a for a, b in passes):
            raise ValueError("无效的 GPU 通道")
        start = min(x[0] for x in passes)
        if start <= previous:
            raise ValueError("设备帧顺序错误")
        previous = start
        span = max(x[1] for x in passes)-start
        shadow = max(x[1] for x in passes[:4])-min(x[0] for x in passes[:4])
        # 最终写交换链的 FXAA 在色调映射之后。保留可能的重叠，间隔不能算作 FXAA 着色时间。
        gaps.append(passes[7][0] - passes[6][1])
        # 周期数以百万计，时间以毫秒计，不把周期数换算为运行时间。
        rows.append([thread[0], sum(calls), span, shadow, *(b-a for a, b in passes[4:]), parts[2]])
    def summarize(sample, statistic):
        return [round(statistic(values)/1e6, 5) for values in zip(*sample)]
    slow_gpu = sorted(range(1, len(rows)), key=lambda i: -rows[i][2])[:len(tail)]
    return dict(median=summarize(rows[1:], median),
                p99=summarize(rows[1:], lambda xs: sorted(xs)[ceil(len(xs)*.99)-1]),
                tail=summarize([rows[i] for i in tail], median),
                crossing=[round(v/1e6, 5) for v in rows[crossing]],
                over_budget=sum(row[2]*60 > 10**9 for row in rows[1:]),
                gpu_tail=summarize([rows[i] + [gaps[i]] for i in slow_gpu], median),
                cpu_ms=round(sum(k+u for _, k, u in device["thread"][1:])/1e4, 4))
