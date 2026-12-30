"""复算 S6 原生窗口的同机五对、逐帧 GPU 合成、Win32 控件操作和首像素输出。"""

import argparse
from bisect import bisect_left
from collections import defaultdict
from typing import NamedTuple
import json
from pathlib import Path
import re
from statistics import median
from zipfile import ZipFile

from editor import INPUTS, RECORDED_INPUTS
from series import percentile, require, sha
from systems import single

EVIDENCE = Path(__file__).resolve().parent / "s6/evidence/window-20261228"
HASH = "ac57d14b6fbfaecc"
PASSES = ["xgc-shadow-pass"] * 4 + ["xgc-instanced-pass", "xgc-msaa-resolve-pass", "xgc-tone-map-pass"]
ACTIONS = ("select", "focus", "edit", "undo", "redo", "restore")
STAGES = ("update", "tessellation", "painter", "acquire", "submit", "present")
DISPLAY_GROUPS = ("immediate", "mailbox", "continuous")
OVERRUN_METRICS = ("long_nonfinal", "long_after_queue", "long_after_within",
                   "long_after_uncertain", "long_after_dominates")
OUTPUT_METRICS = ("images", "refresh", "unavailable", "long_outputs", *OVERRUN_METRICS,
                  "final_peak", "final_unavailable", "nonfinal_output_upper",
                  "present_to_output_lower", "present_to_output_upper",
                  "queue_to_output_lower", "queue_to_output_upper")


def paired_runs(alternative):
    # 同一程序逐对交错，避免把后启动的进程全部放在实验组。
    require(alternative in ("mailbox", "continuous"), "未知的实窗对照组")
    order = ("immediate", alternative)
    for i in range(1, 6):
        for group in (order if i % 2 else reversed(order)):
            yield f"{group}-{i}.log", group


def cpu(data, values, prefix=""):
    update, tessellate, painter, acquire, submit, present = values
    require(min(values) >= 0 and update > 0 and painter >= acquire + submit + present > 0,
            "Painter 总时长与调用时长不符")
    for label, value in zip(STAGES, values):
        data[prefix + label].append(value)
    data[prefix + "ui"].append(update + tessellate)


def surface(text, group, data):
    samples = 60 if group == "continuous" else 30
    require(text.endswith(f"s6 native_completed_frames={samples}\n") and
            text.count("s6 native_completed_frames=") == 1, "未收到完整返回或重复结束")
    requested, chosen, latency = "AutoNoVsync", "Immediate", "Some(1)"
    if group == "base":
        requested, chosen, latency = "AutoVsync", "FifoRelaxed", "None"
    elif group == "mailbox":
        requested = chosen = "Mailbox"
    mode = {"act": "actions", "base": "timestamps", "head": "timestamps", "continuous": "continuous",
            "display": "display", "stages": "display", "immediate": "display", "mailbox": "mailbox"}[group]
    header = f"s6 window_mode={mode} requested_present_mode={requested} max_latency={latency}"
    require(text.startswith(header + "\n") and text.count("s6 window_mode=") == 1,
            "程序的呈现配置错误或重复启动")
    adapter, fmt, features, period, pid, hwnd, rect, stats = single(
        text, r"(?m)^s6 adapter=(AdapterInfo \{ .+ backend: Vulkan \}) surface_format=(\w+) "
        r"enabled_features=Features\(([^)]*)\) timestamp_period_ns=([\d.]+) pid=([1-9]\d*) "
        r"hwnd=(0x[1-9a-f][0-9a-f]*) client_px=\[1280, 720\] native_scale=1 pixels_per_point=1 "
        r"viewport_texels=\[800, 450\] viewport_rect=(\[.+?\]) viewport_indices=6 "
        r"entity_count=50000 parents=49949 hash=" + HASH + r" msaa=4 stats=RenderStats \{ (.+) \}$")
    single(adapter, r"device_type: (?:DiscreteGpu|IntegratedGpu)\b")
    require(period == "1" and ("TIMESTAMP_QUERY" in features) == (group != "act"),
            "此组设备周期或时间戳开关不符")
    left, top, right, bottom = json.loads(rect)
    require(0 <= left < right <= 1280 and 0 <= top < bottom <= 720, "视口不可见")
    for key, count in (("draws", 2000), ("draw_calls", 1), ("passes", 2),
                       ("directional_shadow_passes", 4), ("directional_shadow_draw_calls", 4)):
        require(int(single(stats, rf"\b{key}: (\d+)\b")) == count, f"{key} 数量不符")
    pattern = (r"s6 native_frame=(\d+) returned_ns=(\d+) surface_extent_px=\[1280, 720\] "
               rf"surface_format={fmt} surface_samples=1 surface_present_mode_requested={requested} "
               rf"surface_present_mode_wgpu={chosen} meshes=(\d+)" +
               "".join(rf" {s}_wall_ms=(\d+\.\d{{6}})" for s in STAGES))
    previous = None
    rows = [line for line in text.splitlines() if line.startswith("s6 native_frame=")]
    require(len(rows) == samples, "实窗帧数不符")
    for i, row in enumerate(rows):
        match = re.fullmatch(pattern, row)
        require(match and int(match[1]) == i and int(match[3]) > 1, f"实窗帧 {i} 缺失或配置错误")
        now = int(match[2])
        values = [int(v.replace(".", "")) for v in match.groups()[3:]]
        cpu(data, values)
        if previous is None:
            require(now == 0, "首帧返回时间非零")
        else:
            require(now - previous >= sum(values[:3]), "present 返回间隔短于同帧执行时间")
            data["interval"].append(now - previous)
        previous = now
    return pid, hwnd, (adapter, fmt, period, rect)


