"""交替执行多网格阴影用例，用同一基线 4096 阴影图给所有版本评分。"""
import argparse
import json
import os
import subprocess
from pathlib import Path
from statistics import median

from PIL import Image, ImageChops

from parallel import digest

PHASES = (0, 17, 53)
SIZES = (0, 512, 1024, 4096)
CHANNELS = 1280 * 720 * 3


def pixels(folder, size, phase):
    data = (folder / f"{size}-{phase}.rgba").read_bytes()
    if len(data) != 1280 * 720 * 4:
        raise ValueError(folder)
    return Image.frombytes("RGBA", (1280, 720), data).convert("RGB")


def error(a, b):
    """全图 8 位 RGB，保留绝对差与平方差整数和，避免阈值随版本变动。"""
    hist = ImageChops.difference(a, b).histogram()
    return [sum(n * (i % 256) ** p for i, n in enumerate(hist)) for p in (1, 2)]


def score(folder, reference):
    scores = {}
    for phase in PHASES:
        ref = pixels(reference, 4096, phase)
        off = pixels(folder, 0, phase)
        if error(ref, off)[0] < CHANNELS:
            raise ValueError("参考帧没有足够的实际投影")
        for size in (512, 1024):
            image = pixels(folder, size, phase)
            scores[f"{size}-{phase}"] = error(image, ref)
            if error(image, off)[0] < CHANNELS:
                raise ValueError("缺少实时阴影")
    return scores


def measure(folder, programs, rounds=5):
    if rounds < 5:
        raise ValueError("同机交替测量至少需要五轮")
    paths = {p.stem: p.resolve(strict=True) for p in programs}
    hashes = {name: digest(path) for name, path in paths.items()}
    if len(set(hashes.values())) != len(programs) or len(paths) < 2:
        raise ValueError("须提供基线、可选性能版本和画质候选，程序文件名、内容均不同")
    folder.mkdir(parents=True)
    base, final = programs[0].stem, programs[-1].stem
    reference = folder / f"1-{base}"
    env = os.environ.copy()
    env.pop("XGC_THREADS", None)
    env["RUST_TEST_THREADS"] = "1"
    images, errors = {}, {}
    device = None
    with (folder / "samples.jsonl").open("x", encoding="utf-8", newline="\n") as out:
        def record(**row):
            print(json.dumps(row, separators=(",", ":")), file=out, flush=True)

        record(binaries=hashes, width=1280, height=720, warmup=24, samples=100, rounds=rounds,
               bodies=880, receivers=1, models=3, materials=4, cascades=4, resolution=512)
        for r in range(1, rounds + 1):
            for name in (paths if r % 2 else reversed(paths)):
                batch = folder / f"{r}-{name}"
                binary = paths[name]
                env["XGC_MIXED_OUT"] = str(batch.resolve())
                subprocess.run([binary, "--ignored", "--nocapture"], env=env, cwd=binary.parent,
                               check=True, timeout=180, stdout=subprocess.DEVNULL)
                if digest(binary) != hashes[name]:
                    raise ValueError(binary)
                stats = json.loads((batch / "timings.json").read_text())
                if name == final and set(stats["shadow_draws"]) != {12}:
                    raise ValueError("候选未按三种模型合批")
                if device not in (None, stats["device"]):
                    raise ValueError("设备发生变化")
                device = stats["device"]
                shots = {f"{n}-{f}": digest(batch / f"{n}-{f}.rgba") for n in SIZES for f in PHASES}
                if images.setdefault(name, shots) != shots:
                    raise ValueError(f"{batch} 重复运行画面不一致")
                if name != final and shots != images[base]:
                    raise ValueError(f"{batch} 性能改动影响画面")
                if any(shots[f"0-{f}"] != images[base][f"0-{f}"] for f in PHASES):
                    raise ValueError(f"{batch} 无阴影画面改变")
                if len(set(shots.values())) != len(shots):
                    raise ValueError("相位或阴影分辨率未生效")
                if name not in errors:
                    errors[name] = score(batch, reference)
                    record(side=name, rgba_sha256=shots, rgb_errors=errors[name])
                record(round=r, side=name, **stats)
                print(batch.name, "wall us", median(stats["wall_us"]), "draws", max(stats["shadow_draws"]),
                      "main ns", median(stats["main_ns"]), flush=True)
    for case, values in errors[base].items():
        new = errors[final][case]
        print(case, "MAE", values[0] / CHANNELS, new[0] / CHANNELS)
        if not all(v < before for v, before in zip(new, values)):
            raise ValueError(f"{case} 画质未改善")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("programs", type=Path, nargs="+")
    parser.add_argument("--rounds", type=int, default=5, help="交替比较轮数，至少五轮")
    opts = parser.parse_args()
    measure(opts.folder, opts.programs, opts.rounds)
