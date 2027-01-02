"""把实窗长测对齐到本机 NVIDIA 传感器。计时、GPU 时间戳和低频传感器各自保留。"""
import argparse
import ctypes
import json
import os
from pathlib import Path
from statistics import median
from threading import Event, Thread
import time

import coast_trace
import frame_phases


def observe(stop, output):
    """仅通过系统目录中已安装的 NVML 做只读查询。采集结束时关闭同一个会话。"""
    api = ctypes.WinDLL("nvml.dll", winmode=0x800)
    def query(name, *args):
        code = getattr(api, "nvml"+name)(*args)
        if code:
            raise RuntimeError(f"NVML {name} 返回 {code}")

    device = ctypes.c_void_p()
    def value(name, *args):
        out = ctypes.c_uint()
        query("DeviceGet"+name, device, *args, ctypes.byref(out))
        return out.value

    def string(name, *args):
        buf = ctypes.create_string_buffer(128)
        query(name, *args, buf, len(buf))
        return buf.value.decode()

    query("Init_v2")
    try:
        count = ctypes.c_uint()
        query("DeviceGetCount_v2", ctypes.byref(count))
        if count.value != 1:
            raise ValueError("需要唯一的 NVIDIA 显卡，避免读错设备")
        query("DeviceGetHandleByIndex_v2", 0, ctypes.byref(device))
        output.update(name=string("DeviceGetName", device), driver=string("SystemGetDriverVersion"))
        samples = output["samples"] = []
        while True:
            start = time.time_ns()
            rates = (ctypes.c_uint*2)()
            query("DeviceGetUtilizationRates", device, ctypes.byref(rates))
            values = [value("ClockInfo", 0), value("ClockInfo", 2), value("Temperature", 0),
                      *rates, value("PowerUsage")]
            samples.append([start, time.time_ns(), *values])
            if stop.wait(.25):
                return
    finally:
        query("Shutdown")


def capture(root, exe, surface):
    record = {}
    stop = Event()
    errors = []
    def sample():
        try:
            observe(stop, record)
        except Exception as error:
            errors.append(error)
            stop.set()

    worker = Thread(target=sample)
    worker.start()
    try:
        # 先使设备查询进入稳态，确保覆盖采样开头。
        if stop.wait(1):
            raise errors[0]
        coast_trace.capture(root, [exe], surface, 32768, device=True, thread=True,
                            long_run=True, extent="1920x1080")
    finally:
        stop.set()
        worker.join()
    if errors:
        raise errors[0]
    record["anchors"] = json.loads((root/f"1-{exe.stem}"/"32768-3.anchors").read_text())
    header, image, row = map(json.loads, (root/"profile.jsonl").read_text().splitlines())
    row["sensors"] = record
    path = root/"observed.jsonl"
    with path.open("x", encoding="utf8", newline="\n") as out:
        for data in (header, image, row):
            print(json.dumps(data, separators=(",", ":"), allow_nan=False), file=out)
    return path


