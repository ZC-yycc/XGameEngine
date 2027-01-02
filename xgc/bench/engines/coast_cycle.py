"""海岸整圈计时。原墙的逐帧对照、固定相位峰值和设备采样分别复核。"""
import argparse
from pathlib import Path
from statistics import median
import struct

import coast_trace
import rigid_packing
import stability
import wall_filter as wf
import wall_scan
import window_shadows as win
from parallel import check_workers


def compare_work(before, after, count, frames):
    """原先能剔除的整组在一分为二后仍须全部剔除。两条通道分别计数。"""
    for row in (before, after):
        win.check_camera(row["camera_culled"], count, frames)
        win.check_cascades("turn", row["shadow_work"], count, frames)
    changes = []
    for a, b, (da, sa), (db, sb) in zip(
            before["camera_culled"], after["camera_culled"],
            before["shadow_work"], after["shadow_work"], strict=True):
        if da != db or a > b or sa > sb:
            raise ValueError("细分后绘制次数变化或可见数量增加")
        changes.append((b-a, sb-sa))
    return changes[24:24+frames]


def motion(source, current, groups, count, leaf):
    prior, *old = source
    header, *new = current
    for key in ("layout", "plan", "surface_sha256", "device", "extent", "images"):
        if header[key] != prior[key]:
            raise ValueError(f"同一路线的 {key} 变化")
    check_workers(f"{count}-3", header["workers"], 8, 240)
    if header["plan"] != win.plan(count, 240) or len(set(header["images"])) != 240 or old != new:
        raise ValueError("连续画面、三档固定交点或光线命中变化")
    changes = compare_work(prior, header, count, 240)
    probes = [r for r in old if r.get("size") == 1024]
    for a, b in zip(probes, (r for r in groups if r["count"] == count), strict=True):
        frame = 24 + a["step"]
        if (a["step"] != b["step"] or a["casters"] != b["casters"] or b["group"] != leaf
                or header["camera_culled"][frame] != b["camera"]
                or header["shadow_work"][frame][1] != sum(b["culled"])+sum(b["removed"])):
            raise ValueError("CPU 重建与实窗矩阵或剔除计数不符")
    return changes


def inspect_peak(row, sample, expected):
    size = row["size"]
    frame = struct.unpack("<144f", bytes(row["frame"]))
    xy, hit = sample["xy"], sample["hit"]
    wall_scan.rgb_delta([0]*3, sample["rgb"])
    if (xy != expected or sample["class"] not in range(6)
            or any(type(v) is not int or not 0 <= v < limit for v, limit in zip(xy, (1920, 1080), strict=True))):
        raise ValueError("固定像素或模型跟踪点不符")
    who = wall_scan.surface(hit, 32768)
    if not hit:
        if sample["layers"] or sample["class"] != 5:
            raise ValueError("背景不能有接影点")
        return who, None, None, []
    if list(wf.screen(frame[:16], hit["position"])) != xy:
        raise ValueError("几何命中不在对应屏幕像素")
    footprints = wf.footprint(frame, hit["position"], size)
    layers = {layer["level"]: layer["taps"] for layer in sample["layers"]}
    if len(layers) != len(sample["layers"]):
        raise ValueError("重复的深度层")
    owners, depths = [], []
    for (level, _, _, coords), _ in footprints:
        matrix = frame[64+level*16:80+level*16]
        taps = layers[level]
        hits = []
        for tap, coord in zip(taps, coords, strict=True):
            kind = wall_scan.tap_check(tap, coord, matrix, size, 32768)
            hits.append((kind, tap["hit"]["id"] if tap["hit"] else None))
        owners.append((level, hits))
        depths.append([t["depth"] for t in taps])
    return who, hit["id"], wf.darkening(footprints, depths), owners


def peak(records):
    """固定坐标和重投影坐标同时核对。遮挡范围只按实测深度给出。"""
    target = records[0]
    results = []
    for number, row in zip(range(12), records, strict=True):
        phase, s = divmod(number, 3)
        if (row["phase"] != phase or row["size"] != (1024, 2048, 4096)[s]
                or row["local"] != target["local"] or row["subject"] != target["subject"]
                or len(bytes.fromhex(row["pixels"])) != 32):
            raise ValueError("固定相位、采样档位或目标身份变化")
        base = records[number-s]
        if base["position"] != row["position"] or base["frame"][:256] != row["frame"][:256]:
            raise ValueError("同相位的模型、光源或相机变化")
        point = wf.screen(struct.unpack("<16f", bytes(row["frame"][:64])), row["position"])
        targets = ([1395, 163], list(point))
        for index, (sample, xy) in enumerate(zip(row["samples"], targets, strict=True)):
            original = base["samples"][index]
            if original["hit"] != sample["hit"] or original["class"] != sample["class"]:
                raise ValueError("同一表面命中随阴影尺寸变化")
            who, key, shade, owners = inspect_peak(row, sample, xy)
            if phase == 0 and (key != target["subject"] or xy != [1395, 163]
                               or sample["rgb"] != [[255,142,134],[63,23,20],[242,125,117]][s]):
                raise ValueError("未复现原始峰值")
            results.append((phase, row["size"], index, xy, who, key, sample["class"], sample["rgb"], shade, owners))
    return results


