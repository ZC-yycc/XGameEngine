"""转向海岸的独立全帧读回。与同一版的短测和长测按帧对齐，绝不从读回进程取帧时。"""
import argparse
import json
import os
from pathlib import Path
from unittest.mock import patch

from parallel import check_workers, digest
import window_shadows as win


def capture(folder, exe, count, surface, extent, *, reference=None, wall_depth=False, wall_scan=None,
            grey_wall=None):
    if os.environ.get("XGC_GRID_LAYOUT") != "turn":
        raise ValueError("需要转向场景")
    plan = win.plan(count, 240)
    sha = digest(exe)
    material = win.surface_digest(surface)
    if reference is not None:
        prior = json.loads((reference/"frames.json").read_text())
        if (prior["layout"] != "turn" or prior["plan"] != plan or prior["extent"] != extent
                or prior["surface_sha256"] != material or len(prior["images"]) != 240):
            raise ValueError("几何对照需要相同场景、画幅、材质和完整转向轨迹")
        for i, expected in enumerate(prior["images"]):
            if digest(reference/f"turn-{i}.rgba") != expected:
                raise ValueError(f"对照原图 {i} 与记录不符")
    with patch.dict(win.PROGRAMS, xgc=exe.resolve()):
        row = win.run(folder, "xgc", plan, 900 if wall_scan else 300, 8, surface=surface,
                      extent=extent, turn_frames=True, turn_reference=reference, wall_depth=wall_depth,
                      wall_scan=wall_scan, grey_wall=grey_wall)
    if sha != digest(exe) or material != win.surface_digest(surface):
        raise ValueError("程序或项目材质发生变化")
    key = folder / f"{count}-3"
    layout, shadows = json.loads(key.with_suffix(".cascades").read_text())
    if layout != "turn":
        raise ValueError("未运行转向场景")
    win.check_cascades(layout, shadows, count, 240)
    workers = json.loads(key.with_suffix(".workers").read_text())
    check_workers(key.name, workers, 8, 240)
    width, height = win.EXTENTS[extent]
    images = []
    for frame in range(240):
        path = folder / f"turn-{frame}.rgba"
        if path.stat().st_size != width * height * 4:
            raise ValueError(f"转向帧 {frame} 尺寸不符")
        images.append(digest(path))
    if len(set(images)) != len(images):
        raise ValueError("转向序列有重复画面")
    report = dict(side=exe.stem, binary=sha, surface_sha256=material, layout=layout,
                  plan=plan, extent=extent, device=row["device"], workers=workers,
                  camera_culled=json.loads(key.with_suffix(".camera").read_text()),
                  shadow_work=shadows, images=images)
    if grey_wall is not None:
        if int(key.with_suffix(".grey").read_text()) != grey_wall:
            raise ValueError("中灰墙实测分辨率不符")
        report["grey_wall"] = grey_wall
    win.check_camera(report["camera_culled"], count, 240)
    with (folder/"frames.json").open("x", encoding="utf8", newline="\n") as out:
        print(json.dumps(report, separators=(",", ":")), file=out)
    return report


def verify(records, pair, long_run):
    """短测对齐前 100 帧，长测对齐整个回读周期。预热和四相位也保留逐帧工作量。"""
    head, *short = map(json.loads, pair.read_text().splitlines())
    meta, _, trial = map(json.loads, long_run.read_text().splitlines())
    n = head["bodies"]
    if (len(records) != 2 or [r["side"] for r in records] != list(head["binaries"])
            or meta["binaries"] != {records[-1]["side"]: records[-1]["binary"]}
            or head["layout"] != "turn" or meta["layout"] != "turn"
            or head["extent"] != meta["extent"] or head["surface_sha256"] != meta["surface_sha256"]
            or len(trial["frame_us"]) != 6000):
        raise ValueError("转向回读和计时程序不符")
    for record in records:
        name = record["side"]
        if (record["binary"] != head["binaries"][name] or record["layout"] != "turn"
                or record["plan"] != win.plan(n, 240) or record["device"] != trial["device"]
                or record["extent"] != head["extent"] or record["surface_sha256"] != head["surface_sha256"]
                or len(record["images"]) != 240 or len(set(record["images"])) != 240
                or any(len(bytes.fromhex(h)) != 32 for h in record["images"])):
            raise ValueError(f"转向序列参数不符 {name}")
        win.check_cascades("turn", record["shadow_work"], n, 240)
        win.check_camera(record["camera_culled"], n, 240)
        check_workers(f"{n}-3", record["workers"], 8, 240)
        repeats = [s for s in short if "round" in s and s["side"] == name]
        if len(repeats) != 5:
            raise ValueError("缺少短测")
        for field in ("camera_culled", "shadow_work"):
            values = record[field]
            if len(values) != 280 or any(s[field] != values[:124] + values[-16:] for s in repeats):
                raise ValueError(f"短测与读回的工作量不符 {name} {field}")
            if name == trial["side"] and values != trial[field][:264] + trial[field][-16:]:
                raise ValueError(f"长测与读回的工作量不符 {field}")
    before, after = records
    if before["images"] != after["images"] or before["shadow_work"] != after["shadow_work"]:
        raise ValueError("整段画面或投射工作发生改变")
    if any(before["camera_culled"]) or max(after["camera_culled"][24:264]) <= 0:
        raise ValueError("未验证完整提交与相机筛选")