def gpu(text, data):
    rows = [line for line in text.splitlines() if line.startswith("s6 native_gpu_frame=")]
    require(len(rows) == len(data["present"]), "GPU 帧数不符")
    last = 0
    ends = []
    for i, row in enumerate(rows):
        scene, surface_ticks = single(
            row, rf"^s6 native_gpu_frame={i} viewport_pass_ticks=(\[.+\]) surface_pass_ticks=(\[\d+, \d+\])$")
        # 只接受 Rust 打印的七对标签和整数，保留 GPU 原始 64 位时钟精度。
        parts = re.findall(r'\("([\w-]+)", \[(\d+), (\d+)\]\)', scene)
        require([label for label, _, _ in parts] == PASSES and
                scene == "[" + ", ".join(f'("{label}", [{a}, {b}])' for label, a, b in parts) + "]",
                "视口 pass 不符")
        ticks = [(int(a), int(b)) for _, a, b in parts]
        begin, end = json.loads(surface_ticks)
        start, finish = min(a for a, _ in ticks), ticks[-1][1]
        require(last <= start < finish <= begin < end and start > 0 and
                all(a <= b <= finish for a, b in ticks), "视口和合成时间戳倒序")
        last = end
        ends.append(end)
        data["composition"].append(end - begin)
        data["gpu"].append(finish - start + end - begin)
        data["through"].append(end - start)
    return ends


def actions(text, hwnd, data):
    single(text, r"(?m)^s6 actions_completed=60$")
    # 诊断程序会数出松开后同帧追加的桌面移动。只接受完全没有调整帧边界的正式样本。
    moved = int(single(text, r"(?m)^s6 after_release_moves=(\d+)$"))
    require(moved == 0, f"松开鼠标后顺延了 {moved} 条指针移动，操作帧边界变化，本次采集无效")
    single(text, r"(?m)^s6 device_callback_after_close=(?:Dropped|Destroyed|None)$")
    single(text, r"(?m)^s6 native_gpu_timestamps=control_disabled$")
    require("native_gpu_frame=" not in text, "操作组混入 GPU 查询")
    rows = [line for line in text.splitlines() if line.startswith("s6 action=")]
    require(len(rows) == 60, "操作帧数不符")
    edits = {}
    buttons = {}
    for i, row in enumerate(rows):
        cycle, index = divmod(i, len(ACTIONS))
        kind = ACTIONS[index]
        entity = cycle % 2 + 1
        name = f"building-000-{entity:03}"
        changed = kind in ("edit", "redo")
        pattern = (rf"s6 action={i} round={cycle} kind={kind} selected={entity} "
                   rf"name=({name}[xX]?) hash=([a-f0-9]{{16}}) undo={str(changed).lower()} "
                   rf"redo={str(not changed).lower()} hwnd={hwnd} x=(\d+) y=(\d+)" +
                   "".join(rf" {s}_ns=(\d+)" for s in STAGES))
        match = re.fullmatch(pattern, row)
        require(match, f"操作 {i} 与 HWND、实体或历史状态不符")
        x, y = int(match[3]), int(match[4])
        if kind == "edit":
            require((x, y) == (0, 0), "键盘输入不应点击其他控件")
        else:
            require(0 < x < 1280 and 0 < y < 720, "点击超出窗口")
        if kind in ("undo", "redo", "restore"):
            button = "undo" if kind == "restore" else kind
            require(buttons.setdefault(button, (x, y)) == (x, y), "撤销或重做按钮位置漂移")
            require(len(set(buttons.values())) == len(buttons), "撤销和重做共用坐标")
        value = match[1], match[2]
        if changed:
            require(match[1] != name and match[2] != HASH, "编辑未生效")
            if kind == "edit":
                edits.setdefault(entity, value)
            require(value == edits[entity], "重做与改名结果不符")
        else:
            require(value == (name, HASH), "原名或原始世界未恢复")
        cpu(data, [int(v) for v in match.groups()[4:]], kind + "_")


