"""按 PID 采集的 WDDM 计数器。工作集与显存各取峰值，不要求同一时刻达到。"""


def dedicated_peak(row, budget, label):
    def require(condition):
        if not condition:
            raise ValueError(f"{label} 内存记录无效")

    require(row["counter"] == r"GPU Process Memory\Dedicated Usage")
    fields = ("pid", "duration_ms", "polls", "nonzero_polls", "max_poll_gap_ms",
              "peak_sampled_bytes", "budget_bytes")
    require(all(type(row[k]) is int and row[k] > 0 for k in fields))
    require(row["budget_bytes"] == budget)
    active = row["nonzero_polls"]
    changes = row["changes"]
    require(10 <= active <= row["polls"] and 0 < len(changes) <= row["polls"])
    last_ms, last_bytes = -1, None
    peak = positive = 0
    for point in changes:
        ms, value = point["elapsed_ms"], point["dedicated_bytes"]
        require(type(ms) is int and last_ms < ms <= row["duration_ms"])
        require(type(value) is int and value >= 0 and value != last_bytes)
        peak = max(peak, value)
        positive += value > 0
        last_ms, last_bytes = ms, value
    require(positive <= active and len(changes) - positive <= row["polls"] - active)
    require(changes[0]["elapsed_ms"] <= row["max_poll_gap_ms"] <= row["duration_ms"])
    require(last_ms <= row["polls"] * row["max_poll_gap_ms"] and peak == row["peak_sampled_bytes"])
    return peak


def combined_peak(row, inner, budget, label):
    peak = dedicated_peak(row, budget, label)
    working_set = row["peak_working_set_bytes"]
    if type(working_set) is not int or not working_set >= inner > 0:
        raise ValueError(f"{label} 内存记录无效")
    return working_set + peak


def check_samples(row, wall):
    """用每次轮询的时间恢复计数。零值也要保留，不能把两段零散记录拼成完整遍历。"""
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    times = row["poll_ms"]
    assert len(times) == row["polls"] and all(type(t) is int for t in times)
    assert 0 <= times[0] and times[-1] <= row["duration_ms"]
    gaps = [end - start for start, end in zip(times, times[1:])]
    assert min(gaps) > 0 and max(times[0], max(gaps)) == row["max_poll_gap_ms"]
    values = {point["elapsed_ms"]: point["dedicated_bytes"] for point in row["changes"]}
    assert times[0] in values and values.keys() <= set(times)
    since = None
    active = longest = 0
    for ms in times:
        if ms in values:
            if values[ms] == 0:
                since = None
            elif since is None:
                since = ms
        if since is not None:
            active += 1
            longest = max(longest, ms - since)
    assert active == row["nonzero_polls"] and longest >= wall
