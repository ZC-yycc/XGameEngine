"""同机换序比较四级阴影和 TAA。预热、同步与回读边界见 mixed_motion.rs。"""
import argparse
import json
import os
from pathlib import Path
from statistics import median
import subprocess

from parallel import digest
from transform_queue import order


def capture(root, programs):
    files = {p.stem: p.resolve(strict=True) for p in programs}
    hashes = {k: digest(p) for k, p in files.items()}
    if not 1 <= len(programs) <= 2 or len(set(hashes.values())) != len(programs):
        raise ValueError("程序数量、名称或摘要不符")
    root.mkdir(parents=True)
    with (root/"samples.jsonl").open("x", encoding="utf8", newline="\n") as output:
        def write(**row):
            print(json.dumps(row, separators=(",", ":")), file=output, flush=True)

        write(binaries=hashes)
        for r, name in order(list(files)):
            folder = root/f"{name}-{r}"
            if digest(files[name]) != hashes[name]:
                raise ValueError("程序变化")
            subprocess.run([files[name], "--exact", "measure_mixed_taa", "--ignored", "--test-threads=1"],
                           env=dict(os.environ, XGC_MIXED_OUT=str(folder)), timeout=180, check=True)
            data = json.loads((folder/"timings.json").read_text(encoding="utf8"))
            hdr, final = folder/"input.hdr", folder/"resolved.rgba"
            if (hdr.stat().st_size != 1280*720*8 or final.stat().st_size != 1280*720*4
                    or digest(files[name]) != hashes[name]):
                raise ValueError("画面尺寸或程序变化")
            write(round=r, side=name, hdr=digest(hdr), rgba=digest(final), **data)


def verify(path):
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    hashes = head["binaries"]
    if (not 1 <= len(hashes) <= 2 or len(set(hashes.values())) != len(hashes)
            or any(len(bytes.fromhex(h)) != 32 for h in hashes.values())):
        raise ValueError("程序摘要不符")
    results = {name: [] for name in hashes}
    images = {}
    for row, (r, name) in zip(rows, order(list(hashes)), strict=True):
        if (row["round"] != r or row["side"] != name or row["device"] != rows[0]["device"]
                or row["hdr"] != rows[0]["hdr"] or row["shadow_draws"] != rows[0]["shadow_draws"]
                or len(row["shadow_draws"]) != 100 or min(row["shadow_draws"]) < 12
                or any(len(bytes.fromhex(row[k])) != 32 for k in ("hdr", "rgba"))
                or images.setdefault(name, row["rgba"]) != row["rgba"]):
            raise ValueError("采集顺序、设备、输入、阴影工作量或同版输出不符")
        clocks = ["taa_ns", "main_ns", "shadow_ns", "wall_us"]
        if "motion_ns" in row:
            clocks.append("motion_ns")
        for k in clocks:
            if len(row[k]) != (400 if k == "shadow_ns" else 100) or min(row[k]) <= 0:
                raise ValueError(f"通道计时缺失 {k}")
        results[name].append([median(row["taa_ns"]), sorted(row["taa_ns"])[98],
                              median(row["wall_us"]), sorted(row["wall_us"])[98]])
    return results


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    p.add_argument("--programs", type=Path, nargs="+")
    args = p.parse_args()
    if args.programs:
        capture(args.path, args.programs)
        args.path = args.path/"samples.jsonl"
    for name, values in verify(args.path).items():
        print(name, "TAA 中位/P99 ns，整帧中位/P99 us", *map(median, zip(*values, strict=True)))
