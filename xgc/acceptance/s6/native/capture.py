"""仅启动本次独立构建的编辑器，核对输入、程序摘要和进程返回值，保留每次原始输出。"""

import argparse
import json
import os
from pathlib import Path
import subprocess
from zipfile import ZIP_DEFLATED, ZipFile

from prepare import INPUTS, verify_city
from program_image import checked_image
from series import sha
from window import inspect, inspect_clicks, paired_runs, verify_pairs, verify_window_batch

ALTERNATIVES = {"compare": "mailbox", "continuity": "continuous"}


def capture(exe, city, mode, output, expected):
    env = {k: v for k, v in os.environ.items() if not k.startswith(("XGC_", "WGPU_", "RUST_LOG"))}
    env["XGC_S6_WINDOW_MODE"] = mode
    verify_city(city)
    with checked_image(exe, expected, output.with_suffix(".image-check.json")), output.open("xb") as stream:
        with subprocess.Popen([exe, city], env=env, stdout=stream, stderr=subprocess.STDOUT) as child:
            try:
                rc = child.wait(timeout=65)
            except subprocess.TimeoutExpired:
                child.kill()
                raise
    verify_city(city)
    if rc:
        raise ValueError(f"进程失败 {output} exit={rc}")
    raw = output.read_bytes()
    if mode != "control":
        group = {"display": "immediate", "timestamps": "head"}.get(mode, mode)
        pid, _, values = inspect_clicks(raw) if mode == "actions" else inspect(raw, group)
        if int(pid) != child.pid:
            raise ValueError("窗口记录的进程与本次启动不同")
        print("UI p99 (ns)", {k: v for k, v in values.items() if k.endswith("ui")})
    elif not raw.rstrip().endswith(b"s6 native_completed_frames=30"):
        raise ValueError(f"窗口记录不完整 {output}")
    elif f"pid={child.pid} ".encode() not in raw:
        raise ValueError("对照记录的进程与本次启动不同")
    print(f"{output.name} pid={child.pid} {sha(raw)}", flush=True)
    return {"pid": child.pid, "sha256": sha(raw)}


def archive(output, expected, runs, group):
    # 从进程返回时的摘要复核归档，不能把写盘后变化的日志重新算作基准。
    path = output / {"act": "paint.zip", "stages": "stages.zip",
                     "compare": "modes.zip", "continuity": "continuity.zip"}[group]
    with ZipFile(path, "x", compression=ZIP_DEFLATED) as logs:
        for name in runs:
            logs.write(output / name, name)
        logs.writestr("receipt.json", json.dumps(dict(fixture=INPUTS, binary_sha256=expected,
                                                     runs=runs), indent=2))
    if group in ALTERNATIVES:
        return verify_pairs(path, alternative=ALTERNATIVES[group])
    return verify_window_batch(path, group)


def batch(exe, city, output, expected, mode):
    group = mode if mode in ALTERNATIVES else {"actions": "act", "display": "stages"}[mode]
    output.mkdir()
    if mode in ALTERNATIVES:
        plan = ((name, "display" if arm == "immediate" else arm) for name, arm in paired_runs(ALTERNATIVES[mode]))
    else:
        plan = ((f"{group}-{i}.log", mode) for i in range(1, 6))
    runs = {name: capture(exe, city, step, output / name, expected) for name, step in plan}
    return archive(output, expected, runs, group)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("city", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("mode", choices=("timestamps", "control", "actions", "display",
                                         *ALTERNATIVES.values(), *ALTERNATIVES))
    parser.add_argument("--batch", action="store_true", help="实窗操作或显示计时连续五轮，输出到新目录")
    args = parser.parse_args()
    exe = args.binary.resolve(strict=True)
    expected = exe.with_suffix(".sha").read_text(encoding="utf-8-sig").strip().lower()
    city = args.city.resolve(strict=True)
    if args.batch and args.mode not in ("actions", "display"):
        parser.error("--batch 只用于 actions 和 display")
    if args.mode in ALTERNATIVES or args.batch:
        print(batch(exe, city, args.output, expected, args.mode))
    else:
        capture(exe, city, args.mode, args.output, expected)
