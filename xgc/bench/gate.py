"""同机交替复测两个提交现有的 Release 微基准。仅比较本次两份进程的结果。"""

import argparse
import json
import os
import re
import statistics
import subprocess
import tempfile
from decimal import Decimal
from pathlib import Path

HERE = Path(__file__).resolve().parents[1]
WORKLOADS = {
    "import_1gb": ("xgc-render", "import_1gb",
                   r"models=64 source=1074020864 rgba=1073741824 workers=[14]"),
    "query_1m_reads": ("xgc-world", "m0_bench", r"reads=1000000 sum=499999500000"),
    "transform_100k": ("xgc-sim", "m0_bench", r"entities=100000 max_depth=16 threads=1"),
    "schema_export": ("xgc-xtask", "m0_bench", r"types=[1-9]\d* bytes=[1-9]\d*"),
    "hash_100k": ("xgc-world", "hash_100k", r"entities=100000 original=([0-9a-f]{16}) modified=([0-9a-f]{16})"),
    "command_10k": ("xgc-world", "command_10k", r"entities=10000 commands=10000 inverses=10000"),
    "snapshot_10k": ("xgc-store", "snapshot_10k", r"entities=10000 components=30000 bytes=902113"),
    "physics_5k": ("xgc-sim", "physics_5k", r"dynamic=5000 awake=5000 steps=25 skips=0"),
    "script_dispatch_10k": ("xgc-script", "script_dispatch_10k",
                            r"entities=10000 mounts=10000 frames=16 writes=160000"),
}
# 托管机没有可计量的真实显卡。显卡机显式选这组，同样独立构建和交替执行。
GPU_WORKLOADS = {
    "render_submit_100k": ("xgc-render", "render_submit_100k",
                            r"submitted=100000 culled=0 draws=2 pixels=([0-9a-f]{16}),(?!\1)[0-9a-f]{16} "
                            r"gpu=\w+/(?:DiscreteGpu|IntegratedGpu)/.+"),
}
BUDGETS_NS = {
    "import_1gb": 60_000_000_000,
    "render_submit_100k": 1_500_000,
    "hash_100k": 1_000_000,
    "command_10k": 5_000_000,
    "snapshot_10k": 20_000_000,
    "script_dispatch_10k": 500_000,
    "physics_5k": 4_000_000,
}


# M5 新增的探针在基线中可能还不存在，复测与签入验证共用这份清单。
def probes(workloads):
    files = {Path("crates", package, "tests", target + ".rs")
             for package, target, _ in workloads.values() if target != "m0_bench"}
    if "import_1gb" in workloads:
        files.add(Path("crates/xgc-render/tests/support/textured_glb.rs"))
    if "script_dispatch_10k" in workloads:
        files.add(Path("tests/support/scratch.rs"))
    return sorted(files)


def duration_ns(value):
    duration = re.fullmatch(r"(\d+(?:\.\d+)?)(ns|µs|us|ms|s)", value)
    if not duration:
        raise ValueError(f"无法识别计时 {value}")
    unit = {"ns": 1, "µs": 1000, "us": 1000, "ms": 10**6, "s": 10**9}
    return int(Decimal(duration[1]) * unit[duration[2]])


def parse(name, text):
    _, target, workload = (WORKLOADS | GPU_WORKLOADS)[name]
    marker = f"M0 {name} " if target == "m0_bench" else f"M5 {name} "
    if text.count(marker) != 1 or "test result: ok. 1 passed; 0 failed; 0 ignored;" not in text:
        raise ValueError(f"{name} 没有唯一的成功结果")
    line = text.split(marker)[1].splitlines()[0]
    if name == "hash_100k":
        match = re.fullmatch(r"(.+) reads=(\d+) samples_ns=(\[.*?\]) dirty_ns=(\[.*?\])", line)
        hashes = match and re.fullmatch(workload, match[1])
        if not hashes or hashes[1] == hashes[2]:
            raise ValueError(f"{name} 规模或状态哈希变化 {line}")
        reads = int(match[2])
        if not 1 <= reads <= 1 << 20 or reads & (reads - 1):
            raise ValueError(f"{name} 读取批次异常")
        samples, dirty = json.loads(match[3]), json.loads(match[4])
        for values in (samples, dirty):
            if (len(values) != 9 or not all(type(t) is int and t > 0 for t in values)
                    or values != sorted(values)):
                raise ValueError(f"{name} 计时样本异常")
        return {"workload": match[1], "reads": reads, "median_ns": samples[4] / reads,
                "batch_ns": samples, "dirty_ns": dirty}
    match = re.fullmatch(r"(.+) median=(\S+) min=(\S+) max=(\S+) samples=\[(.+)\]", line)
    if not match or not re.fullmatch(workload, match[1]):
        raise ValueError(f"{name} 规模或输出变化 {line}")
    samples = [duration_ns(t) for t in match[5].split(", ")]
    if (len(samples) != 9 or samples != sorted(samples) or samples[0] <= 0
            or [samples[4], samples[0], samples[-1]] != list(map(duration_ns, match.group(2, 3, 4)))):
        raise ValueError(f"{name} 采样数、区间或中位数不一致")
    return {"workload": match[1], "median_ns": samples[4], "samples_ns": samples}