class Anchor(NamedTuple):
    before: int
    qpc: int
    pixel: int
    queue: int
    gpu: int
    after: int
    deviation: int


def stage_anchors(text, endpoints, data, ns):
    rows = [s for s in text.splitlines() if s.startswith("s6 stage_")]
    # 两行刷新配置，最后一帧预热，每次 vkQueuePresentKHR 前后，回读前、回读后。
    require(len(rows) == 2 * len(data["present"]) + 5, "显示阶段校时次数不符")
    settings = []
    for pos, point in enumerate(("start", "end")):
        fields = re.fullmatch(rf"s6 stage_refresh={point} refresh_ns=(\d+) interval_ns=(\d+) "
                              r"generation=(\d+) images=([1-9]\d*)", rows[pos])
        require(fields, f"显示阶段校时缺少交换链配置 {point}")
        settings.append(tuple(map(int, fields.groups())))
    refresh, interval, _, images = settings[0]
    require(settings[0] == settings[1], "显示计时期间刷新配置变化")
    require(refresh == interval and refresh > 0, "未确认固定刷新周期")
    data["refresh"].append(refresh)
    data["images"].append(images)

    anchors = []
    for index, row in enumerate(rows[2:]):
        fields = re.fullmatch(rf"s6 stage_sync={index} before_qpc=(\d+) qpc=(\d+) pixel_ns=(\d+) "
                              r"queue_ns=(\d+) gpu_tick=(\d+) after_qpc=(\d+) deviation_ns=(\d+)", row)
        require(fields, f"显示阶段校时 {index} 不完整")
        anchor = Anchor(*map(int, fields.groups()))
        require(min(anchor) > 0 and anchor.before <= anchor.qpc <= anchor.after, "阶段校时超出主机调用范围")
        if anchors:
            last = anchors[-1]
            require(last.after <= anchor.before and last.queue < anchor.queue and last.gpu < anchor.gpu
                    and last.pixel < anchor.pixel, f"显示阶段校时 {index} 倒序")
        anchors.append(anchor)
    for a, endpoint in zip((anchors[0], anchors[-1]), endpoints):
        require((a.before, a.qpc, a.pixel, a.after, a.deviation) == endpoint, "阶段校时与首像素校时不符")
    # 允许时钟漂移，但连最短的两个邻点都无法区分时，不再做阶段定位。
    # 设备周期已在 surface 核实为 1 ns。单看递增会漏掉首个校时读数损坏。
    spacing = min(ns(b.before - a.after) for a, b in zip(anchors, anchors[1:]))
    for clock in ("gpu", "queue"):
        offsets = [getattr(a, clock) - ns(a.qpc) for a in anchors]
        require(max(offsets) - min(offsets) < spacing, f"{clock} 漂移跨过相邻校时点")
    return anchors


def bracket(anchors, clock, timestamp, ns, tick, label):
    # 两台时钟并非匀速同步。只用同一时钟内的先后关系找邻点，
    # 再用邻点两端的主机实际读数，不能假定与像素时钟同源或做线性外推。
    pos = bisect_left(anchors, timestamp, key=clock)
    require(0 < pos < len(anchors), f"{label}不在校时范围内")
    left, right = anchors[pos - 1], anchors[pos]
    return ns(left.before) - left.deviation - tick, ns(right.after) + right.deviation + tick


