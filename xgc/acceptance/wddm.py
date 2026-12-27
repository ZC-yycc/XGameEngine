"""按 PID 采集的 WDDM 计数器。工作集与显存各取峰值，不要求同一时刻达到。"""


def combined_peak(row, inner, budget, label):
    def require(condition):
        if not condition:
            raise ValueError(f"{label} 内存记录无效")

    require(row["counter"] == r"GPU Process Memory\Dedicated Usage")
    fields = ("pid", "duration_ms", "polls", "nonzero_polls", "max_poll_gap_ms",
              "peak_sampled_bytes", "peak_working_set_bytes", "budget_bytes")
    require(all(type(row[k]) is int and row[k] > 0 for k in fields))
    require(row["budget_bytes"] == budget and row["peak_working_set_bytes"] >= inner > 0)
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
    return row["peak_working_set_bytes"] + peak