def build(root, workloads):
    for probe in probes(workloads):
        source = root / probe
        if not source.is_file() or source.read_text(encoding="utf8") != (HERE / probe).read_text(encoding="utf8"):
            raise ValueError(f"请在独立的基线检出中放入同一份 {probe}")
    args = ["cargo", "test", "--locked", "--release", "--no-run", "--message-format=json"]
    for package in sorted({w[0] for w in workloads.values()}):
        args.extend(["-p", package])
    for target in sorted({w[1] for w in workloads.values()}):
        args.extend(["--test", target])
    run = subprocess.run(args, cwd=root, check=True,
                         stdout=subprocess.PIPE, encoding="utf8")
    binaries = {}
    for line in run.stdout.splitlines():
        item = json.loads(line)
        if item.get("executable"):
            package = Path(item["target"]["src_path"]).parents[1].name
            binaries[package, item["target"]["name"]] = Path(item["executable"])
    if not {w[:2] for w in workloads.values()}.issubset(binaries):
        raise ValueError(f"未生成全部基准 {root}")
    return binaries


def run_probe(exe, name, env):
    result = subprocess.run([exe, name, "--exact", "--ignored", "--nocapture", "--test-threads=1"],
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf8", env=env)
    if result.returncode:
        raise RuntimeError(f"{name} 执行失败 {result.stdout}")
    return result.stdout


def measure(exe, name, env):
    return parse(name, run_probe(exe, name, env))


def compare(name, sample):
    # 先跑完两份构建，再独占计量。每对取相对变化，抵消机器速度及缓慢的频率漂移。
    pairs = []
    blocks = []
    reference = None
    for _ in range(2):
        for _ in range(5):
            order = ("base", "head") if len(pairs) % 2 == 0 else ("head", "base")
            pair = {side: sample(side, name) for side in order}
            if name in GPU_WORKLOADS:
                reference = reference or pair["base"]["workload"]
                if any(pair[side]["workload"] != reference for side in order):
                    raise ValueError(f"{name} 显卡、提交规模或画面回读不一致")
            pair["ratio"] = pair["head"]["median_ns"] / pair["base"]["median_ns"]
            pairs.append(pair)
        blocks.append(statistics.median(p["ratio"] for p in pairs[-5:]))
        if blocks[-1] <= 1.05:
            break
    wrong_workers = name == "import_1gb" and any(
        not p["head"]["workload"].endswith(" workers=4") for p in pairs
    )
    over_budget = name in BUDGETS_NS and statistics.median(
        p["head"]["median_ns"] for p in pairs
    ) > BUDGETS_NS[name]
    return {
        "failed": wrong_workers or over_budget or all(ratio > 1.05 for ratio in blocks),
        "block_ratios": blocks,
        "pairs": pairs,
    }


def change_text(ratio):
    # 毫秒级重算与纳秒级命中相比，保留两位百分数会误报耗时已归零。
    percentage = f"{(ratio - 1) * 100:+.2f}%"
    return f"×{ratio:.5g}" if percentage == "-100.00%" else percentage


def run(base, out, workloads):
    roots = {"base": base.resolve(), "head": HERE}
    commits = {side: subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root,
                                             encoding="utf8").strip() for side, root in roots.items()}
    binaries = {side: build(root, workloads) for side, root in roots.items()}
    for package, target, _ in workloads.values():
        if binaries["base"][package, target].samefile(binaries["head"][package, target]):
            raise ValueError("改前与改后不能共用产物，请使用独立工作树并取消 CARGO_TARGET_DIR")

    def compare_workload(name):
        key = workloads[name][:2]
        if name != "import_1gb":
            return compare(name, lambda side, test: measure(binaries[side][key], test, None))
        # 两边共用同一批只读输入。独立临时目录保证准备失败或计量错误时只回收本轮数据。
        with tempfile.TemporaryDirectory(prefix="xgc-import-") as folder:
            env = dict(os.environ, XGC_IMPORT_FIXTURE=str(Path(folder) / "models"))
            output = run_probe(binaries["head"][key], "prepare_import_assets", env)
            if "test result: ok. 1 passed; 0 failed; 0 ignored;" not in output:
                raise ValueError("导入夹具没有唯一成功的生成记录")
            return compare(name, lambda side, test: measure(binaries[side][key], test, env))

    rows = {}
    for name in workloads:
        row = rows[name] = compare_workload(name)
        change = " / ".join(change_text(ratio) for ratio in row["block_ratios"])
        summary = []
        for side in ("base", "head"):
            times = [p[side]["median_ns"] / 1e6 for p in row["pairs"]]
            summary.append(f"{side} {statistics.median(times):.7g} [{min(times):.7g}, {max(times):.7g}] ms")
        message = f"{name} {', '.join(summary)}, paired {change}"
        print(message, flush=True)
        if row["failed"] and os.environ.get("GITHUB_ACTIONS"):
            print(f"::error::{message}")
    report = {"commits": commits, "rustc": subprocess.check_output(["rustc", "-V"], encoding="utf8").strip(),
              "runner": os.getenv("RUNNER_OS", "local"), "results": rows}
    out.mkdir(parents=True, exist_ok=True)
    path = out / f"{commits['head']}.json"
    path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf8")
    print(path)
    if any(row["failed"] for row in rows.values()):
        raise SystemExit("微基准线程数不符、超出预算或同机复测仍退化超过 5%，请检查分项记录")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--base", type=Path, help="改前工作树的 xgc 目录")
    mode.add_argument("--list-probes", action="store_true", help="列出基线检出需要同步的探针")
    parser.add_argument("--out", type=Path, default=HERE / "bench" / "results")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--import-only", action="store_true", help="只对照四线程模型导入")
    group.add_argument("--render-submit", action="store_true", help="只在真实显卡上对照 CPU 渲染提交")
    args = parser.parse_args()
    workloads = GPU_WORKLOADS if args.render_submit else WORKLOADS
    if args.import_only:
        workloads = {"import_1gb": WORKLOADS["import_1gb"]}
    if args.list_probes:
        for probe in probes(workloads):
            print(probe.as_posix())
    else:
        run(args.base, args.out, workloads)
