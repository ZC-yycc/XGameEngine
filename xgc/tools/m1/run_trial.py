#!/usr/bin/env python3
"""启动独立 codex CLI 执行者（隔离 CODEX_HOME + 独立 workspace + stdio 中继）。

为什么由 codex 自己写驱动脚本：9,000 个 Spawn 命令的理论 JSON 体积 >1.5 MB，
不可能由模型在单条 tool-call 参数里手写出来；旧试次能完成 9,000 Spawn 也是程序化生成。
本题面因此把“连接方式”定义为：执行者在 out/ 下自行编写驱动脚本，用标准库生成参数、
启动中继（stdio MCP）并完成 24 个业务调用。中继仍是唯一 MCP 通道，所有调用都被计数与审计。
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO_ROOT = HERE.parents[2]


def now_ts() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%S%z")


def write_state(path: Path, state: dict):
    tmp = path.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(state, ensure_ascii=False, indent=2), encoding="utf-8")
    os.replace(tmp, path)


def send_control(control_path: Path, cmd: str, timeout: float = 3.0) -> dict | None:
    """向中继的 127.0.0.1 控制端口发一条命令（status / shutdown）。"""
    import socket

    if not control_path.exists():
        return None
    try:
        info = json.loads(control_path.read_text(encoding="utf-8"))
        with socket.create_connection((info["host"], info["port"]), timeout=timeout) as s:
            s.settimeout(timeout)
            s.sendall((json.dumps({"cmd": cmd}) + "\n").encode("utf-8"))
            data = b""
            while not data.endswith(b"\n"):
                chunk = s.recv(65536)
                if not chunk:
                    break
                data += chunk
            return json.loads(data.decode("utf-8"))
    except Exception as exc:
        return {"error": repr(exc)}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--run-dir", default=str(REPO_ROOT / "tmp" / "xgc-m1-acceptance-r2" / "independent" / "run"))
    parser.add_argument("--task", default=str(REPO_ROOT / "xgc" / "acceptance" / "m1" / "TASK.md"))
    parser.add_argument("--codex", default=shutil.which("codex") or "codex")
    parser.add_argument("--model", default="gpt-6.3-astra")
    parser.add_argument("--reasoning", default="high")
    parser.add_argument("--timeout", type=int, default=900)
    parser.add_argument("--instance-id", default="codex-r2")
    parser.add_argument(
        "--sandbox",
        default="danger-full-access",
        help="codex -s 值。默认 danger-full-access：本机 Windows workspace-write 被 codex 策略整体拒绝（连 python --version 都 blocked by policy），"
        "首轮已留证 run-sandbox-blocked；因此本轮无 OS 级文件隔离，只靠隔离 CODEX_HOME/workspace + 题面约束 + 中继审计。",
    )
    args = parser.parse_args()

    run_dir = Path(args.run_dir).resolve()
    workspace = run_dir / "workspace"
    out_dir = workspace / "out"
    audit_live = workspace / ".relay"
    audit_final = run_dir / "audit"
    codex_home = run_dir / "codex_home"
    state_path = run_dir / "trial_state.json"
    if run_dir.exists():
        # 只清理由本脚本管理的独立运行目录；不动仓库其它文件。
        shutil.rmtree(run_dir, ignore_errors=True)
    workspace.mkdir(parents=True, exist_ok=True)
    out_dir.mkdir(parents=True, exist_ok=True)
    audit_final.mkdir(parents=True, exist_ok=True)
    codex_home.mkdir(parents=True, exist_ok=True)

    # 题面是执行者唯一能看到的仓库内容；复制成 workspace/TASK.md（原文件保持不动）。
    task_text = Path(args.task).read_text(encoding="utf-8")
    (workspace / "TASK.md").write_text(task_text, encoding="utf-8")

    # 隔离 CODEX_HOME：只复制认证文件，不复制用户的 config.toml / MCP / 插件 / 会话。
    src_auth = Path(os.path.expanduser("~/.codex/auth.json"))
    if not src_auth.exists():
        print(f"missing auth: {src_auth}", file=sys.stderr)
        return 2
    shutil.copy2(src_auth, codex_home / "auth.json")
    config = f'''# 独立试次的最小配置：只用默认 openai provider + 临时认证；不挂任何 MCP/插件。
model = "{args.model}"
model_reasoning_effort = "{args.reasoning}"
approval_policy = "never"
sandbox_mode = "{args.sandbox}"
'''
    (codex_home / "config.toml").write_text(config, encoding="utf-8")

    env = dict(os.environ)
    env["CODEX_HOME"] = str(codex_home)
    # 避免本会话的 CODEX_* 环境干扰隔离试次；只保留 CODEX_HOME。
    for key in list(env.keys()):
        if key.startswith("CODEX_") and key != "CODEX_HOME":
            env.pop(key, None)

    cmd = [
        args.codex,
        "exec",
        "-C",
        str(workspace),
        "-s",
        args.sandbox,
        "--skip-git-repo-check",
        "--json",
        "-m",
        args.model,
        "-c",
        f"model_reasoning_effort={args.reasoning}",
        "-o",
        str(run_dir / "last_message.txt"),
        "-",
    ]
    events_path = run_dir / "codex_events.jsonl"
    stderr_path = run_dir / "codex_stderr.log"
    started_at = now_ts()
    t0 = time.time()
    state = {
        "trial": "independent-codex-cli-r2",
        "executor_kind": "codex CLI independent process (isolated CODEX_HOME + isolated workspace)",
        "model": args.model,
        "reasoning_effort": args.reasoning,
        "sandbox_mode": args.sandbox,
        "isolation": {
            "os_level_file_isolation": args.sandbox != "danger-full-access",
            "note": "隔离 CODEX_HOME（仅临时 auth + 最小 config，无用户 MCP/插件/会话）+ 独立 workspace（仅 TASK.md/out）+ 题面禁止越界 + 中继审计。"
            + ("danger-full-access 下无 OS 级文件隔离；首轮 workspace-write 被本机 Windows sandbox 策略整体拒绝，证据保留在 independent/run-sandbox-blocked。" if args.sandbox == "danger-full-access" else ""),
        },
        "command": cmd,
        "cwd": str(workspace),
        "codex_home": str(codex_home),
        "task_file": str(workspace / "TASK.md"),
        "task_sha256": __import__("hashlib").sha256(task_text.encode("utf-8")).hexdigest(),
        "relay_live_dir": str(audit_live),
        "audit_final_dir": str(audit_final),
        "started_at": started_at,
        "started_epoch": time.time(),
        "status": "starting",
    }
    write_state(state_path, state)
    print(f"[run_trial] starting codex... workspace={workspace}", flush=True)

    with open(events_path, "wb") as ev_fh, open(stderr_path, "wb") as err_fh:
        proc = subprocess.Popen(cmd, cwd=str(workspace), env=env, stdin=subprocess.PIPE, stdout=ev_fh, stderr=err_fh)
        state["pid"] = proc.pid
        state["status"] = "running"
        state["codex_started_at"] = now_ts()
        state["codex_started_epoch"] = time.time()
        write_state(state_path, state)
        print(f"[run_trial] codex PID={proc.pid} started_at={state['codex_started_at']}", flush=True)
        try:
            assert proc.stdin is not None
            proc.stdin.write(task_text.encode("utf-8"))
            proc.stdin.close()
        except Exception as exc:
            state["stdin_error"] = repr(exc)
        timed_out = False
        try:
            proc.wait(timeout=args.timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            state["status"] = "timeout"
            write_state(state_path, state)
            # 先尝试优雅关停中继，保留账本，再结束 codex 进程树。
            st = send_control(audit_live / "relay_control.json", "shutdown", timeout=3)
            state["shutdown_on_timeout"] = st
            try:
                proc.terminate()
            except Exception:
                pass
            try:
                proc.wait(timeout=10)
            except Exception:
                try:
                    proc.kill()
                except Exception:
                    pass
        rc = proc.returncode
        state["codex_returncode"] = rc
        state["timed_out"] = timed_out
        state["codex_ended_at"] = now_ts()
        state["codex_elapsed_seconds"] = round(time.time() - state["codex_started_epoch"], 3)
        write_state(state_path, state)
        print(f"[run_trial] codex exited rc={rc} elapsed={state['codex_elapsed_seconds']}s timed_out={timed_out}", flush=True)

    # 等中继自然退出（客户端关闭 stdin 后会写 summary 并退出）；否则发控制命令关停。
    summary_live = audit_live / "relay_summary.json"
    deadline = time.time() + 8
    while time.time() < deadline and not summary_live.exists():
        time.sleep(0.25)
    control = None
    if not summary_live.exists():
        control = send_control(audit_live / "relay_control.json", "shutdown", timeout=3)
        deadline = time.time() + 8
        while time.time() < deadline and not summary_live.exists():
            time.sleep(0.25)
    state["relay_shutdown_control"] = control

    # 把中继审计目录从 workspace 移到父级只读证据目录（执行者工作区里不再保留 .relay）。
    copied = []
    if audit_live.exists():
        for item in audit_live.iterdir():
            if item.is_file():
                dst = audit_final / item.name
                shutil.copy2(item, dst)
                copied.append(item.name)
    state["audit_files"] = sorted(copied)
    state["relay_summary_present"] = (audit_final / "relay_summary.json").exists()
    state["submission_present"] = (workspace / "out" / "submission.json").exists()
    state["finished_at"] = now_ts()
    state["total_wall_seconds"] = round(time.time() - t0, 3)
    state["status"] = "timeout" if state.get("timed_out") else "finished"
    write_state(state_path, state)
    print(json.dumps({k: state[k] for k in ("status", "codex_returncode", "codex_elapsed_seconds", "relay_summary_present", "submission_present", "audit_final_dir")}, ensure_ascii=False), flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
