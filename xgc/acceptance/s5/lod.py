"""多级 LOD 边界实测。首次提交、同一画面和整段墙钟分别核对。"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import time

from capture_first import ASSETS, ROOT, checked_image, digest, manifest

HERE = Path(__file__).resolve().parent
RECEIPT = HERE / "lod.json"
NAMES = [f"zone-{n:03}.glb" for n in range(24)]
# S5 原始夹具前 24 份，按文件名、长度、SHA-256 拼行。只读新副本的头部后进测量。
FIXTURE = "f3c611cd7ebfa8e0f1ecf3829dcfb393db5e3ed6937b52f6b9e9193d8f1e7006"
ORDER = ["base", "head", "head", "base"] * 2 + ["base", "head"]
TEST = "prefetch::approach::measure_entry"
ROW = re.compile(r"LOD zone=(\d+) far_ready=(true|false) near_ready=(true|false) "
                 r"far_ns=([1-9]\d*) near_ns=([1-9]\d*) far_rgba=([0-9a-f]{8}) near_rgba=([0-9a-f]{8})")


def capture(directory, executables):
    directory.mkdir()
    hashes = {side: digest(exe) for side, exe in executables.items()}
    env = {k: v for k, v in os.environ.items() if not k.startswith("XGC_S5_")}
    runs = []
    for n, side in enumerate(ORDER):
        root = directory / f"{n}-{side}"
        copy = subprocess.run(["robocopy.exe", ROOT / ASSETS, root, *NAMES,
                               "/J", "/R:0", "/W:0", "/NP", "/NFL", "/NDL"],
                              stdout=subprocess.PIPE)
        (directory / f"{n}.copy").write_bytes(copy.stdout)
        if copy.returncode != 1:
            raise RuntimeError(f"新目录复制失败 {n}，退出码 {copy.returncode}")
        env["XGC_LOD_ASSETS"] = str(root.resolve())
        exe = executables[side]
        sha = hashes[side]
        path = directory / f"{n}.log"
        with checked_image(exe, sha, directory / f"{n}.image-check.json"):
            start = time.time_ns()
            with path.open("xb") as log:
                subprocess.run([exe, TEST, "--exact", "--ignored", "--nocapture", "--test-threads=1"],
                               env=env, stdout=log, stderr=subprocess.STDOUT, check=True, timeout=180)
            stop = time.time_ns()
        rows = manifest(root)
        body = path.read_text(encoding="utf8").splitlines()
        runs.append(dict(side=side, exe_sha256=sha, start=start, stop=stop, copy="robocopy /J",
                         files=rows, log=body))
        print(n, side, next(line for line in body if line.startswith("LOD meshes=")), flush=True)
    return runs


def verify(runs):
    assert [r["side"] for r in runs] == ORDER
    assert len({r["exe_sha256"] for r in runs}) == 2
    for side in ("base", "head"):
        assert len({r["exe_sha256"] for r in runs if r["side"] == side}) == 1
    identities, pictures, devices, timings = set(), set(), set(), set()
    metrics = []
    stop = 0
    for r in runs:
        assert re.fullmatch(r"[0-9a-f]{64}", r["exe_sha256"])
        assert stop < r["start"] < r["stop"] and r["copy"] == "robocopy /J"
        stop = r["stop"]
        rows = r["files"]
        assert [row[0] for row in rows] == NAMES
        table = hashlib.sha256()
        for name, size, sha, key in rows:
            assert re.fullmatch(r"[0-9a-f]+:[1-9a-f][0-9a-f]*", key) and key not in identities
            identities.add(key)
            table.update(f"{name} {size} {sha}\n".encode())
        assert table.hexdigest() == FIXTURE
        lines = [s for s in r["log"] if s]
        assert len(lines) == 17 and lines[0] == "running 1 test"
        prefix = f"test {TEST} ... LOD bytes=402757824 adapter="
        assert lines[1].startswith(prefix) and re.search(r"device_type: (Discrete|Integrated)Gpu,", lines[1])
        devices.add(lines[1])
        assert lines[-2] == "ok" and lines[-1].startswith("test result: ok. 1 passed; 0 failed; 0 ignored;")
        far, near, pixels = [], [], []
        for i, line in enumerate(lines[2:14]):
            match = ROW.fullmatch(line)
            assert match and int(match[1]) == i
            assert match[2] == ("true" if r["side"] == "head" else "false") and match[3] == "true"
            far.append(int(match[4]))
            near.append(int(match[5]))
            pixels.extend(match.group(6, 7))
        assert len(set(pixels)) == 24 and "000000ff" not in pixels
        pictures.add(tuple(pixels))
        timings.add(tuple(far + near))
        total = re.fullmatch(r"LOD meshes=24 colors=24 wall_ns=([1-9]\d*)", lines[14])
        assert total
        wall = int(total[1])
        assert sum(far) + sum(near) < wall < stop - r["start"]
        metrics.append((median(far), max(far), median(near), max(near), wall))
    assert len(devices) == len(pictures) == 1 and len(timings) == len(ORDER)
    return metrics


def report(runs):
    metrics = verify(runs)
    print("ms: far_median far_max near_median near_max wall")
    for side in ("base", "head"):
        group = [m for m, r in zip(metrics, runs) if r["side"] == side]
        for row in group:
            print(side, *(round(v / 1e6, 4) for v in row))
        print(side, "median", *(round(median(col) / 1e6, 4) for col in zip(*group)))


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("复核不可关闭断言")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--capture", type=Path, help="在新目录下逐轮采集独立副本")
    parser.add_argument("--base", type=Path)
    parser.add_argument("--head", type=Path)
    args = parser.parse_args()
    if args.capture:
        if not args.base or not args.head:
            parser.error("采集需要 --base 和 --head")
        runs = capture(args.capture, {"base": args.base.resolve(), "head": args.head.resolve()})
        report(runs)
        with (args.capture / RECEIPT.name).open("x", encoding="utf8", newline="\n") as file:
            json.dump(runs, file, indent=2)
            file.write("\n")
    else:
        report(json.loads(RECEIPT.read_text(encoding="utf8")))