def display(text, hwnd, data, gpu_ends):
    """按交换链的 presentId 复算首像素输出间隔。时间为零只说明该阶段不可用。"""
    rows = [s for s in text.splitlines() if s.startswith("s6 display_")]
    samples = len(data["present"])
    require(len(rows) == samples + 3, "显示时钟或逐帧提交的回报不完整")
    clock = re.fullmatch(r"s6 display_clock=1000208000 domain_id=(\d+) qpc_hz=([1-9]\d*) stages=5", rows[1])
    require(clock, "显示时钟或查询阶段错误")
    identity, hz = map(int, clock.groups())
    tick = (1_000_000_000 + hz - 1) // hz

    def ns(qpc):
        return qpc * 1_000_000_000 // hz

    def sync(row, point):
        fields = re.fullmatch(rf"s6 display_sync={point} domain_id={identity} before_qpc=(\d+) "
                              r"qpc=(\d+) pixel_ns=(\d+) after_qpc=(\d+) deviation_ns=(\d+)", row)
        require(fields, f"显示时钟校准缺失 {point}")
        before, qpc, pixel, after, deviation = map(int, fields.groups())
        require(0 < before <= qpc <= after and pixel and deviation, "显示时钟校准不在调用区间内")
        # QPC 与该阶段校时可能在调用内不同位置取样。直接用宿主实测两端，
        # 另计驱动报告的最大偏差及两次主机读数各一格的量化误差。
        error = deviation + 2 * tick
        return (before, qpc, pixel, after, deviation), pixel - ns(after) - error, pixel - ns(before) + error

    first, low, high = sync(rows[0], "start")
    final, final_low, final_high = sync(rows[-1], "end")
    data["qpc_hz"].append(hz)
    data["begin_qpc"].append(first[0])
    data["end_qpc"].append(final[3])
    start, end = first[3], final[0]
    require(max(low, final_low) <= min(high, final_high), "显示时钟前后偏移区间不相交")
    low, high = min(low, final_low), max(high, final_high)
    if gpu_ends:
        anchors = stage_anchors(text, (first, final), data, ns)
        for a in anchors:
            error = a.deviation + 2 * tick
            lo, hi = a.pixel - ns(a.after) - error, a.pixel - ns(a.before) + error
            require(lo <= high and low <= hi, "帧内首像素时钟偏移与首尾不符")
        # 以覆盖所有校时读数的外沿计算时延范围。
        low = min(a.pixel - ns(a.after) - a.deviation - 2 * tick for a in anchors)
        high = max(a.pixel - ns(a.before) + a.deviation + 2 * tick for a in anchors)
    else:
        require("s6 stage_" not in text, "历史样本中混入显示阶段校时")

    pattern = (rf"s6 display_frame=(\d+) hwnd={hwnd} present_id=(\d+) before_qpc=(\d+) after_qpc=(\d+) "
               rf"domain=1000208000 domain_id={identity} complete=1 queue_end=(\d+) first_pixel_out=(\d+)")
    returned = [int(t) for t in re.findall(r"(?m)^s6 native_frame=\d+ returned_ns=(\d+) ", text)]
    previous = start
    earliest, latest = 0, ns(end)
    last_queue = last_pixel = 0
    # 按原始提交下标保留空位。窗口在读回前继续提交时，第 30 帧可能没有输出时刻。
    bounds = [None] * samples
    outputs = []
    longer_after_queue = 0
    for i, row in enumerate(rows[2:-1]):
        fields = re.fullmatch(pattern, row)
        require(fields, f"显示帧 {i} 的窗口、时钟或完成标志错误")
        index, present_id, before, after, queue, pixel = map(int, fields.groups())
        require(index == i and present_id == i + 1, f"显示帧 {i} 的呈现编号不符")
        require(previous <= before <= after <= end and queue >= last_queue and queue > 0,
                f"显示帧 {i} 的提交时钟倒序或缺失")
        # 绝对 QPC 与相对 returned_ns 必须存在同一个时间原点，使每个 Vulkan 调用
        # 都落在该帧的 Painter 内。单看序号和各自递增无法识别拼接了另一进程的时钟。
        require(ns(after - before) <= data["present"][i] + tick, f"显示帧 {i} 超过 present 调用时间")
        room = data["painter"][i] - data["acquire"][i] - data["submit"][i]
        earliest = max(earliest, ns(after) - returned[i] - tick)
        latest = min(latest, ns(before) + room - returned[i] + tick)
        require(earliest <= latest, f"显示帧 {i} 与 CPU 返回时间不一致")
        previous, last_queue = after, queue
        if gpu_ends:
            left, right = anchors[2 * i + 1:2 * i + 3]
            require(left.after <= before <= after <= right.before, f"显示帧 {i} 与提交前后校时不符")
            q_min, q_max = bracket(anchors, lambda a: a.queue, queue, ns, tick, "队列完成")
            g_min, g_max = bracket(anchors, lambda a: a.gpu, gpu_ends[i], ns, tick, "合成完成")
            require(q_max >= max(g_min, ns(before)) and q_min <= ns(end),
                    f"显示帧 {i} 的队列完成早于合成、提交或晚于读回")
            require(g_max >= ns(before) - room - data["submit"][i] - tick,
                    f"显示帧 {i} 的合成完成早于 Painter")
            data["present_to_queue_upper"].append(q_max - ns(before))
            data["composition_to_queue_upper"].append(q_max - g_min)
        if not pixel:
            continue
        p_min, p_max = pixel - high, pixel - low
        require(pixel > last_pixel and ns(before) < p_min and p_max <= ns(end),
                f"显示帧 {i} 的首像素输出时刻倒序或越界")
        data["present_to_output_lower"].append(p_min - ns(before))
        data["present_to_output_upper"].append(p_max - ns(before))
        bounds[i] = (p_min - ns(before), p_max - ns(before))
        if gpu_ends:
            require(q_min <= p_max, f"显示帧 {i} 的队列完成晚于输出")
            data["queue_to_output_lower"].append(max(0, p_min - q_max))
            data["queue_to_output_upper"].append(p_max - q_min)
            longer_after_queue += p_min - q_max > q_max - ns(before)
        if last_pixel:
            data["output_interval"].append(pixel - last_pixel)
        last_pixel = pixel
        outputs.append((before, queue, pixel))
    require(last_pixel and data["output_interval"], "显示时刻不足以计算间隔")

    def peak(label, index):
        # 该帧的下界严格超过所有更早有效回报的上界时，才能确认峰值。
        current = bounds[index]
        prior = [b[1] for b in bounds[:index] if b is not None]
        data[label + "_unavailable"].append(int(current is None))
        data[label + "_peak"].append(int(current is not None and current[0] > max(prior)))
        return prior

    data["nonfinal_output_upper"] = peak("final", samples - 1)
    if samples == 60:
        # 只在统计时分段。时钟、提交编号和 CPU 返回时间必须在整趟采集内连续。
        for label, half in (("first_half", bounds[:30]), ("second_half", bounds[30:])):
            values = [b[1] for b in half if b is not None]
            require(len(values) >= 2, "连续采集每半段至少需要两次有效输出")
            data[label + "_unavailable"].append(len(half) - len(values))
            data[label + "_output_upper"] = values
        peak("midpoint", 29)
        data["midpoint_gap"].append(returned[30] - returned[29])
    # 旧批次也可比较末两次有效输出的各自间隔。只在同阶段做差，
    # 没有队列校时就不能求单帧从队列完成到首像素的绝对时长。
    (b1, q1, p1), (b2, q2, p2) = outputs[-2:]
    data["tail_submit_gap"].append(ns(b2 - b1))
    data["tail_queue_gap"].append(q2 - q1)
    data["tail_output_gap"].append(p2 - p1)
    data["unavailable"].append(bounds.count(None))
    # 没有驱动刷新配置的历史组只能按最长实测间隔点名，不能反推没有排队。
    limit = 2 * (data["refresh"][0] if gpu_ends else max(data["output_interval"]))
    data["long_outputs"].append(sum(value > limit for value in data["present_to_output_lower"]))
    if gpu_ends:
        # 先按总延迟下界确定超限帧，再用同帧两段的保守边界定位。
        # 不能用两组 p99 相减，极值可能来自不同的呈现编号。
        counts = dict.fromkeys(OVERRUN_METRICS, 0)
        valid = (i for i, bound in enumerate(bounds) if bound is not None)
        for i, low, high in zip(valid, data["queue_to_output_lower"], data["queue_to_output_upper"], strict=True):
            if bounds[i][0] <= limit:
                continue
            counts["long_nonfinal"] += i < samples - 1
            counts["long_after_dominates"] += low > data["present_to_queue_upper"][i]
            if low > limit:
                counts["long_after_queue"] += 1
            elif high <= limit:
                counts["long_after_within"] += 1
            else:
                counts["long_after_uncertain"] += 1
        for label, count in counts.items():
            data[label].append(count)
        data["longer_after_queue"].append(longer_after_queue)
        data["min_after_queue"].append(min(data["queue_to_output_lower"]))

    return bounds


