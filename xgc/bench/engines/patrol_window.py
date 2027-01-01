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


def capture(root, programs, actors, frames):
    files = {p.stem: p.resolve(strict=True) for p in programs}
    if len(files) != len(programs) or len(files) not in (1, 2):
        raise ValueError("需要一个单测程序或两个名称不同的程序")
    root.mkdir(parents=True)
    binaries = {side: digest(p) for side, p in files.items()}
    models = []
    for i, name in enumerate(MODELS):
        if Suit(bool(i)).write(root/name) != WORK[i]:
            raise ValueError("模型工作量变化")
        models.append(digest(root/name))
    with (root/"samples.jsonl").open("x", encoding="utf8", newline="\n") as out:
        print(json.dumps(dict(binaries=binaries, models=models, actors=actors, frames=frames)), file=out)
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
    images, results = {}, {}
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
                    or images.setdefault((kind, field), seq) != seq):
                raise ValueError(f"动作停滞或等价版本画面不符 {trial} {side} {kind} {field}")
        samples = row["samples"]
        if (len(samples) != frames or any(len(v) != 5 or v[0] <= 0 or v != sorted(v) for v in samples)):
            raise ValueError("采样或帧内顺序错误")
        times = sorted(v[-1] for v in samples)
        results.setdefault((side, kind), []).append([
            frames*1e9/sum(times), median(times)/1e6, times[(frames*99-1)//100]/1e6,
            max(times)/1e6, sum(t*60 > 10**9 for t in times),
        ])
    for field in ("hdr", "rgba"):
        for i in range(4):
            if len({images[kind, field][i] for kind in KINDS}) != 3:
                raise ValueError("三档衣物在画面中未产生区别")
    return results


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    p.add_argument("--programs", type=Path, nargs="+")
    p.add_argument("--actors", type=int, choices=[16, 64], default=64)
    p.add_argument("--frames", type=int, default=100)
    args = p.parse_args()
    if args.programs:
        capture(args.path, args.programs, args.actors, args.frames)
        args.path = args.path/"samples.jsonl"
    for key, rows in verify(args.path).items():
        print(*key, "FPS 与整帧中位、P99、最大耗时 ms、超期数",
              [[round(v, 3) for v in row] for row in rows])
