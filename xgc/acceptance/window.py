"""复算 S6 原生窗口的同机五对、逐帧 GPU 合成与 Win32 控件操作。"""

import argparse
from collections import defaultdict
import json
from pathlib import Path
import re
from statistics import median
from zipfile import ZipFile

from editor import INPUTS
from series import percentile, require, sha
from systems import single

EVIDENCE = Path(__file__).resolve().parent / "s6/evidence/window-20261228"
HASH = "ac57d14b6fbfaecc"
PASSES = ["xgc-shadow-pass"] * 4 + ["xgc-instanced-pass", "xgc-msaa-resolve-pass", "xgc-tone-map-pass"]
ACTIONS = ("select", "focus", "edit", "undo", "redo", "restore")
STAGES = ("update", "tessellation", "painter", "acquire", "submit", "present")


def cpu(data, values, prefix=""):
    update, tessellate, painter, acquire, submit, present = values
    require(min(values) >= 0 and update > 0 and painter >= acquire + submit + present > 0,
            "Painter 总时长与调用时长不符")
    for label, value in zip(STAGES, values):
        data[prefix + label].append(value)
    data[prefix + "ui"].append(update + tessellate)


def surface(text, group, data):
    requested, chosen, latency = (("AutoVsync", "FifoRelaxed", "None") if group == "base"
                                  else ("AutoNoVsync", "Immediate", "Some(1)"))
    mode = "actions" if group == "act" else "timestamps"
    header = f"s6 window_mode={mode} requested_present_mode={requested} max_latency={latency}"
    require(text.splitlines()[0] == header, "程序的呈现配置错误")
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
    require(len(rows) == 30, "实窗帧数不符")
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
    require(len(rows) == 30, "GPU 帧数不符")
    last = 0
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
        data["composition"].append(end - begin)
        data["gpu"].append(finish - start + end - begin)
        data["through"].append(end - start)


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


def inspect(raw, group):
    text = raw.decode("utf-8").replace("\r\n", "\n")
    require(text.endswith("s6 native_completed_frames=30\n"), "未收到完整返回")
    data = defaultdict(list)
    pid, hwnd, adapter = surface(text, group, data)
    if group == "act":
        actions(text, hwnd, data)
    else:
        require("s6 action" not in text, "稳态组混入操作")
        gpu(text, data)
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


def verify_click_batch(path):
    names = [f"act-{i}.log" for i in range(1, 6)]
    seen = set()
    configs = set()
    result = defaultdict(list)
    with ZipFile(path) as logs:
        require(sorted(logs.namelist()) == [*names, "receipt.json"], "五轮点击日志缺失或重复")
        record = json.loads(logs.read("receipt.json"))
        require(record["fixture"] == INPUTS and re.fullmatch("[a-f0-9]{64}", record["binary_sha256"]),
                "工况或程序摘要异常")
        require(sorted(record["runs"]) == names, "操作进程清单不完整")
        for name in names:
            raw = logs.read(name)
            pid, config, data = inspect_clicks(raw)
            require(record["runs"][name] == {"pid": int(pid), "sha256": sha(raw)}, f"{name} 来源不符")
            require(pid not in seen, f"{name} 进程重复")
            seen.add(pid)
            configs.add(config)
            for metric, value in data.items():
                if metric.endswith("_ui"):
                    result[metric].append(value)
    require(len(configs) == 1, "五轮的设备或视口不同")
    action_budgets(result)
    return result


def budgets(batch):
    for group, metric, limit in [("head", "ui", 8), ("head", "gpu", 4)]:
        require(median(batch[group][metric]) <= limit * 1_000_000, f"{group} {metric} 超出 {limit} ms")
    action_budgets(batch["act"])


def verify(root):
    record = json.loads((root / "receipt.json").read_text(encoding="utf-8"))
    require(record["fixture"] == INPUTS, "工况不符")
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
    parser.add_argument("root", type=Path, nargs="?", default=EVIDENCE)
    root = parser.parse_args().root
    batches = verify(root)
    batches["paint"] = verify_click_batch(root / "paint.zip")
    for group, metrics in batches.items():
        for label, values in metrics.items():
            if group == "act" and not label.endswith("_ui"):
                continue
            print(f"{group} {label} p99_ms={median(values)/1e6:.6f} "
                  f"range={min(values)/1e6:.6f}..{max(values)/1e6:.6f}")
