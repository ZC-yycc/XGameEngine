"""分别核对单模型刚体的时域运动与多模型海岸第四级深度。计时只取独立深度回放的设备时间戳。"""
import argparse
import json
import math
import os
import struct
import subprocess
from pathlib import Path
from statistics import median
from unittest.mock import patch

from coast_probe import depth_coverage, KEYS
from parallel import digest, check_workers
import run
import window_shadows as win


def write(path, row):
    with path.open("x", encoding="utf8", newline="\n") as out:
        print(json.dumps(row, separators=(",", ":")), file=out)


def motion(root, test):
    folder = root / "motion"
    sha = digest(test)
    subprocess.run([test, "--exact", "moving_blocks_match_full_frames_and_keep_history",
                    "--nocapture", "--test-threads=1"], check=True, timeout=300,
                   env=dict(os.environ, XGC_CLUSTER_OUT=str(folder)))
    if digest(test) != sha:
        raise ValueError("运动测试程序有变化")
    steps = list(map(json.loads, (folder/"work.jsonl").read_text().splitlines()))
    if len(steps) != 320:
        raise ValueError("帧数不对")
    images = []
    for i in range(320):
        paths = [folder/f"{i}-{k}.rgba" for k in (0, 1, 8)]
        if any(p.stat().st_size != 192*108*4 for p in paths):
            raise ValueError("运动帧尺寸不对")
        images.append([digest(p) for p in paths])
        if len(set(images[-1])) != 1:
            raise ValueError(f"第 {i} 帧画面不同")
    write(root/"motion.jsonl", dict(binary=sha, device=(folder/"device.txt").read_text(),
                                   size=[192, 108], instances=8221, images=images, work=steps))


def depth_error(reference, candidate):
    """单列覆盖变化和双方都覆盖的深度偏差，不能把清屏值当成几何深度。"""
    if len(reference) != len(candidate) or not reference or len(reference) % 4:
        raise ValueError("回放深度尺寸不同或损坏")
    lost = gained = common = 0
    delta = []
    for (x,), (y,) in zip(struct.iter_unpack("<f", reference),
                          struct.iter_unpack("<f", candidate), strict=True):
        if not (0 <= x <= 1 and 0 <= y <= 1):
            raise ValueError("回放深度越界")
        if x < 1 and y < 1:
            common += 1
            if x != y:
                delta.append(abs(x - y))
        elif x < 1:
            lost += 1
        elif y < 1:
            gained += 1
    delta.sort()
    return dict(lost=lost, gained=gained, common=common, changed=len(delta),
                changed_p99=delta[math.ceil(.99 * len(delta)) - 1] if delta else 0,
                worst=delta[-1] if delta else 0)


def projected_spheres(planes, side):
    """从第四级正交投影与每个球体的三列基向量求解析椭圆的横纵直径，单位为阴影纹素。"""
    light = struct.unpack_from("<16f", planes[0].read_bytes(), 448)
    if light[3::4] != (0, 0, 0, 1):
        raise ValueError("需要第四级正交投影")
    spans = []
    for model in struct.iter_unpack("<16f", planes[1].read_bytes()[21847 * 64:]):
        # 内建球体直径为 1。按矩阵行向量的长度求范围，取投影后较长的一边。
        def diameter(row):
            return math.hypot(*(sum(light[row+4*k]*model[j+k] for k in range(3))
                                for j in (0, 4, 8))) * side / 2
        spans.append(max(diameter(0), diameter(1)))
    if len(spans) != 10922 or not all(math.isfinite(s) and s > 0 for s in spans):
        raise ValueError("球体矩阵或数量异常")
    return [min(spans), median(spans), max(spans)]


def far(root, test, grid, surface):
    capture, replay = root / "capture", root / "replay"
    extent = "1920x1080"
    count = 32768
    key = "1024-0"
    source = capture / f"{count}-{key}"
    hashes = digest(grid), digest(test), win.surface_digest(surface)
    with patch.dict(run.PROGRAMS, xgc=grid.resolve()), patch.dict(
            os.environ, XGC_GRID_LAYOUT="interleaved", XGC_GRID_PROBE=key):
        for switch in ("TRACE", "DEVICE", "LAYERS", "FINAL_HDR"):
            os.environ.pop("XGC_GRID_" + switch, None)
        window = run.run(capture, "xgc", win.plan(count), 300, 8, surface=surface, extent=extent)
    layout, work = json.loads((capture/f"{count}-3.cascades").read_text())
    workers = json.loads((capture/f"{count}-3.workers").read_text())
    check_workers(f"{count}-3", workers, 8, 100)
    win.check_cascades(layout, work, count, 100)
    if layout != "interleaved" or window["cases"][f"{count}-3"]["draws"] != 3:
        raise ValueError("需要交错海岸的三种模型")
    planes = [source.with_suffix(s) for s in (".frame", ".casters", ".depth")]
    before = list(map(digest, planes))
    subprocess.run([test, "--exact", "shadow::tests::far::measure_far_depth", "--ignored",
                    "--nocapture", "--test-threads=1"], check=True, timeout=300,
                   env=dict(os.environ, XGC_FAR_CAPTURE=str(source), XGC_FAR_OUT=str(replay)))
    if hashes != (digest(grid), digest(test), win.surface_digest(surface)) or before != list(map(digest, planes)):
        raise ValueError("实窗、测试程序、工程材质或回放输入发生变化")
    report = json.loads((replay/"report.json").read_text())
    depths = {}
    for path in sorted(replay.glob("*.depth")):
        pixels = path.read_bytes()
        if len(pixels) != 1024*1024*4:
            raise ValueError("单层深度尺寸不对")
        if path.stem == "reject":
            if any(pixels):
                raise ValueError("零深度仍有写入")
            covered = 0
        else:
            covered = 0
            for z, in struct.iter_unpack("<f", pixels):
                if not 0 <= z <= 1:
                    raise ValueError("回放深度越界")
                covered += z < 1
        depths[path.stem] = [digest(path), covered]
    depth = depth_coverage(planes[2], 1024)
    last = depth["layers"][-1]
    if depths["all"] != [last["sha256"], last["covered"]]:
        raise ValueError("实窗和回放的第四级深度不同")
    errors = {}
    for label, _ in report["proxies"]:
        errors[label] = {
            key: depth_error((replay/f"{key}.depth").read_bytes(),
                             (replay/f"{stem}.depth").read_bytes())
            for key, stem in (("all", label), ("sphere", f"{label}-sphere"))
        }
    images = {k: digest(capture / f"{count}-{k}.rgba") for k in sorted(KEYS)}
    write(root/"far.jsonl", dict(**report, grid=hashes[0], binary=hashes[1], surface=hashes[2],
          plan=win.plan(count), key=key, window=window["device"], layout=layout,
          workers=workers, shadow_work=work, rgba_sha256=images, planes=before, depth=depth, replay=depths,
          sphere_texels=projected_spheres(planes, 1024), errors=errors))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("test", type=Path)
    parser.add_argument("--grid", type=Path)
    parser.add_argument("--surface", type=Path)
    args = parser.parse_args()
    if bool(args.grid) != bool(args.surface):
        parser.error("深度回放需要同时传入实窗和工程材质")
    args.root.mkdir(parents=True)
    if args.grid:
        far(args.root, args.test, args.grid, args.surface)
    else:
        motion(args.root, args.test)
