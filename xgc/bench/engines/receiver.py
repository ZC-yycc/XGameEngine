"""核对逐帧阴影深度、湿墙 HDR 和显示颜色。只在首次读图时需要 NumPy。"""
import argparse
import hashlib
import json
import math
import os
import struct
import subprocess
from pathlib import Path

from parallel import digest

WIDTH, HEIGHT, FRAMES = 320, 180, 320
CASES = ("full", "north", "poles", "r24s16", "empty")
PIXELS = WIDTH * HEIGHT
RAIN = Path(__file__).resolve().parents[2]/"crates/xgc-render/examples/rain.wgsl"


def pixels(folder, rows):
    """统计相对原网格的有符号颜色差，并比较相邻两帧的差值变化。"""
    import numpy as np
    previous = None
    with (folder/"receiver.rgba").open("rb") as stream:
        for row in rows:
            block = stream.read(PIXELS*4*len(CASES))
            rgba = np.frombuffer(block, np.uint8).reshape(len(CASES), PIXELS, 4)
            if not np.all(rgba[:, :, 3] == rgba[0, :, 3]):
                raise ValueError("画面透明度不同")
            row["rgba"] = [hashlib.sha256(frame).hexdigest() for frame in rgba]
            rgb = rgba[:, :, :3].astype(np.int16)
            residual = rgb[1:] - rgb[0]
            row["rgb"] = []
            for i, delta in enumerate(residual):
                diff = np.abs(delta)
                event = 0 if previous is None else int(np.abs(delta - previous[i]).sum())
                row["rgb"].append([int(diff.any(axis=1).sum()), int(diff.sum()), int(diff.max()), event])
            previous = residual
        if stream.read(1):
            raise ValueError("出现多余图像")


def capture(folder, test, oblique, reference):
    binary, shader = digest(test), digest(RAIN)
    route = "oblique" if oblique else "cascade"
    kind = "reference" if reference else "receivers"
    subprocess.run([test, "--exact", f"shadow::tests::receiver::measure_{route}_{kind}",
                    "--ignored", "--nocapture", "--test-threads=1"], check=True, timeout=600,
                   env=dict(os.environ, XGC_RECEIVER_OUT=str(folder)))
    if binary != digest(test) or shader != digest(RAIN):
        raise ValueError("采集期间程序或着色器改变")
    header, *rows = map(json.loads, (folder/"receiver.jsonl").read_text().splitlines())
    if len(rows) != FRAMES or header["oblique"] != oblique or header["wide"] != reference:
        raise ValueError("测试未运行或帧数不足")
    header.update(binary=binary, shader=shader)
    pixels(folder, rows)
    with (folder/"samples.jsonl").open("x", encoding="utf8", newline="\n") as out:
        for item in [header, *rows]:
            print(json.dumps(item, separators=(",", ":")), file=out)


def analyze(path):
    head, *rows = map(json.loads, path.read_text().splitlines())
    if (len(rows) != FRAMES or head["frames"] != FRAMES or head["extent"] != [WIDTH, HEIGHT]
            or head["geometry"] != [[name, n] for name, n in zip(CASES, [1536, 1504, 1472, 768, 1])]
            or head["shadow"] != 512 or head["blend"] != .1
            or head["diameters"] != list(struct.unpack("<4f", struct.pack("<4f", .55, .95, 1.45, 2.2)))):
        raise ValueError("运动场景配置不符")
    switches = []
    oblique = head.get("oblique", False)
    for i, row in enumerate(rows):
        d, splits, layer = row["distance"], row["splits"], row["layer"]
        t = math.tau*i/FRAMES
        light = ((-1.6 + .04*math.sin(3*t), -1, -.88 + .025*math.cos(2*t)) if oblique
                 else (.095*math.sin(3*t), -1, -.60 + .065*math.cos(2*t)))
        if (row["step"] != i or not math.isclose(d, 50 - 44*math.cos(t), abs_tol=.0001)
                or not all(math.isclose(x, y, abs_tol=1e-6) for x, y in zip(light, row["sun"], strict=True))
                or len(splits) != 4 or not all(0 < a < b for a, b in zip(splits, splits[1:]))
                or not math.isclose(splits[-1], 120, abs_tol=.001)
                or layer != sum(s < d for s in splits)
                or row["blend"] != (layer < 3 and d > splits[layer]*.9)):
            raise ValueError("轨迹或级联切分不符")
        if i and layer != rows[i-1]["layer"]:
            switches.append([i, layer])
        if "oblique" in head:
            ranges = row["caster_z"]
            if len(ranges) != 4 or not all(math.isfinite(lo) and math.isfinite(hi) and lo < hi
                                            for lo, hi in ranges):
                raise ValueError("投射体深度范围错误")
            for j, (lo, hi) in enumerate(ranges):
                if (hi < 0 or lo > 1) and any(record[j] for record in row["changes"]):
                    raise ValueError("已裁掉的投射体仍改变深度")
        images = row["rgba"]
        if len(images) != len(CASES) or any(len(bytes.fromhex(h)) != 32 for h in images):
            raise ValueError("图像摘要数量或长度不对")
        for j, (side, changes, rgb) in enumerate(zip(images[1:], row["changes"], row["rgb"], strict=True)):
            prior = rows[i-1]["rgb"][j][1] if i else 0
            count, total, peak, event = rgb
            if (len(changes) != 5 or not all(0 <= n <= 512**2 for n in changes[:4])
                    or not 0 <= changes[4] <= PIXELS or not 0 <= count <= PIXELS
                    or not 0 <= peak <= 255 or not max(count, peak) <= total <= count * 3 * peak
                    or (side == images[0]) != (count == 0) or not 0 <= event <= PIXELS*3*510
                    or (i == 0 and event != 0) or (i and not abs(total - prior) <= event <= total + prior)):
                raise ValueError("每帧差异与摘要不符")
    if [s[1] for s in switches] != [1, 2, 3, 2, 1, 0]:
        raise ValueError("未往返经过所有切分")
    result = dict(switches=switches)
    for region, subset in [("all", rows), ("blend", [r for r in rows if r["blend"]])]:
        result[region] = dict(frames=len(subset))
        for j, name in enumerate(CASES[1:]):
            diffs = [r["rgb"][j] for r in subset]
            changes = [r["changes"][j] for r in subset]
            result[region][name] = dict(
                depth_frames=sum(any(v[:4]) for v in changes),
                hdr_frames=sum(v[4] > 0 for v in changes),
                frames=sum(v[0] > 0 for v in diffs), pixels=sum(v[0] for v in diffs),
                error=sum(v[1] for v in diffs), peak=max(v[2] for v in diffs),
                temporal=sum(v[3] for v in diffs))
    return result