def detailed(raw, group):
    text = raw.decode("utf-8").replace("\r\n", "\n")
    data = defaultdict(list)
    bounds = []
    pid, hwnd, adapter = surface(text, group, data)
    if group == "act":
        actions(text, hwnd, data)
    else:
        require("s6 action" not in text, "稳态组混入操作")
        ends = gpu(text, data)
        if group in ("display", "stages", *DISPLAY_GROUPS):
            bounds = display(text, hwnd, data, None if group == "display" else ends)
            # 历史阶段采集没有原生模式记录，不能加入呈现模式配对。
            rows = [s for s in text.splitlines() if s.startswith("s6 vk_present_mode=")]
            if group in DISPLAY_GROUPS or rows:
                native = 1 if group == "mailbox" else 0
                require(data.get("images"), "Vulkan 呈现模式缺少交换链配置")
                images = data["images"][0]
                require(images >= 2 and rows == [f"s6 vk_present_mode={native} min_images=2 images={images}"],
                        "实际 Vulkan 呈现模式、图像数或在途帧请求不符")
    return pid, adapter, data, bounds


def inspect(raw, group):
    pid, adapter, data, _ = detailed(raw, group)
    return pid, adapter, {k: percentile(v, 99) for k, v in data.items()}


def inspect_clicks(raw):
    """新采集须有五十次原生发送回执，逐项绑定紧接着的实际操作结果。"""
    report = inspect(raw, "act")
    rows = [line for line in raw.decode("utf8").splitlines()
            if line.startswith(("s6 paint_click=", "s6 action="))]
    expected = []
    for row in rows:
        if row.startswith("s6 action="):
            # inspect 已核过操作序号、类型、坐标和呈现该帧的 HWND。
            index, kind, target = single(row, r"^s6 action=(\d+) round=\d+ kind=(\w+) .* (hwnd=\w+ x=\d+ y=\d+) ")
            if kind != "edit":
                expected.append(f"s6 paint_click={index} {target}")
            expected.append(row)
    require(rows == expected, "点击回执缺失、错序或与呈现操作的根窗口和坐标不同")
    return report


