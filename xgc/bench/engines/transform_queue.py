"""变换逐键写入与层级取键。原版单独量一次，两程序比较按进程换序。"""
import argparse
import json
from pathlib import Path
from statistics import median
import subprocess

from parallel import digest

COUNTS = (32, 2048, 4096, 175000)


def order(sides):
    for r in range(1, 6 if len(sides) == 2 else 2):
        for side in (sides if r % 2 else sides[::-1]):
            yield r, side


def capture(path, programs):
    files = {p.stem: p.resolve(strict=True) for p in programs}
    hashes = {k: digest(p) for k, p in files.items()}
    if not 1 <= len(programs) <= 2 or len(set(hashes.values())) != len(programs):
        raise ValueError("程序数量、名称或摘要不符")
    with path.open("x", encoding="utf8", newline="\n") as out:
        def write(**data):
            print(json.dumps(data, separators=(",", ":")), file=out, flush=True)

        write(binaries=hashes)
        for r, side in order(list(files)):
            if digest(files[side]) != hashes[side]:
                raise ValueError("程序有改动")
            result = subprocess.run([files[side], "--exact", "measure_transform_queue", "--ignored",
                                     "--nocapture", "--test-threads=1"], check=True,
                                    stdout=subprocess.PIPE, encoding="utf8", timeout=120)
            if digest(files[side]) != hashes[side]:
                raise ValueError("程序有改动")
            samples = [json.loads(line.split("DIRTY ", 1)[1])
                       for line in result.stdout.splitlines() if "DIRTY " in line]
            write(round=r, side=side, samples=samples)


def verify(path):
    header, *rows = map(json.loads, path.read_text(encoding="utf8").splitlines())
    hashes = header["binaries"]
    if (not 1 <= len(hashes) <= 2 or len(set(hashes.values())) != len(hashes)
            or any(len(bytes.fromhex(h)) != 32 for h in hashes.values())):
        raise ValueError("程序摘要不符")
    results = {side: {count: [] for count in COUNTS} for side in hashes}
    for row, (r, side) in zip(rows, order(list(hashes)), strict=True):
        if row["round"] != r or row["side"] != side:
            raise ValueError("换序不符")
        for sample, n in zip(row["samples"], COUNTS, strict=True):
            series = sample["ns"]
            if (sample["count"] != n or len(series) != 100
                    or any(len(pair) != 2 or any(type(t) is not int or t < 0 for t in pair)
                           for pair in series)):
                raise ValueError("场景或计时不符")
            write, drain = zip(*series, strict=True)
            results[side][n].append([median(write), median(drain), median(map(sum, series))])
    return results


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    p.add_argument("--programs", type=Path, nargs="+")
    args = p.parse_args()
    if args.programs:
        capture(args.path, args.programs)
    for name, cases in verify(args.path).items():
        for count, values in cases.items():
            print(name, count, "写 / 取 / 合计 ns", *map(median, zip(*values, strict=True)))