def compare_ranges(source, wide):
    """同一路线在实际近面与最宽近面下的受光结果。排除地面自遮挡造成的假通过。"""
    reports = [analyze(path) for path in (source, wide)]
    (normal, *a), (reference, *b) = [
        list(map(json.loads, path.read_text().splitlines())) for path in (source, wide)]
    if normal["wide"] or reference != dict(normal, wide=True):
        raise ValueError("光向、程序、设备或参考范围不同")
    coverage = [0] * 4
    reach, scales = [], []
    for row, ref in zip(a, b, strict=True):
        if any(row[key] != ref[key] for key in ("step", "distance", "layer", "sun", "splits", "blend")):
            raise ValueError("投影路线变化")
        layer = row["layer"]
        coverage[layer] += 1
        for sample in (row, ref):
            if sample["rgb"][-1][0] == 0 or sample["changes"][-1][4] == 0:
                raise ValueError("接收面或 HDR 缺少球影")
            if sample["rgba"][0] != sample["rgba"][1] or any(sample["changes"][0]):
                raise ValueError("完整面与实际生成器不一致")
            for i in range(layer, layer + 1 + int(row["blend"])):
                lo, hi = sample["caster_z"][i]
                if not (0 <= lo < hi <= 1 and sample["changes"][-1][i] > 0):
                    raise ValueError("当前级或融合级深度有裁剪或未写入")
        if len(row["spans"]) != 4:
            raise ValueError("缺少实际深度跨度")
        for span, rate, full, reference_rate in zip(
                row["spans"], row["depth_scale"], ref["spans"], ref["depth_scale"], strict=True):
            if not (0 < span <= full + .0002 and 0 < reference_rate <= rate + .00001 and 0 < rate <= 1):
                raise ValueError("扩展范围或偏置比例错误")
            if (not math.isclose(span*rate, full*reference_rate, abs_tol=.0002)
                    or not math.isclose(full*(1-reference_rate), 120, abs_tol=.0002)):
                raise ValueError("受光深度跨度或上游距离上限错误")
            reach.append(span*(1-rate))
            scales.append(rate)
    if not min(coverage) or not min(reach) < 119:
        raise ValueError("未覆盖所有级或两种拟合实际相同")
    return dict(layers=coverage, blend=reports[0]["blend"]["frames"],
                reach=[min(reach), max(reach)], scale=[min(scales), max(scales)],
                changed=sum(x["rgba"][1] != y["rgba"][1] for x, y in zip(a, b, strict=True)),
                unlit_changed=sum(x["rgba"][-1] != y["rgba"][-1] for x, y in zip(a, b, strict=True)))

if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    p.add_argument("--test", type=Path)
    p.add_argument("--oblique", action="store_true", help="另采集斜向光轨迹")
    p.add_argument("--reference", action="store_true", help="采集上游范围最大的深度对照")
    p.add_argument("--compare", type=Path, help="已采集的最宽范围 samples.jsonl，核对逐级深度及可见覆盖")
    args = p.parse_args()
    source = args.path
    if args.test:
        capture(args.path, args.test.resolve(strict=True), args.oblique, args.reference)
        source = args.path/"samples.jsonl"
    print(json.dumps(analyze(source), indent=2))
    if args.compare:
        print(json.dumps(compare_ranges(source, args.compare), indent=2))
