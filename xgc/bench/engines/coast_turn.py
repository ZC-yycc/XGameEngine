"""转向海岸的独立全帧读回。与同一版的短测和长测按帧对齐，绝不从读回进程取帧时。"""
import argparse
import json
import os
from pathlib import Path
from unittest.mock import patch

from parallel import check_workers, digest
import window_shadows as win


def capture(folder, exe, count, surface, extent):
    if os.environ.get("XGC_GRID_LAYOUT") != "turn":
        raise ValueError("需要转向场景")
    plan = win.plan(count, 240)
    sha = digest(exe)
    material = win.surface_digest(surface)
    with patch.dict(win.PROGRAMS, xgc=exe.resolve()):
        row = win.run(folder, "xgc", plan, 300, 8, surface=surface, extent=extent, turn_frames=True)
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


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--surface", type=Path, required=True)
    parser.add_argument("--extent", choices=win.EXTENTS, default="1920x1080")
    parser.add_argument("--count", type=int, choices=win.GRIDS, required=True)
    args = parser.parse_args()
    capture(args.folder, args.exe, args.count, args.surface, args.extent)