def trials(path, order):
    """顺序由叶盒从大到小给出，允许交替首发不同。帧时直接从原始微秒复算。"""
    head, *records = wf.read_lines(path)
    n = head["bodies"]
    names = list(head["binaries"])
    if (set(names) != set(order) or len(names) != len(order) or head["rounds"] < 5
            or win.short_frames(head) != 240 or not head["surface_all"]
            or [head[key] for key in ("threads","models","materials","receivers","cascades")] != [8,3,8,1,4]):
        raise ValueError("完整周期的程序、布局或工作量不符")
    sizes = wf.read_lines(wf.BASE/"coast-texels"/f"sizes-turn-{n}.jsonl")
    control = sizes[0]["image"]
    first = next(r["run"] for r in sizes if r["size"] == head["resolution"] and "run" in r)
    if sizes[0]["head"]["surface_sha256"] != head["surface_sha256"]:
        raise ValueError("项目材质变化")
    shots = [r for r in records if "rgba_sha256" in r]
    if ([r["side"] for r in shots] != names
            or any(r[k] != control[k] for r in shots for k in ("rgba_sha256", "errors"))):
        raise ValueError("固定相位图像或空间和运动误差变化")
    data = {k: [] for k in names}
    sequence = [(i, side) for i in range(1, head["rounds"]+1) for side in (names if i%2 else names[::-1])]
    for (turn, side), row in zip(sequence, (r for r in records if "round" in r), strict=True):
        frames = row["frame_us"]
        if (row["round"] != turn or row["side"] != side or row["draws"] != 3
                or len(frames) != 240 or row["device"] != first["device"]
                or any(row[k] != v for k, v in stability.frame_stats(frames).items())
                or not all(0 < u <= v for u,v in zip(row["update_us"],frames,strict=True))):
            raise ValueError("轮次、顺序、帧数、设备或帧时错误")
        if row["compile_us"] <= 0 or row["ready_us"] < row["compile_us"] or row["map_bytes"] != first["map_bytes"]:
            raise ValueError("材质或绑定不完整")
        check_workers(f"{n}-3", row["workers"], 8, 240)
        if data[side] and any(row[k] != data[side][0][k] for k in ("camera_culled","shadow_work")):
            raise ValueError("同一版程序的工作量变化")
        if "gpu" not in row and (row["sample_size"] != head["resolution"]
                                 or row["sample_rgba"] != first["sample_rgba"]):
            raise ValueError("正式测量分辨率或相位零图像不符")
        data[side].append(row)
    for a, b in zip(order, order[1:]):
        compare_work(data[a][0], data[b][0], n, 240)
    if "phases" in head:
        coast_trace.analyze(path, device=True)
        for rows in data.values():
            for row in rows:
                resident = [None]*4
                for sample, (times, _), (_, hidden) in zip(
                        row["packing"], row["shadow_steps"], row["shadow_work"][:264], strict=True):
                    rigid_packing.cascade_cost(sample["cascades"], n+1, times[2], hidden, resident=resident)
    return data


def report(data, order):
    for side in order:
        rows = data[side]
        print(side, "P50/P99 中位、最差 P99、最慢帧、超期数",
              *(median(r[key] for r in rows) for key in ("p50_us","p99_us")),
              max(r["p99_us"] for r in rows), max(r["worst_us"] for r in rows), sum(r["late"] for r in rows))
        if side != order[0]:
            print("相对首版 P50、P99 逐对变化百分比", [
                round(median(100*(y[key]/x[key]-1) for x,y in zip(data[order[0]],rows,strict=True)), 2)
                for key in ("p50_us","p99_us")])
        if "gpu" in rows[0]:
            passes = [v for row in rows for v in coast_trace.device_steps(row)[24:]]
            print("GPU 四级、全帧、阴影、主绘制、映射中位 ms",
                  [round(median(col)/1e6, 4) for col in zip(*passes, strict=True)])


def depth_report(path):
    """中位数以每轮先取 240 帧中位，再按同轮计算变化。分开列 CPU 额外工作。"""
    meta, *rows = wf.read_lines(path)
    coast_trace.analyze(path, device=True)
    result = {side: [] for side in meta["binaries"]}
    for row in rows:
        if "round" not in row:
            continue
        gpu = coast_trace.device_steps(row)[24:]
        cpu = row["phase_ns"][24:]
        shadow = row["shadow_steps"][24:]
        records = row["packing"][24:]
        times = []
        for j, (g, c, (stages, _), record) in enumerate(zip(gpu, cpu, shadow, records, strict=True)):
            levels = record["cascades"]
            draws = [meta["bodies"]+1-r[0] for r in levels]
            if 4*(meta["bodies"]+1)-sum(draws) != row["shadow_work"][24+j][1]:
                raise ValueError("四层投射工作量不符")
            times.append([*draws, meta["bodies"]+1-row["camera_culled"][24+j],
                          sum(r[4]-r[3] for r in levels), stages[2], stages[0],
                          *g, c[meta["phases"].index("shadows")]])
        result[row["side"]].append([median(col) for col in zip(*times, strict=True)])
    return result

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--peak", action="store_true", help="按固定坐标和模型局部点列出四相位命中")
    group.add_argument("--order", nargs="+", help="按叶盒从大到小列出程序名")
    args = parser.parse_args()
    if args.peak:
        for entry in peak(wf.read_lines(args.path)):
            print(*entry)
    else:
        report(trials(args.path, args.order), args.order)
