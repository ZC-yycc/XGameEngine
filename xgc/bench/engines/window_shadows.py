"""四级实时阴影实窗，交替比较 Release 程序并逐相位核对空间及帧间误差。"""
import argparse
import json
from pathlib import Path

from PIL import Image, ImageChops

from mixed import CHANNELS, SIZES, error
from parallel import check_workers, digest
from run import PROGRAMS, run
from stability import frame_stats

PHASES = range(4)
PLAN = "9216 3 128 72 24 100\n"
KEY = "9216-3"


def image(folder, size, phase):
    raw = (folder / f"9216-{size}-{phase}.rgba").read_bytes()
    if len(raw) != 1280 * 720 * 4:
        raise ValueError("回读尺寸错误")
    return Image.frombytes("RGBA", (1280, 720), raw).convert("RGB")


def residual(a, b):
    # 8 位减法会截断负数。分别保留正负部，两帧正部差和负部差的绝对值之和等于
    # |(当前帧 - 参考帧) - (前一帧 - 前一参考帧)|，不会把真实的相机运动都计为闪烁。
    return ImageChops.subtract(a, b), ImageChops.subtract(b, a)


def score(folder, reference):
    scores = {}
    for size in (512, 1024):
        previous = None
        for phase in PHASES:
            ref = image(reference, 4096, phase)
            test = image(folder, size, phase)
            off = image(folder, 0, phase)
            if min(error(ref, off)[0], error(test, off)[0]) < CHANNELS:
                raise ValueError("缺少足够投影")
            values = error(test, ref)
            current = residual(test, ref)
            if previous is not None:
                values.append(sum(error(x, y)[0] for x, y in zip(current, previous, strict=True)))
            scores[f"{size}-{phase}"] = values
            previous = current
    return scores


def totals(scores, size):
    rows = [scores[f"{size}-{phase}"] for phase in PHASES]
    return [sum(row[i] for row in rows if i < len(row)) for i in range(3)]


def measure(folder, programs):
    paths = {p.stem: p.resolve(strict=True) for p in programs}
    hashes = {name: digest(path) for name, path in paths.items()}
    if len(set(hashes.values())) != len(programs):
        raise ValueError("每份程序须有不同文件名和内容")
    base, final = programs[0].stem, programs[-1].stem
    folder.mkdir(parents=True)
    images, scores = {}, {}
    device = None
    with (folder / "samples.jsonl").open("x", encoding="utf-8", newline="\n") as out:
        def record(**row):
            print(json.dumps(row, separators=(",", ":")), file=out, flush=True)

        record(binaries=hashes, plan=PLAN, threads=8, bodies=9216, receivers=1, models=3,
               materials=8, cascades=4, resolution=1024)
        for r in range(1, 6):
            for name in (paths if r % 2 else reversed(paths)):
                batch = folder / f"{r}-{name}"
                PROGRAMS["xgc"] = paths[name]
                report = run(batch, "xgc", PLAN, 180, 8)
                if digest(paths[name]) != hashes[name] or device not in (None, report["device"]):
                    raise ValueError(batch)
                device = report["device"]
                sample = report.pop("cases")[KEY]
                if sample["draws"] != 3:
                    raise ValueError("主绘制次数不符")
                shots = {f"{size}-{f}": digest(batch / f"9216-{size}-{f}.rgba")
                         for size in SIZES for f in PHASES}
                if len(set(shots.values())) != len(shots) or images.setdefault(name, shots) != shots:
                    raise ValueError("相位、阴影级别或画面确定性异常")
                if any(shots[f"0-{f}"] != images[base][f"0-{f}"] for f in PHASES):
                    raise ValueError("无阴影画面发生变化")
                if name not in scores:
                    scores[name] = score(batch, folder / f"1-{base}")
                    record(side=name, rgba_sha256=shots, errors=scores[name])
                data = (batch / f"{KEY}.csv").read_text().splitlines()
                dt, update = zip(*(map(int, l.split(",")) for l in data[1:]))
                workers = json.loads((batch / f"{KEY}.workers").read_text())
                check_workers(KEY, workers, 8, 100)
                record(round=r, side=name, frame_us=dt, update_us=update, workers=workers,
                       setup_us=int(data[0].split(",")[0]), draws=sample["draws"],
                       **report, **frame_stats(dt))
    # 顺序为基线、若干性能版、画质版及其后续性能改动。只允许一次整体画质变化。
    changed = False
    for name in paths:
        changed |= images[name] != images[base]
        if changed and images[name] != images[final]:
            raise ValueError(f"{name} 性能改动影响画面")
    for size in (512, 1024):
        before, after = totals(scores[base], size), totals(scores[final], size)
        print(size, before, after)
        if base != final and not all(b < a for a, b in zip(before, after, strict=True)):
            raise ValueError("空间误差或帧间误差未改善")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("programs", type=Path, nargs="+")
    opts = parser.parse_args()
    measure(opts.folder, opts.programs)