def periods(frames, record):
    """按系统时钟划分 25 组。只用完整处于两个读数之间的传感器查询。"""
    anchors, samples = record["anchors"], record["samples"]
    coast_trace.camera_cycles(frames)
    if len(anchors) != 26 or not samples:
        raise ValueError("缺少系统时间或设备读数")
    for a, b in zip(anchors, anchors[1:]):
        if not (0 <= a[0] <= a[2] < b[0] <= b[2] and 0 < a[1] < b[1]):
            raise ValueError("系统时间或单调时钟逆序")
    for a in anchors:
        if a[2]-a[0] > 2_000_000 or abs((a[1]-anchors[0][1])-(a[0]-anchors[0][0])) > 5_000_000:
            raise ValueError("系统时间漂移超过可对齐范围")
    last = 0
    for start, end, clock, memory, temperature, gpu, bus, power in samples:
        if not (last < start <= end and min(clock, memory, power) > 0 and 0 <= temperature <= 150
                and 0 <= gpu <= 100 and 0 <= bus <= 100):
            raise ValueError("传感器读数或时序不合法")
        last = end
    if samples[0][1] > anchors[0][1] or last < anchors[-1][1]:
        raise ValueError("传感器未覆盖完整进程")
    result = []
    for i, (a, b) in enumerate(zip(anchors, anchors[1:])):
        chunk = frames[i*240:(i+1)*240]
        error = b[0]-a[0]-sum(chunk)*1000
        if not -2_000_000 <= error <= 2_240_000:
            raise ValueError("单调时间与帧时不符")
        group = [s[2:] for s in samples if a[1] <= s[0] <= s[1] < b[1]]
        if len(group) < 3:
            raise ValueError("相机周期内传感器读数不足")
        result.append([i, median(chunk), sorted(chunk)[237], sum(u*60 > 10**6 for u in chunk),
                       len(group), *map(median, zip(*group, strict=True))])
    return result


def analyze(path):
    timeline = coast_trace.long_device_summary(path)
    header, _, row = map(json.loads, path.read_text().splitlines())
    record = row["sensors"]
    if (header["layout"] not in ("turn", "interleaved") or header["bodies"] != 32768
            or header["extent"] != "1920x1080" or record["name"] not in row["device"]):
        raise ValueError("设备、画幅或布局不符")
    result = periods(row["frame_us"], record)
    if [x[3] for x in result] != timeline["camera_cycles"]["late"]:
        raise ValueError("超期统计不符")
    return result


def endpoints(row):
    """相隔 21 个相机周期的首尾各 960 帧。两端按相机相位配对，不强求运动实例位置相同。"""
    frames = row["frame_us"]
    coast_trace.camera_cycles(frames)
    width = 4*240
    delta = [b-a for a,b in zip(frames[:width], frames[-width:], strict=True)]
    result = dict(slower=sum(t > 0 for t in delta), median_delta_us=median(delta))
    if "sensors" not in row:
        return result
    record = row["sensors"]
    anchors = record["anchors"]
    device = coast_trace.device_steps(row)[24:]
    for key, start in (("first", 0), ("last", 21)):
        a, b = anchors[start][1], anchors[start+4][1]
        samples = [s[2:] for s in record["samples"] if a <= s[0] <= s[1] < b]
        block = device[start*240:start*240+width]
        if len(block) != width or not samples:
            raise ValueError("首尾比较缺帧或缺少传感器读数")
        result[key] = dict(
            sensors=list(map(median, zip(*samples, strict=True))),
            cascade4_ns=median(t[3] for t in block),
            span_ns=median(t[4] for t in block),
            main_ns=median(t[6] for t in block))
    phases = row["phase_ns"]
    worst = frames.index(max(frames))
    passes = row["gpu"]["passes"]
    ends = [max(end for _, _, end in passes[i:i+6]) for i in range(0, len(passes), 6)]
    gaps = [b-a for a,b in zip(ends[23:-1], ends[24:], strict=True)]
    result.update(worst_frame=worst, acquire_ns=phases[24+worst][frame_phases.COMMON.index("acquire")],
                  longest_interval_ns=max(gaps), interval_frame=gaps.index(max(gaps)))
    return result

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--program", type=Path)
    parser.add_argument("--surface", type=Path)
    args = parser.parse_args()
    path = args.path
    if args.program:
        if not args.surface or os.getenv("XGC_GRID_LAYOUT") not in ("turn", "interleaved"):
            parser.error("采集需要海岸材质和确定的相机布局")
        path = capture(path, args.program, args.surface)
    print("组 帧中位μs 帧P99μs 超期 样本 图形MHz 显存MHz 温度℃ 利用率% 显存活动% 功率mW")
    for row in analyze(path):
        print(*row)
    print(endpoints(json.loads(path.read_text().splitlines()[-1])))
