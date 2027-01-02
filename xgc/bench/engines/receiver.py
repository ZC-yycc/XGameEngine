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


def capture(folder, test, oblique):
    binary, shader = digest(test), digest(RAIN)
    route = "oblique" if oblique else "cascade"
    subprocess.run([test, "--exact", f"shadow::tests::receiver::measure_{route}_receivers",
                    "--ignored", "--nocapture", "--test-threads=1"], check=True, timeout=600,
                   env=dict(os.environ, XGC_RECEIVER_OUT=str(folder)))
    if binary != digest(test) or shader != digest(RAIN):
        raise ValueError("采集期间程序或着色器改变")
    header, *rows = map(json.loads, (folder/"receiver.jsonl").read_text().splitlines())
    if len(rows) != FRAMES or header["oblique"] != oblique:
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


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    p.add_argument("--test", type=Path)
    p.add_argument("--oblique", action="store_true", help="另采集斜向光轨迹")
    args = p.parse_args()
    source = args.path
    if args.test:
        capture(args.path, args.test.resolve(strict=True), args.oblique)
        source = args.path/"samples.jsonl"
    print(json.dumps(analyze(source), indent=2))
