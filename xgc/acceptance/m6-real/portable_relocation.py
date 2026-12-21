#!/usr/bin/env python3
"""验证 cooked 包搬迁到独立目录后仍可回放。

该脚本只做本机包隔离检查。它复制已经生成的 cooked 包到更深的目录，
分别从原目录和搬迁目录运行同一份回放输入，并比较 manifest、状态摘要与
逐帧 trace。输出目录必须不存在，脚本只写该目录。

这项检查可以证明包不依赖原包的绝对路径。它不能证明第二台机器上的驱动、
文件系统或发布回滚行为，跨机门槛仍需在另一台验收机执行并保留独立回执。
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import subprocess
from pathlib import Path


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def package_manifest(root: Path) -> tuple[list[tuple[str, int, str]], str]:
    entries: list[tuple[str, int, str]] = []
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(root).as_posix()
        entries.append((relative, path.stat().st_size, sha256_file(path)))
    lines = "".join(f"{digest}  {relative}\n" for relative, _, digest in entries)
    return entries, hashlib.sha256(lines.encode("utf-8")).hexdigest()


def run_replay(player: Path, package: Path, frames: int, replay: Path, output: Path) -> tuple[str, str, str]:
    command = [str(player), str(package), str(frames), "--replay", str(replay), str(output)]
    result = subprocess.run(command, capture_output=True, text=True, check=False)
    (output.parent / f"{output.name}.stdout").write_text(result.stdout, encoding="utf-8")
    (output.parent / f"{output.name}.stderr").write_text(result.stderr, encoding="utf-8")
    if result.returncode != 0:
        raise SystemExit(
            f"回放失败 exit={result.returncode}: {' '.join(command)}\n{result.stderr}"
        )
    trace = output / "trace.txt"
    if not trace.is_file():
        raise SystemExit(f"回放未生成 trace.txt：{output}")
    summary = result.stdout.strip()
    return sha256_file(trace), summary, trace.read_text(encoding="utf-8")


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="验证 cooked 包搬迁后的本机回放隔离")
    parser.add_argument("--player", required=True, type=Path, help="xgc-player 可执行文件")
    parser.add_argument("--package", required=True, type=Path, help="已生成的 cooked 包")
    parser.add_argument("--input", required=True, type=Path, help="固定步回放输入")
    parser.add_argument("--frames", type=int, default=895)
    parser.add_argument("--out", required=True, type=Path, help="新的证据输出目录")
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    player = args.player.resolve()
    package = args.package.resolve()
    replay = args.input.resolve()
    out = args.out.resolve()
    if not player.is_file():
        raise SystemExit(f"找不到播放器：{player}")
    if not package.is_dir():
        raise SystemExit(f"找不到 cooked 包：{package}")
    if not replay.is_file():
        raise SystemExit(f"找不到回放输入：{replay}")
    if out.exists():
        raise SystemExit(f"输出目录已存在，拒绝覆盖历史回执：{out}")
    out.mkdir(parents=True)

    before, before_digest = package_manifest(package)
    relocated = out / "relocated-package" / "nested" / "package"
    relocated.parent.mkdir(parents=True)
    shutil.copytree(package, relocated)
    copied, copied_digest = package_manifest(relocated)
    if before != copied:
        raise SystemExit("搬迁前后包文件表不一致")

    original_trace, original_summary, original_text = run_replay(
        player, package, args.frames, replay, out / "original"
    )
    relocated_trace, relocated_summary, relocated_text = run_replay(
        player, relocated, args.frames, replay, out / "relocated"
    )
    if original_text != relocated_text:
        raise SystemExit("原包与搬迁包的 trace.txt 不一致")
    after, after_digest = package_manifest(package)
    if before != after:
        raise SystemExit("回放改变了原 cooked 包")

    receipt = {
        "frames": args.frames,
        "package_manifest_sha256": before_digest,
        "relocated_manifest_sha256": copied_digest,
        "package_unchanged_after_replay": before == after,
        "original_trace_sha256": original_trace,
        "relocated_trace_sha256": relocated_trace,
        "trace_equal": original_text == relocated_text,
        "original_summary": original_summary,
        "relocated_summary": relocated_summary,
        "second_machine_required": True,
        "cross_machine_gate_closed": False,
    }
    (out / "portable-relocation.json").write_text(
        json.dumps(receipt, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(receipt, ensure_ascii=False, sort_keys=True))


if __name__ == "__main__":
    main()