def action_budgets(metrics):
    for key in ACTIONS:
        values = metrics[key + "_ui"]
        require(len(values) == 5 and median(values) <= 8_000_000, f"{key} 操作缺测或超出 8 ms")


def verify_stage_pair(first, second):
    # 复测要用同一程序、设备和交换链设置，但不能重放同一批进程。
    seen, configs = set(), set()
    return tuple(verify_window_batch(path, "stages", seen=seen, configs=configs)
                 for path in (first, second))


# 各次实窗采集使用不同程序。只有归档程序可以引用当时的工程摘要。
RECORDED_WINDOWS = {
    "21dc0150751a0635a91c49626a43cdcb33a6bffd269a4ad03ea5da10791e825a",
    "f7fed03c9c4ca27506cf71c868eb56177093ebc6f1df31e557c4a36b49f983cf",
    "116d35cce0fee34dcd4cf4febc1dd4433a7a1edf990e4a408d4861727f0e763c",
    "3bc84881c5edf15daf4f9b1bb7557dfa077aef36b8f7402c2b456af26f2e6016",
    "c2854a68926ee8644520a34d41cd7706ee7dc21597a024649a241f95053b1f14",
}
RECORDED_BATCH = {
    "base": "eaf111800f8b7d2ec5317183292974303e3fa0eacd41b6b920964880454fd690",
    "head": "20599c6210a534f93dcad9184a6fe769182303911c3fa3854a04c670e58e7a96",
    "act": "7df27b141dcb5c2d9e8289d3cb5509af560577df94e4ba687833ddf0ea2af363",
}


