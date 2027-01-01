"""两套带独立动作的巡检服角色，测量原生窗口及材质、蒙皮、形变和投影的成本。"""
import argparse
import json
import os
import subprocess
from pathlib import Path
from statistics import median

from parallel import digest
from patrol_asset import Suit
from transform_queue import order


KINDS = ("skin", "mix", "combined")
MODELS = ("Scout.glb", "Ranger.glb")
WORK = [[3916, 7660, 15], [4252, 8316, 15]]


def difference(folder, reference, i):
    # 读回已在计时区之外。只比较 RGB，避免不透明表面未用的 alpha 影响颜色统计。
    import numpy as np

    def rgb(base):
        return np.fromfile(base/f"frame-{i}.rgba", dtype=np.uint8).reshape(-1, 4)[:, :3]

    diff = np.abs(rgb(folder).astype(np.int16) - rgb(reference))
    return [int(np.count_nonzero(diff.any(axis=1))), int(diff.sum()), int(diff.max())]


def capture(root, programs, actors, frames, neutral=False, shading=False):
    files = {p.stem: p.resolve(strict=True) for p in programs}
    if len(files) != len(programs) or len(files) not in (1, 2):
        raise ValueError("需要一个单测程序或两个名称不同的程序")
    root.mkdir(parents=True)
    binaries = {side: digest(p) for side, p in files.items()}
    models = []
    for i, name in enumerate(MODELS):
        if Suit(bool(i)).write(root/name, neutral=neutral) != WORK[i]:
            raise ValueError("模型工作量变化")
        models.append(digest(root/name))
    with (root/"samples.jsonl").open("x", encoding="utf8", newline="\n") as out:
        head = dict(binaries=binaries, models=models, actors=actors, frames=frames)
        if neutral:
            head["neutral"] = True
        if shading:
            head["shading"] = True
        print(json.dumps(head), file=out)
        for trial, side in order(list(files)):
            for kind in KINDS:
                folder = root/f"{trial}-{side}-{kind}"
                folder.mkdir()
                for name in MODELS:
                    (folder/name).write_bytes((root/name).read_bytes())
                (folder/"plan.txt").write_text(f"{kind} {frames} {actors}", encoding="ascii")
                subprocess.run([files[side], "--patrol"], timeout=180, check=True,
                               env=dict(os.environ, GRID_DIR=str(folder.resolve()), XGC_THREADS="1"))
                config = (folder/"device.txt").read_text()
                if (digest(files[side]) != binaries[side] or "Vulkan 1280x720 vsync=0 threads=1" not in config
                        or [digest(folder/name) for name in MODELS] != models):
                    raise ValueError("输入、呈现方式或设备改变")
                record = json.loads((folder/"patrol.json").read_text())
                for field, stride in [("hdr", 8), ("rgba", 4)]:
                    paths = [folder/f"frame-{i}.{field}" for i in range(4)]
                    if any(p.stat().st_size != 1280*720*stride for p in paths):
                        raise ValueError("实窗或线性颜色读回不完整")
                    record[field] = list(map(digest, paths))
                if neutral:
                    reference = root/f"{trial}-{side}-skin"
                    record["error"] = [difference(folder, reference, i) for i in range(4)]
                row = dict(trial=trial, side=side, config=config, **record)
                print(json.dumps(row, separators=(",", ":")), file=out, flush=True)


def verify(path):
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    files = head["binaries"]
    n, frames = head["actors"], head["frames"]
    if (n not in (16, 64) or not 1 <= len(files) <= 2 or frames < 100
            or len(set(files.values())) != len(files) or len(set(head["models"])) != 2
            or any(len(bytes.fromhex(h)) != 32 for h in [*head["models"], *files.values()])):
        raise ValueError("程序或模型摘要和场景规模不符")
    plan = [(r, side, kind) for r, side in order(list(files)) for kind in KINDS]
    neutral, shading = head.get("neutral", False), head.get("shading", False)
    images, results, errors = {}, {}, {}
    for (trial, side, kind), row in zip(plan, rows, strict=True):
        if ((trial, side, kind) != (row["trial"], row["side"], row["kind"])
                or (row["device"], row["config"]) != (rows[0]["device"], rows[0]["config"])
                or "Vulkan 1280x720 vsync=0 threads=1" not in row["config"] or "Vulkan" not in row["device"]
                or row["actors"] != n or row["work"] != WORK or row["casters"] != 4*(n+1)
                or row["meshes"] != (0 if kind == "combined" else 2)
                or row["garments"] != {"skin": 0, "mix": n//4, "combined": n}[kind]
                or row["captures"] != list(range(24+frames, 28+frames))):
            raise ValueError("实窗组次、实体、骨骼、衣物或阴影量错误")
        for field in ("hdr", "rgba"):
            seq = row[field]
            if (len(seq) != 4 or len(set(seq)) != 4 or any(len(bytes.fromhex(h)) != 32 for h in seq)
                    or images.setdefault((side, kind, field), seq) != seq
                    or ((kind == "skin" or not shading) and images[next(iter(files)), kind, field] != seq)):
                raise ValueError(f"动作停滞或等价版本画面不符 {trial} {side} {kind} {field}")
        if neutral != ("error" in row):
            raise ValueError("缺失或意外出现等几何法线对照")
        if neutral:
            error = row["error"]
            if len(error) != 4 or errors.setdefault((side, kind), error) != error:
                raise ValueError("同一程序的等几何画面差异不稳定")
            for i, (count, total, peak) in enumerate(error):
                if (not 0 <= count <= 1280*720 or not 0 <= peak <= 255
                        or not max(peak, count) <= total <= 3*count*peak
                        or (count == 0) != (row["rgba"][i] == images[side, "skin", "rgba"][i])):
                    raise ValueError("画面差异与等几何基准不符")
        samples = row["samples"]
        if (len(samples) != frames or any(len(v) != 5 or v[0] <= 0 or v != sorted(v) for v in samples)):
            raise ValueError("采样或帧内顺序错误")
        times = sorted(v[-1] for v in samples)
        results.setdefault((side, kind), []).append([
            frames*1e9/sum(times), median(times)/1e6, times[(frames*99-1)//100]/1e6,
            max(times)/1e6, sum(t*60 > 10**9 for t in times),
        ])
    for side in files:
        for field in ("hdr", "rgba"):
            if not neutral and any(len({images[side, kind, field][i] for kind in KINDS}) != 3
                                   for i in range(4)):
                raise ValueError("三档衣物在画面中未产生区别")
    return results


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    p.add_argument("--programs", type=Path, nargs="+")
    p.add_argument("--actors", type=int, choices=[16, 64], default=64)
    p.add_argument("--frames", type=int, default=100)
    p.add_argument("--neutral", action="store_true", help="保留活动权重并清零位移，对照 GPU 蒙皮")
    p.add_argument("--shading", action="store_true", help="仅用于预期改变服装光照的比较，纯蒙皮仍须逐帧相同")
    args = p.parse_args()
    if args.programs:
        capture(args.path, args.programs, args.actors, args.frames, args.neutral, args.shading)
        args.path = args.path/"samples.jsonl"
    for key, rows in verify(args.path).items():
        print(*key, "FPS 与整帧中位、P99、最大耗时 ms、超期数",
              [[round(v, 3) for v in row] for row in rows])