def verify_visibility(proof, diff):
    """用另一次读回的差分逐帧核对像素数、通道总差和峰值。分开统计墙、动态体和不确定命中。"""
    frames = list(map(json.loads, proof.read_text().splitlines()))
    delta = list(map(json.loads, diff.read_text().splitlines()))
    if len(frames) != 240:
        raise ValueError("需要转向全程 240 帧")
    # 行依次为有遮挡的墙面、无挡墙面、有遮挡的刚体、无挡刚体、背面、未命中。
    # 列为变暗、变亮、有的通道增加而有的减少。
    totals = {key: [[0]*3 for _ in range(6)] for key in ("counts", "energy")}
    for i, (row, check) in enumerate(zip(frames, delta, strict=True)):
        if (type(row["step"]) is not int or type(row["peak"]) is not int
                or i != row["step"] or i != check["step"] or row["peak"] != check["peak"]):
            raise ValueError("几何记录与原帧错位")
        for key, label in (("counts", "changed"), ("energy", "total")):
            values = row[key]
            if (len(values) != 6 or any(len(t) != 3 for t in values)
                    or any(type(x) is not int or x < 0 for t in values for x in t)
                    or sum(map(sum, values)) != check[label]):
                raise ValueError("接影分类与逐像素差分不符")
            for a in range(6):
                for b in range(3):
                    totals[key][a][b] += values[a][b]
        for counts, energy in zip(row["counts"], row["energy"], strict=True):
            if any(not n <= v <= n*3*row["peak"] for n, v in zip(counts, energy, strict=True)):
                raise ValueError("分类绝对差总和越界")
        if row["peak"]:
            x, y, a, b = row["largest"]
            if (any(type(k) is not int for k in (x, y, a, b))
                    or not (0 <= x < 1920 and 0 <= y < 1080 and 0 <= a < 6 and 0 <= b < 3)
                    or row["energy"][a][b] < row["peak"]):
                raise ValueError("峰值位置或投影分类错误")
        elif row["largest"] is not None:
            raise ValueError("相同帧不应有峰值位置")
    return totals


def wall_coverage(proof, center):
    """同一墙面 4×4 覆盖直方图。最后一档保留打到其他表面的样点，不折算成亮暗。"""
    current = list(map(json.loads, proof.read_text().splitlines()))
    earlier = list(map(json.loads, center.read_text().splitlines()))
    if len(earlier) != 240:
        raise ValueError("缺少原来的中心样点")
    sums = {name: [[[0]*18 for _ in range(3)] for _ in range(2)] for name in ("counts", "energy")}
    for i, (frame, old) in enumerate(zip(current, earlier, strict=True)):
        if i != old["step"] or any(frame[k] != v for k, v in old.items()):
            raise ValueError("中心命中、差分或相机步号变化")
        for key, total in sums.items():
            matrix = frame["wall_" + key]
            for row, expected, bins in zip(matrix, old[key][:2], total, strict=True):
                for values, amount, dest in zip(row, expected, bins, strict=True):
                    if (len(values) != 18 or any(type(x) is not int or x < 0 for x in values)
                            or sum(values) != amount):
                        raise ValueError("墙面覆盖统计与中心样点不符")
                    for j, v in enumerate(values):
                        dest[j] += v
        for counts, energy in zip(frame["wall_counts"], frame["wall_energy"], strict=True):
            for pixels, differences in zip(counts, energy, strict=True):
                if any(not n <= d <= n*3*old["peak"] for n, d in zip(pixels, differences, strict=True)):
                    raise ValueError("墙面分档通道差超出范围")
    return sums

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--surface", type=Path, required=True)
    parser.add_argument("--extent", choices=win.EXTENTS, default="1920x1080")
    parser.add_argument("--count", type=int, choices=win.GRIDS, required=True)
    parser.add_argument("--reference", type=Path, help="旧版 240 帧转向原图目录，逐变化像素核对几何可见性")
    parser.add_argument("--wall-depth", action="store_true", help="只在无遮挡墙面变暗时重绘并检查颜色，保存帧参数与四级深度")
    parser.add_argument("--wall-scan", type=Path, help="按已核对的墙面记录反查三档阴影纹素和邻帧可见物体")
    parser.add_argument("--grey-wall", type=int, choices=(1024, 2048, 4096), help="用 18% 中灰墙回放独立转向序列")
    args = parser.parse_args()
    capture(args.folder, args.exe, args.count, args.surface, args.extent, reference=args.reference,
            wall_depth=args.wall_depth, wall_scan=args.wall_scan,
            grey_wall=args.grey_wall)