def verified_runs(path, runs):
    names = [name for name, _ in runs]
    with ZipFile(path) as logs:
        require(sorted(logs.namelist()) == sorted([*names, "receipt.json"]), "实窗日志缺失或重复")
        record = json.loads(logs.read("receipt.json"))
        inputs = RECORDED_INPUTS if record["binary_sha256"] in RECORDED_WINDOWS else INPUTS
        require(record["fixture"] == inputs and re.fullmatch("[a-f0-9]{64}", record["binary_sha256"]),
                "工况或程序摘要异常")
        require(sorted(record["runs"]) == sorted(names), "实窗进程清单不完整")
        for name, group in runs:
            raw = logs.read(name)
            pid, config, data = inspect_clicks(raw) if group == "act" else inspect(raw, group)
            require(record["runs"][name] == {"pid": int(pid), "sha256": sha(raw)}, f"{name} 来源不符")
            yield group, pid, config, data, record["binary_sha256"]


def verify_pairs(path, repeat=None, *, alternative):
    result = {}
    seen, configs = set(), set()
    images = defaultdict(set)
    previous = 0
    for prefix, archive in [("", path), ("repeat_", repeat)]:
        if archive is None:
            continue
        for group, pid, config, data, binary in verified_runs(archive, list(paired_runs(alternative))):
            require(pid not in seen, "实窗对照进程重复")
            seen.add(pid)
            # 按原始 QPC 复核执行顺序。仅有文件名和 ZIP 成员顺序不能证明真正交错。
            require(previous < data["begin_qpc"] < data["end_qpc"], "实窗对照未交错串行采集")
            previous = data["end_qpc"]
            configs.add(config + (binary, data["qpc_hz"], data["refresh"]))
            mode = "immediate" if group == "continuous" else group
            images[mode].add(data["images"])
            label = "control_30" if alternative == "continuous" and group == "immediate" else group
            metrics = result.setdefault(prefix + label, defaultdict(list))
            extra = ()
            if group == "continuous":
                extra = ("first_half_unavailable", "second_half_unavailable", "first_half_output_upper",
                         "second_half_output_upper", "midpoint_unavailable", "midpoint_peak", "midpoint_gap")
            for metric in ("ui", "gpu", "interval", "acquire", "present", *OUTPUT_METRICS, *extra):
                metrics[metric].append(data[metric])
    require(len(configs) == 1, "实窗对照的程序、设备、视口或刷新周期不同")
    # 不同模式可能改变驱动分配的实际图像数。同组须稳定，跨组如实报告。
    require(all(len(values) == 1 for values in images.values()), "同模式交换链实际图像数不同")
    return result


def verify_window_batch(path, group, *, seen=None, configs=None):
    runs = [(f"{group}-{i}.log", group) for i in range(1, 6)]
    require(group in ("act", "display", "stages"), "未知实窗组")
    if seen is None:
        seen = set()
    if configs is None:
        configs = set()
    result = defaultdict(list)
    for _, pid, config, data, binary in verified_runs(path, runs):
        require(pid not in seen, "实窗进程重复")
        seen.add(pid)
        if group == "stages":
            config += (binary, data["refresh"], data["images"])
        configs.add(config)
        for metric, value in data.items():
            if metric.endswith("_ui") or metric in (
                    *OUTPUT_METRICS, "output_interval", "longer_after_queue", "min_after_queue",
                    "tail_submit_gap", "tail_queue_gap", "tail_output_gap",
                    "present_to_queue_upper", "composition_to_queue_upper"):
                result[metric].append(value)
    require(len(configs) == 1, "各轮设备、视口、程序或显示配置不同")
    if group == "act":
        action_budgets(result)
    return result


def budgets(batch):
    for group, metric, limit in [("head", "ui", 8), ("head", "gpu", 4)]:
        require(median(batch[group][metric]) <= limit * 1_000_000, f"{group} {metric} 超出 {limit} ms")
    action_budgets(batch["act"])


