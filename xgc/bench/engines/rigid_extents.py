"""分离测量多模型刚体的分组包围、主通道与阴影矩阵写入。"""
import argparse
import json
import os
from pathlib import Path
from statistics import median
import subprocess

from parallel import digest
from transform_queue import order


SIZES = {"bounds": 3 * 1366 * 24, "main": 32769 * 96, "depth": 32769 * 64}
CASES = [(n, offset) for n in (1, 8) for offset in (0, 1)]


def capture(root, programs):
    files = {p.stem: p.resolve(strict=True) for p in programs}
    hashes = {side: digest(path) for side, path in files.items()}
    if not 1 <= len(programs) <= 2 or len(set(hashes.values())) != len(programs):
        raise ValueError("程序数量、名称或摘要不符")
    root.mkdir(parents=True)
    with (root/"samples.jsonl").open("x", encoding="utf8", newline="\n") as out:
        print(json.dumps(dict(binaries=hashes)), file=out)
        for trial, side in order(list(files)):
            folder = root/f"{trial}-{side}"
            program = files[side]
            if digest(program) != hashes[side]:
                raise ValueError("测量程序改变")
            subprocess.run([program, "--ignored", "measure_rigid_instance_bounds", "--test-threads=1"],
                           env=dict(os.environ, XGC_RIGID_OUT=str(folder)), check=True, timeout=120)
            if digest(program) != hashes[side]:
                raise ValueError("测量程序改变")
            for threads, offset in CASES:
                name = folder/f"{threads}-{offset}"
                snapshots = {}
                for ext, size in SIZES.items():
                    path = name.with_suffix("."+ext)
                    if path.stat().st_size != size:
                        raise ValueError("分组或实例数据长度不符")
                    snapshots[ext] = digest(path)
                rows = json.loads(name.with_suffix(".json").read_text(encoding="utf8"))
                sample = dict(side=side, trial=trial, threads=threads, offset=offset, rows=rows, **snapshots)
                print(json.dumps(sample, separators=(",", ":")), file=out, flush=True)


def verify(path):
    head, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    names = head["binaries"]
    if (not 1 <= len(names) <= 2 or len(set(names.values())) != len(names)
            or any(len(bytes.fromhex(h)) != 32 for h in names.values())):
        raise ValueError("程序摘要错误")
    plan = [(side, r, n, offset) for r, side in order(list(names)) for n, offset in CASES]
    reference, results = {}, {}
    for sample, case in zip(rows, plan, strict=True):
        side, _, threads, offset = case
        if tuple(sample[k] for k in ("side", "trial", "threads", "offset")) != case:
            raise ValueError("轮次或模型组不符")
        for key in SIZES:
            identity = key, offset if key == "bounds" else 0
            value = sample[key]
            if len(bytes.fromhex(value)) != 32 or reference.setdefault(identity, value) != value:
                raise ValueError("主通道、投射体或包围盒不一致")
        if len(sample["rows"]) != 100:
            raise ValueError("逐帧记录数不符")
        for ns, cycles, workers in sample["rows"]:
            if ns <= 0 or cycles < 0 or not (workers == 0 if threads == 1 else 1 <= workers <= threads):
                raise ValueError("时间、周期或线程数异常")
        wall, caller, used = zip(*sample["rows"])
        # 八线程的调用者周期不代表工作线程总成本。
        data = [median(wall)/1e6, sorted(wall)[98]/1e6, median(caller), min(used), max(used)]
        results.setdefault((side, threads, offset), []).append(data)
    if reference["bounds", 0] == reference["bounds", 1]:
        raise ValueError("偏心模型未改变范围")
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--programs", nargs="+", type=Path)
    args = parser.parse_args()
    if args.programs:
        capture(args.path, args.programs)
    for key, data in verify(args.path/"samples.jsonl" if args.programs else args.path).items():
        print(*key, "P50/P99 ms, caller cycles, workers min/max", [round(median(v), 4) for v in zip(*data)])
