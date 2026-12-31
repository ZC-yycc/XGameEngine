"""同机比较多份 XGC Release 实窗程序。末项为候选，前面依次为基线及中间版本。"""
import argparse
import json
import math
from pathlib import Path
from statistics import mean

from analyze import mask
from parallel import check_workers, digest
from run import PROGRAMS, plan, run

CASES = ["100000d", "50000d", "100000s"]


def frame_stats(dt, percentile=99):
    """原始微秒值直接与 1/60 秒比，避免把 16.667 ms 四舍五入成通过。"""
    ordered = sorted(dt)
    if not ordered or ordered[0] <= 0:
        raise ValueError("没有有效帧时")

    def pct(p):
        return ordered[math.ceil(len(dt) * p / 100) - 1]

    return dict(fps=1e6 / mean(dt), p50_us=pct(50), p95_us=pct(95), p99_us=pct(99),
                worst_us=ordered[-1], late=sum(v * 60 > 1_000_000 for v in dt),
                passed=pct(percentile) * 60 <= 1_000_000 and sum(dt) * 60 <= len(dt) * 1_000_000)


def measure(folder, programs, threads, frames, long_frames, count, static_frames=None):
    paths = {p.stem: p.resolve(strict=True) for p in programs}
    hashes = {name: digest(path) for name, path in paths.items()}
    if len(set(hashes.values())) != len(programs):
        raise ValueError("每份程序须有不同的文件名和内容")
    folder.mkdir(parents=True)
    images = {}
    device = None
    candidate = programs[-1].stem
    passed = True
    with (folder / "samples.jsonl").open("x", encoding="utf-8", newline="\n") as out:
        def record(**fields):
            print(json.dumps(fields, separators=(",", ":")), file=out, flush=True)

        target = f"{count}d"
        counts = list(dict.fromkeys([target, *CASES]))
        short = plan(counts[:-1], 24, frames) + plan(counts[-1:], 24, static_frames or frames)
        long = plan([target], 24, long_frames)
        record(binaries=hashes, threads=threads or 1, default_threads=threads is None, percentile=99,
               plan=short, long_plan=long)
        for r in range(1, 7):
            order = list(paths) if r % 2 else list(reversed(paths))
            for name in ([candidate] if r == 6 else order):
                program = paths[name]
                batch = folder / f"{r}-{name}"
                if digest(program) != hashes[name]:
                    raise ValueError(program)
                PROGRAMS["xgc"] = program
                report = run(batch, "xgc", long if r == 6 else short, 300, threads)
                if digest(program) != hashes[name] or device not in (None, report["device"]):
                    raise ValueError(batch)
                device = report["device"]
                cases = report.pop("cases")
                record(round=r, side=name, **report)
                for key, sample in cases.items():
                    png = batch / f"{key}.png"
                    if key not in images:
                        mask(png)
                    image = digest(png)
                    if image != images.setdefault(key, image) or sample["draws"] != 1:
                        raise ValueError(f"{batch}/{key} 画面或绘制次数不一致")
                    workers = json.loads((batch / f"{key}.workers").read_text())
                    check_workers(key, workers, threads or 1, sample["frames"])
                    lines = (batch / f"{key}.csv").read_text().splitlines()
                    dt, update = zip(*(map(int, line.split(",")) for line in lines[1:]))
                    stats = frame_stats(dt)
                    record(round=r, side=name, case=key, png_sha256=image, workers=workers,
                           frame_us=dt, update_us=update, setup_us=int(lines[0].split(",")[0]),
                           draws=sample["draws"], **stats)
                    if name == candidate and key == f"{count}-1":
                        passed &= stats["passed"]
                        print(stats, flush=True)
    return passed


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("programs", type=Path, nargs="+")
    parser.add_argument("--threads", type=int, help="省略时从子进程环境移除 XGC_THREADS，验证默认单线程")
    parser.add_argument("--count", type=int, default=100000)
    parser.add_argument("--frames", type=int, default=100)
    parser.add_argument("--static-frames", type=int, help="单独延长每轮切场后的静态采样")
    parser.add_argument("--long-frames", type=int, default=6000)
    opts = parser.parse_args()
    if opts.static_frames is not None and opts.static_frames < opts.frames:
        parser.error("静态采样不能短于动态短测")
    if not 100 <= opts.count <= 800000:
        parser.error("独立动态物体数量应在 100 到 800000 之间")
    if ((opts.threads is not None and not 1 <= opts.threads <= 64)
            or opts.frames < 100 or opts.long_frames < 1000):
        parser.error("线程数须在 1 到 64 之间，短测至少 100 帧，长测至少 1000 帧")
    if not measure(opts.folder, opts.programs, opts.threads, opts.frames, opts.long_frames,
                   opts.count, opts.static_frames):
        raise SystemExit(f"候选未达到 {opts.count} 动态物体每轮 60 FPS 和 P99 预算")