def verify(root):
    record = json.loads((root / "receipt.json").read_text(encoding="utf-8"))
    inputs = RECORDED_INPUTS if record["binary_sha256"] == RECORDED_BATCH else INPUTS
    require(record["fixture"] == inputs, "工况不符")
    names = [f"{g}-{i}.log" for g in ("base", "head", "act") for i in range(1, 6)]
    files = record["sha256"]
    require(sorted(files) == sorted(names), "五对实窗和五轮操作记录不完整")
    seen = set()
    configs = set()
    batch = defaultdict(lambda: defaultdict(list))
    with ZipFile(root / "frames.zip") as logs:
        require(sorted(logs.namelist()) == sorted(names), "重复或缺失日志")
        for name in names:
            group = name.split("-")[0]
            raw = logs.read(name)
            require(sha(raw) == files[name], f"{name} 摘要不符")
            pid, config, data = inspect(raw, group)
            require(pid not in seen, f"{name} 进程重复")
            seen.add(pid)
            configs.add(config)
            for metric, value in data.items():
                batch[group][metric].append(value)
    require(len(configs) == 1, "适配器、格式、时间戳周期或视口不一致")
    budgets(batch)
    return batch


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group()
    source.add_argument("root", type=Path, nargs="?", default=EVIDENCE)
    source.add_argument("--stage-pair", type=Path, nargs=2, metavar=("FIRST", "REPEAT"),
                        help="仅复核同一程序独立采集的两份阶段计时包")
    source.add_argument("--modes", type=Path, nargs="+", metavar="ZIP",
                        help="仅复核一批五对呈现模式对照，可按采集顺序追加一份独立复测包")
    source.add_argument("--continuity", type=Path, metavar="ZIP", help="仅复核连续提交 30 帧与 60 帧的五对实窗")
    args = parser.parse_args()
    if args.modes:
        if len(args.modes) > 2:
            parser.error("--modes 接受一份或两份对照包")
        batches = verify_pairs(*args.modes, alternative="mailbox")
    elif args.continuity:
        batches = verify_pairs(args.continuity, alternative="continuous")
    elif args.stage_pair:
        batches = dict(zip(("stages", "repeat"), verify_stage_pair(*args.stage_pair)))
    else:
        root = args.root
        batches = verify(root)
        batches["paint"] = verify_window_batch(root / "paint.zip", "act")
        batches["display"] = verify_window_batch(root / "display.zip", "display")
        batches["stages"], batches["repeat"] = verify_stage_pair(root / "stages.zip", root / "repeat.zip")
        batches.update(verify_pairs(root / "modes.zip", root / "modes-repeat.zip", alternative="mailbox"))
        batches.update(verify_pairs(root / "continuity.zip", alternative="continuous"))
    for group, metrics in batches.items():
        for label, values in metrics.items():
            if label in ("refresh", "images"):
                print(f"{group} {label}={values[0]}")
                continue
            if label in ("final_peak", "final_unavailable", "midpoint_peak", "midpoint_unavailable"):
                print(f"{group} {label}={sum(values)}/{len(values)}")
                continue
            if label in ("first_half_unavailable", "second_half_unavailable"):
                print(f"{group} {label}={sum(values)}/{30 * len(values)}")
                continue
            if label in OVERRUN_METRICS:
                total = sum(metrics["long_outputs"])
                if total:
                    print(f"{group} {label}={sum(values)}/{total}")
                continue
            if label in ("unavailable", "long_outputs", "longer_after_queue"):
                total = (60 if "midpoint_gap" in metrics else 30) * len(values)
                if label != "unavailable":
                    total -= sum(metrics["unavailable"])
                print(f"{group} {label}={sum(values)}/{total}")
                continue
            if label.startswith("tail_") or label in ("min_after_queue", "midpoint_gap"):
                print(f"{group} {label}_ms=" + ",".join(f"{v/1e6:.6f}" for v in values))
                continue
            if group == "act" and not label.endswith("_ui"):
                continue
            print(f"{group} {label} p99_ms={median(values)/1e6:.6f} "
                  f"range={min(values)/1e6:.6f}..{max(values)/1e6:.6f}")
