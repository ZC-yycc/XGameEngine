"""从 S5 首遍原始表复算五轮提交预算，逐帧对照相同夹具的预热轨迹。"""

import argparse
import csv
import gzip
import hashlib
import io
import json
from pathlib import Path
import re
import runpy
import statistics

from verify import analyze, verify

HERE = Path(__file__).resolve().parent
GPU = runpy.run_path(str(HERE / "verify-gpu.py"))["verify_tables"]
# 必须与原始夹具相同。五轮取自同一份错误的目录也会得到彼此一致的摘要。
FIXTURE = "bc77fb4e92ca836b2365a6c2d7e88b573b39c38df170a74c7fa11ac6679762fa"
WINDOW = "XGC S5 refresh_millihertz=Some(60000) window=1280x720 surface=Bgra8Unorm present_mode=Fifo"


def check_distinct(receipts, mode):
    for field in ("session", "run"):
        assert len({r[field] for r in receipts}) == len(receipts), field
    tables = ("frames", "gpu", "present") if mode == "window" else ("frames", "gpu")
    for table in tables:
        assert len({r["sha256"][table] for r in receipts}) == len(receipts), table
    assert len({r["profile"].split(" setup_ms=")[0] for r in receipts}) == 1


def check_series(receipts, mode):
    assert len(receipts) == 5
    assert receipts[0]["fixture_sha256"] == FIXTURE
    check_distinct(receipts, mode)
    for field in ("exe_sha256", "fixture_sha256"):
        assert len({r[field] for r in receipts}) == 1, field
        assert re.fullmatch("[a-f0-9]{64}", receipts[0][field]), field


def read_payload(path, expected):
    raw = gzip.decompress(path.read_bytes())
    assert hashlib.sha256(raw).hexdigest() == expected, path
    return raw


def check_round(folder, receipt, mode, reference, *, polled=False):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    assert folder.name == receipt["session"] and receipt["copy"] == "robocopy /J"
    assert ("memory_sha256" in receipt) == polled
    assert (folder / "memory.json.gz").is_file() == polled
    assert re.fullmatch(r"2gib-\d+-\d+", receipt["run"])
    assert re.fullmatch(
        r"S5 profile=2gib steps=3600 simulated_seconds=60\.000 zones=128 viewport=1280x720 "
        r"msaa=1 adapter=AdapterInfo \{ .+ \} fixture_disk_bytes=2148041728 "
        r"fixture_rgba8_bytes=2147483648 setup_ms=\d+\.\d+", receipt["profile"])
    assert receipt["surface"] == (WINDOW if mode == "window" else None)
    expected = {"frames", "gpu"}
    if mode == "window":
        expected.add("present")
    assert set(receipt["sha256"]) == expected
    assert {p.name for p in folder.glob("*.tsv.gz")} == {f"{t}.tsv.gz" for t in expected}
    raw = {}
    for name in expected:
        raw[name] = read_payload(folder / f"{name}.tsv.gz", receipt["sha256"][name])
    final = receipt["final"]
    assert final.startswith("S5 first_use_zones=128 visible_zone_colors=128 final_frame=3599 ")
    peak = int(re.search(r"\bpeak_process_ram_bytes=Some\((\d+)\)", final)[1])
    semantic, rows, metrics = analyze(raw["frames"], final, peak)
    assert semantic == reference, folder.name
    metrics["setup_ms"] = float(receipt["profile"].split(" setup_ms=")[1])

    def table(name):
        return list(csv.DictReader(io.StringIO(raw[name].decode()), delimiter="\t"))

    metrics.update(GPU(table("gpu"), table("present") if mode == "window" else None, rows))
    if "writer_total_ms" in metrics:
        reported = float(re.search(r"\bjournal_ms=([\d.]+)", final)[1])
        wall = float(re.search(r"\btraversal_wall_ms=([\d.]+)", final)[1])
        assert abs(metrics["writer_total_ms"] - reported) <= 0.00051
        assert max(metrics["writer_total_ms"], metrics["last_checkpoint_ms"]) <= wall + 0.00051
    return metrics


def load_series(root, mode):
    folders = sorted(p for p in root.iterdir() if p.is_dir())
    records = [json.loads((p / "receipt.json").read_text(encoding="utf8")) for p in folders]
    check_series(records, mode)
    return list(zip(folders, records))


def check_pairs(base, head, mode):
    # run 的末尾是进程在遍历前写入的时间。按它核对实际交替顺序，不依赖归档目录排序。
    records = [(int(record["run"].split("-")[-1]), side, record)
               for side, group in (("base", base), ("head", head)) for record in group]
    assert len({t for t, _, _ in records}) == 10
    check_distinct(base + head, mode)
    assert base[0]["exe_sha256"] != head[0]["exe_sha256"]
    order = [side for _, side, _ in sorted(records)]
    assert order == ["base", "head", "head", "base"] * 2 + ["base", "head"]


def verify_series(root, mode, paired=False):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    if paired:
        groups = {side: load_series(root / side, mode) for side in ("base", "head")}
        check_pairs([r for _, r in groups["base"]], [r for _, r in groups["head"]], mode)
    else:
        groups = {"head": load_series(root, mode)}
    reference, _, _ = verify(HERE / "rounds-release" / f"new-{mode}-r1.summary.json", None)
    samples = {}
    for side, group in groups.items():
        values = []
        for folder, receipt in group:
            metrics = check_round(folder, receipt, mode, reference)
            if paired and side == "head" and mode == "window":
                assert "writer_total_ms" in metrics, "候选缺少窗口检查点记录"
            print(folder.name, json.dumps(metrics))
            values.append(metrics)
        samples[side] = values
        passed = sum(row["passed"] for row in values)
        median = statistics.median(row["p99_ms"] for row in values)
        print(f"{mode} {side} {passed}/5 p99 中位 {median:.4f} ms")
    return all(row["passed"] for row in samples["head"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--mode", choices=["window", "headless"], required=True)
    parser.add_argument("--paired", action="store_true", help="按时间复核 base 和 head 五对交替采样")
    args = parser.parse_args()
    raise SystemExit(0 if verify_series(args.root, args.mode, args.paired) else 1)
