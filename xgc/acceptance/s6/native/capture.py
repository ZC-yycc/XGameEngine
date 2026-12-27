"""仅启动本次独立构建的编辑器，核对输入、程序摘要和进程返回值，保留每次原始输出。"""

import argparse
import hashlib
import os
from pathlib import Path
import subprocess

from prepare import verify_city, sha256_file
from window import inspect


def capture(exe, city, mode, output):
    exe = exe.resolve(strict=True)
    expected = exe.with_suffix(".sha").read_text(encoding="utf-8-sig").strip().lower()
    env = {k: v for k, v in os.environ.items() if not k.startswith(("XGC_", "WGPU_", "RUST_LOG"))}
    env["XGC_S6_WINDOW_MODE"] = mode
    verify_city(city)
    if sha256_file(exe) != expected:
        raise ValueError(f"运行前程序摘要不符 {exe}")
    with output.open("xb") as stream:
        with subprocess.Popen([exe, city], env=env, stdout=stream, stderr=subprocess.STDOUT) as child:
            try:
                rc = child.wait(timeout=65)
            except subprocess.TimeoutExpired:
                child.kill()
                raise
    verify_city(city)
    if rc or sha256_file(exe) != expected:
        raise ValueError(f"进程失败或程序摘要不符 {output} exit={rc}")
    raw = output.read_bytes()
    if f"pid={child.pid} ".encode() not in raw or not raw.rstrip().endswith(b"s6 native_completed_frames=30"):
        raise ValueError(f"窗口记录不完整 {output}")
    if mode != "control":
        group = "act" if mode == "actions" else "head"
        _, _, values = inspect(raw, group)
        print("UI p99 (ns)", {k: v for k, v in values.items() if k.endswith("ui")})
    print(f"{output.name} pid={child.pid} {hashlib.sha256(raw).hexdigest()}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("city", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("mode", choices=("timestamps", "control", "actions"))
    args = parser.parse_args()
    capture(args.binary, args.city.resolve(strict=True), args.mode, args.output)
