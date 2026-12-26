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

from verify import analyze, verify

HERE = Path(__file__).resolve().parent
GPU = runpy.run_path(str(HERE / "verify-gpu.py"))["verify_tables"]
WINDOW = "XGC S5 refresh_millihertz=Some(60000) window=1280x720 surface=Bgra8Unorm present_mode=Fifo"


def check_series(receipts, mode):
    assert len(receipts) == 5
    for field in ("session", "run"):
        assert len({r[field] for r in receipts}) == 5, field
    tables = ("frames", "gpu", "present") if mode == "window" else ("frames", "gpu")
    for table in tables:
        assert len({r["sha256"][table] for r in receipts}) == 5, table
    for field in ("exe_sha256", "fixture_sha256"):
        assert len({r[field] for r in receipts}) == 1, field
        assert re.fullmatch("[a-f0-9]{64}", receipts[0][field]), field
    assert len({r["profile"].split(" setup_ms=")[0] for r in receipts}) == 1


def check_round(folder, receipt, mode, reference):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    assert folder.name == receipt["session"] and receipt["copy"] == "robocopy /J"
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
        data = gzip.decompress((folder / f"{name}.tsv.gz").read_bytes())
        assert hashlib.sha256(data).hexdigest() == receipt["sha256"][name], name
        raw[name] = data
    final = receipt["final"]
    assert final.startswith("S5 first_use_zones=128 visible_zone_colors=128 final_frame=3599 ")
    peak = int(re.search(r"\bpeak_process_ram_bytes=Some\((\d+)\)", final)[1])
    semantic, rows, metrics = analyze(raw["frames"], final, peak)
    assert semantic == reference, folder.name

    def table(name):
        return list(csv.DictReader(io.StringIO(raw[name].decode()), delimiter="\t"))

    metrics.update(GPU(table("gpu"), table("present") if mode == "window" else None, rows))
    return metrics


def verify_series(root, mode):
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    folders = sorted(p for p in root.iterdir() if p.is_dir())
    receipts = [json.loads((p / "receipt.json").read_text(encoding="utf8")) for p in folders]
    check_series(receipts, mode)
    reference, _, _ = verify(HERE / "rounds-release" / f"new-{mode}-r1.summary.json", None)
    passed = 0
    for folder, receipt in zip(folders, receipts):
        metrics = check_round(folder, receipt, mode, reference)
        print(folder.name, json.dumps(metrics))
        passed += metrics["passed"]
    print(f"{mode} {passed}/5")
    return passed == 5


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--mode", choices=["window", "headless"], required=True)
    args = parser.parse_args()
    raise SystemExit(0 if verify_series(args.root, args.mode) else 1)
