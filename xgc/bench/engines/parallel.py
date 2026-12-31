"""使用同一份 XGC Release 可执行文件，逐轮反转配置顺序，逐档校验图像和实际并行度。"""
import argparse
import csv
import hashlib
import json
from statistics import median

from analyze import mask, summarize
from run import OUT, PROGRAMS, plan, run


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check_workers(key, counts, threads, frames):
    n, mode = map(int, key.split("-"))
    if len(counts) != frames or not all(0 <= c <= threads for c in counts):
        raise ValueError((key, counts))
    # 两档静态场景预热后都应复用绘制表，相机移动不需要重新打包网格。
    if threads == 1 or n < 8192 or mode in (0, 2):
        if any(counts):
            raise ValueError(f"{key} 串行或缓存命中时意外使用了线程池")
    elif max(counts) < 2:
        raise ValueError(f"{key} 未观测到多线程工作")


def paired_delta(base, samples):
    return round(median(100 * (b["fps"] / a["fps"] - 1)
                        for a, b in zip(base, samples, strict=True)), 3)


def measure(opt):
    cases = plan(opt.counts, opt.warm, opt.frames)
    batch = OUT / opt.batch
    batch.mkdir(parents=True)
    player = PROGRAMS["xgc"]
    sha = digest(player)
    images, rows = {}, {}
    device = None
    with (batch / "samples.jsonl").open("x", encoding="utf-8", newline="\n") as f:
        def record(**entry):
            print(json.dumps(entry, separators=(",", ":")), file=f, flush=True)

        record(options=vars(opt), binary_sha256=sha)
        for r in range(1, opt.rounds + 1):
            order = opt.threads if r % 2 else reversed(opt.threads)
            for threads in order:
                folder = batch / f"{r}-{threads}"
                if digest(player) != sha:
                    raise ValueError("基准程序发生变化")
                report = run(folder, "xgc", cases, opt.timeout, threads)
                gpu = report["device"].rsplit(" threads=", 1)[0]
                if device is not None and gpu != device:
                    raise ValueError(gpu)
                device = gpu
                results = report.pop("cases")
                record(round=r, threads=threads, **report)
                for key, sample in results.items():
                    png = folder / f"{key}.png"
                    if key not in images:
                        mask(png)
                    image = digest(png)
                    if image != images.setdefault(key, image) or sample["draws"] != 1:
                        raise ValueError(f"{folder}/{key} 画面或绘制次数不一致")
                    counts = json.loads((folder / f"{key}.workers").read_text())
                    check_workers(key, counts, threads, opt.frames)
                    sample["workers"] = median(counts)
                    rows.setdefault((key, threads), []).append(sample)
                    lines = (folder / f"{key}.csv").read_text().splitlines()
                    dt, update = zip(*(map(int, line.split(",")) for line in lines[1:]))
                    record(round=r, threads=threads, case=key, png_sha256=image,
                           setup_us=int(lines[0].split(",")[0]), draws=sample["draws"],
                           frame_us=dt, update_us=update, workers=counts)
    if digest(player) != sha:
        raise ValueError("基准程序发生变化")
    summary = [dict(case=k, threads=t, **summarize(v),
                    paired_fps_pct=paired_delta(rows[k, 1], v),
                    workers=median(s["workers"] for s in v)) for (k, t), v in rows.items()]
    with (batch / "summary.csv").open("x", encoding="utf-8", newline="") as f:
        writer = csv.DictWriter(f, list(summary[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(summary)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("batch")
    parser.add_argument("counts", nargs="+")
    parser.add_argument("--threads", type=int, nargs="+", default=[1, 4])
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--warm", type=int, default=24)
    parser.add_argument("--frames", type=int, default=100)
    parser.add_argument("--timeout", type=int, default=300)
    args = parser.parse_args()
    if (args.rounds < 1 or args.timeout < 1 or args.threads[0] != 1
            or len(set(args.threads)) != len(args.threads) or len(args.threads) < 2
            or not all(1 <= n <= 64 for n in args.threads)):
        parser.error("轮数、超时须为正，线程数须从 1 开始，至少两种且在 1 到 64 之间，不能重复")
    measure(args)
