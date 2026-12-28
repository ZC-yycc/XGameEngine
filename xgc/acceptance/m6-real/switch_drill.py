"""只终止本次创建的隔离演练进程。接收机无需源码、Rust 或测试桩。"""

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys
import threading
import time
from unittest.mock import patch


MOVES = (("live", "held"), ("next", "live"), ("live", "retired"), ("held", "live"))
PYTHON = [sys.executable, "-I", "-B", "-X", "utf8"]


def interruptible(drill, args, out):
    # 只在独立的故障演练子进程里拦截改名完成通知，正式切换命令没有故障开关。
    source, target = MOVES[args.cut]
    rename = Path.rename

    def checkpoint(path, destination):
        moved = rename(path, destination)
        if path == out / source and moved == out / target:
            threading.Timer(60, os._exit, args=(3,)).start()
            (out / "ready").touch(exist_ok=False)
            sys.stdin.buffer.read(1)
            os._exit(4)
        return moved

    with patch.object(Path, "rename", checkpoint):
        drill.exercise(args.kit, out, args.base_sha256, args.current_sha256)
    raise RuntimeError("未到达预定目录交换位置")


def cut_and_recover(drill, args, index, root):
    source, target = MOVES[index]
    out = root / f"{source}-{target}"
    common = ["--kit", args.kit, "--out", out, "--base-sha256", args.base_sha256,
              "--current-sha256", args.current_sha256]
    child = [*PYTHON, Path(__file__).resolve(), "--cut", str(index), *common]
    recover = [*PYTHON, args.kit / "current/isolation.py", "--recover", *common]
    with subprocess.Popen(child, stdin=subprocess.PIPE, cwd=root) as process:
        try:
            deadline = time.monotonic() + 300
            while not (out / "ready").is_file():
                drill.require(process.poll() is None, "切换进程提前退出")
                drill.require(time.monotonic() < deadline, "未收到目录改名通知")
                time.sleep(0.05)
            drill.require(not (out / source).exists() and (out / target).is_dir(), "目录未完成改名")
            denied = subprocess.run(recover, cwd=root, capture_output=True, timeout=30)
            drill.require(denied.returncode and "正在进行" in denied.stderr.decode("utf8")
                          and process.poll() is None, "恢复未拒绝仍在持锁的切换进程")
        finally:
            if process.poll() is None:
                process.kill()
            process.wait(timeout=10)
        drill.require(process.returncode != 0, "切换进程未被终止")

    attempts = []
    for _ in range(2):
        result = subprocess.run(recover, cwd=root, stdout=subprocess.PIPE, timeout=180, check=True)
        receipt = json.loads(result.stdout)
        evidence = out / receipt["evidence"]
        drill.require(evidence.parent == out and evidence.name.startswith("recovery-")
                      and receipt == json.loads((evidence / "result.json").read_bytes())
                      and receipt["recovered_only"] is True and receipt["cross_machine_gate_closed"] is False
                      and not (out / "result.json").exists(), "恢复回执缺失或冒充完整验收")
        drill.require(receipt["before"] == receipt["after"]
                      and (evidence / "play/trace.txt").read_bytes() == (out / "before/play/trace.txt").read_bytes(),
                      "恢复回放终态不一致")
        drill.verify(out / "live", args.base_sha256)
        drill.verify(out / ("next" if target == "held" else "retired"), args.current_sha256)
        drill.require(not (out / "held").exists(), "基包尚未还原")
        attempts.append(evidence.name)
    drill.require(len(set(attempts)) == 2, "重复恢复覆盖了上次回执")
    return dict(move=out.name, attempts=attempts, active_lock_refused=True, restored=receipt["after"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kit", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--base-sha256", required=True)
    parser.add_argument("--current-sha256", required=True)
    parser.add_argument("--cut", type=int, choices=range(len(MOVES)), help=argparse.SUPPRESS)
    args = parser.parse_args()
    here = Path(__file__).resolve().parent
    args.kit = args.kit.resolve(strict=True)
    # 入口由调用方核验，加载同包的切换脚本前再对照独立清单摘要。
    header = (here / "delivery.json").read_bytes()
    if here != args.kit / "current" or sha256(header).hexdigest() != args.current_sha256:
        raise ValueError("请从已核验的交付包运行")
    if sha256((here / "isolation.py").read_bytes()).hexdigest() != json.loads(header)["files"]["isolation.py"]:
        raise ValueError("切换脚本与交付清单不一致")
    sys.path.insert(0, str(here))
    import isolation as drill

    kit, out = drill.roots(args.kit, args.out)
    if args.cut is not None:
        interruptible(drill, args, out)
    out.mkdir(parents=True)
    results = [cut_and_recover(drill, args, i, out) for i in range(len(MOVES))]
    drill.verify(kit / "base", args.base_sha256)
    drill.verify(kit / "current", args.current_sha256)
    summary = dict(results=results, base_sha256=args.base_sha256, current_sha256=args.current_sha256,
                   cross_machine_gate_closed=False)
    drill.write_json(out / "summary.json", summary)
    print(json.dumps(summary, ensure_ascii=False))


if __name__ == "__main__":
    main()
