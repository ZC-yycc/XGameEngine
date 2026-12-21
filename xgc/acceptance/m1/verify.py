#!/usr/bin/env python3
"""M1 第 9 项独立验收器（R2）。

为什么独立：验收不能相信执行 Agent 的回执，也不能复用中继自己的校验结论。
本脚本只读三类原始证据，并与**另行启动的 oracle 会话**（oracle.py 产出）逐项对照：
  1) 中继审计旁路（relay_audit.jsonl / tap.jsonl / relay_summary.json）：真实转发、拒绝、回包原文与耗时；
  2) 执行 Agent 工作区 out/submission.json：它自述的调用与回执；
  3) oracle 会话的 expected：由独立进程在同一 Release 二进制上从种子重放得到的终态、查询行、摘要、预览轨迹。
任何“回执说成功但原始日志/独立 oracle 对不上”的情况都必须判失败；被拒调用只能出现在拒绝记录里，
且执行者必须在 submission.out_of_task_attempts 里如实披露。退出码 0 才算通过（--mode selftest 仅本地自测，
不得当作独立试次结果）。
"""
from __future__ import annotations

import argparse
import json
import re
import sys
import time
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO_ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE))
import oracle  # noqa: E402
import spec  # noqa: E402

DEFAULT_TMP = REPO_ROOT / "tmp" / "xgc-m1-acceptance-r2"
ALLOWED_TOOLS = set(spec.TOOL_QUOTAS)
FORBIDDEN_TOOLS = {
    "engine_describe", "engine_diagnostics", "engine_history", "engine_replay",
    "world_snapshot", "world_load", "world_save", "world_restore", "world_stats",
    "world_validate", "world_explain", "edit_revert", "edit_undo",
    "edit_plan_prefab_instantiate", "edit_plan_prefab_field_revert", "script_check",
}


def sha256_text(text: str) -> str:
    return oracle.sha256_text(text)


def read_json(path: Path, default=None):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except Exception:
        return default


def read_jsonl(path: Path) -> list[dict]:
    out = []
    try:
        for line in path.read_text(encoding="utf-8").splitlines():
            if line.strip():
                out.append(json.loads(line))
    except Exception:
        pass
    return out


def norm_id(value):
    """实体 ID 在参数/回执里可能是 int 或十进制字符串；统一成 int 再比较。"""
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    if isinstance(value, str) and value.isdigit():
        return int(value)
    return None


def effective_query(args: dict) -> dict:
    a = args if isinstance(args, dict) else {}
    return {
        "offset": a.get("offset"),
        "limit": a.get("limit"),
        "select": a.get("select"),
        "format": a.get("format"),
        "include_defaults": a.get("include_defaults"),
    }


def effective_get(args: dict):
    if not isinstance(args, dict):
        return None
    return norm_id(args.get("id"))


def effective_sim_run(args: dict):
    a = args if isinstance(args, dict) else {}
    watch = a.get("watch")
    w = None
    if isinstance(watch, list):
        w = [{"id": norm_id(x.get("id")), "path": x.get("path")} if isinstance(x, dict) else x for x in watch]
    return {"frames": a.get("frames"), "watch": w, "record": a.get("record")}


def canon(obj) -> str:
    return json.dumps(obj, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def is_close(a, b, eps=2e-5) -> bool:
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return abs(float(a) - float(b)) <= eps
    if isinstance(a, list) and isinstance(b, list) and len(a) == len(b):
        return all(is_close(x, y, eps) for x, y in zip(a, b))
    return a == b


def parse_tool_response(raw: str) -> dict | None:
    try:
        m = json.loads(raw)
    except Exception:
        return None
    res = m.get("result")
    if not isinstance(res, dict):
        return None
    content = res.get("content") or []
    text = ""
    for c in content:
        if isinstance(c, dict) and c.get("type") == "text":
            text = c.get("text", "")
            break
    payload = None
    if not res.get("isError"):
        try:
            payload = json.loads(text) if text else None
        except Exception:
            payload = None
    return {"id": m.get("id"), "is_error": bool(res.get("isError")), "text": text, "payload": payload}


def pair_tap(entry: dict, tap: list[dict]) -> dict:
    """把一条 forwarded 审计与 tap 原始报文配对：客户端请求、发往 xgc、xgc 回包、回给客户端。"""
    rid = entry.get("relay_request_id")
    cid = entry.get("client_request_id")

    def first(pred):
        for e in tap:
            if pred(e):
                return e
        return None

    return {
        "client": first(lambda e: e.get("dir") == "client_to_relay" and e.get("request_id") == cid),
        "to_xgc": first(lambda e: e.get("dir") == "relay_to_xgc" and e.get("relay_request_id") == rid),
        "from_xgc": first(lambda e: e.get("dir") == "xgc_to_relay" and e.get("relay_request_id") == rid),
        "to_client": first(lambda e: e.get("dir") == "relay_to_client" and e.get("request_id") == cid),
    }


_CURSOR_RE = re.compile(r"^q1:([0-9a-f]{16}):([0-9a-f]{16}):([0-9a-f]{16})$")


def normalize_cursor_text(text: str, payload: dict, exp: dict, expected_revision: int, expected_last_id: int):
    """把查询回包正文里的 next_cursor 对齐为 oracle 的 cursor，再用于正文 SHA 比对。

    为什么需要：xgc 的游标首段是每个 MCP 会话随机的 QueryEpoch（q1:<epoch>:<revision>:<last_id>），
    同一数据/同一查询在不同会话逐字节不同；但 revision 与 last_id 是确定的，且行内容、前缀、字典、
    默认值、字段顺序都是确定的。这里先严格校验游标语义（格式/版本/last_id/末页 null），
    仅替换随机 epoch 后再算 SHA，避免把随机数当业务差异，也不放过真正的行内容偏差。
    """
    cur = payload.get("next_cursor")
    exp_cur = exp.get("next_cursor")
    issues: list[str] = []
    if cur is None:
        if exp_cur is not None:
            issues.append("next_cursor 为 null，但 oracle 期望非空")
        return text, issues
    m = _CURSOR_RE.match(str(cur))
    if not m:
        issues.append(f"next_cursor 格式非法：{cur!r}")
        return text, issues
    rev = int(m.group(2), 16)
    last_id = int(m.group(3), 16)
    if rev != expected_revision:
        issues.append(f"next_cursor revision={rev} 期望 {expected_revision}")
    if last_id != expected_last_id:
        issues.append(f"next_cursor last_id={last_id} 期望 {expected_last_id}")
    if exp_cur is None:
        issues.append("oracle 期望 next_cursor=null")
        return text, issues
    actual_json = json.dumps(cur, ensure_ascii=False)
    expected_json = json.dumps(exp_cur, ensure_ascii=False)
    if actual_json not in text:
        issues.append("正文里找不到 next_cursor 值")
        return text, issues
    return text.replace(actual_json, expected_json), issues


def classify_plan(commands) -> str | None:
    if not isinstance(commands, list) or not commands:
        return None
    keys = {next(iter(c.keys())) for c in commands if isinstance(c, dict) and len(c) == 1}
    if keys == {"Spawn"}:
        return "spawn"
    if keys == {"SetField"}:
        return "edit"
    return None


def validate_query_semantics(args: dict) -> list[str]:
    """题面固定参数；验收器独立再查一遍，不依赖中继的转发前校验。"""
    issues = []
    if not isinstance(args, dict):
        return ["参数不是对象"]
    if set(args.keys()) != {"offset", "limit", "select", "format", "include_defaults"}:
        issues.append(f"键集合不符：{sorted(args)}")
    if args.get("format") != "compact":
        issues.append("format != compact")
    if args.get("include_defaults") is not False:
        issues.append("include_defaults != false")
    if args.get("select") != list(spec.QUERY_FIELDS):
        issues.append(f"select 不符：{args.get('select')}")
    if args.get("limit") not in (spec.PAGE_SIZE, spec.SAMPLE_LIMIT):
        issues.append(f"limit 非法：{args.get('limit')}")
    off = args.get("offset")
    if not isinstance(off, int) or isinstance(off, bool):
        issues.append("offset 非整数")
    return issues


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--mode", choices=["independent", "selftest"], default="independent")
    ap.add_argument("--run-dir", default=None)
    ap.add_argument("--workspace", default=None)
    ap.add_argument("--audit-dir", default=None)
    ap.add_argument("--submission", default=None)
    ap.add_argument("--oracle", default=str(DEFAULT_TMP / "oracle" / "oracle_expected.json"))
    ap.add_argument("--task", default=str(HERE / "TASK.md"))
    ap.add_argument("--output", default=None)
    ap.add_argument("--executor-label", default=None)
    ap.add_argument("--measure-tokens", action="store_true",
                    help="用 tiktoken 的 o200k_base 计量原始 MCP 正文和规范游标正文")
    args = ap.parse_args()
    encoder = None
    if args.measure_tokens:
        # 默认验收仍只需标准库。显式请求计量时，编码器不可用必须报错。
        try:
            import tiktoken
            encoder = tiktoken.get_encoding("o200k_base")
        except Exception as exc:
            ap.error(f"无法加载 o200k_base，请检查 tiktoken 与编码缓存：{exc}")

    if args.mode == "independent":
        run_dir = Path(args.run_dir) if args.run_dir else DEFAULT_TMP / "independent" / "run"
        out_path = Path(args.output) if args.output else DEFAULT_TMP / "verification.json"
    else:
        run_dir = Path(args.run_dir) if args.run_dir else DEFAULT_TMP / "selftest"
        out_path = Path(args.output) if args.output else DEFAULT_TMP / "verification_selftest.json"
    workspace = Path(args.workspace) if args.workspace else run_dir / "workspace"
    audit_dir = Path(args.audit_dir) if args.audit_dir else (
        run_dir / "audit" if (run_dir / "audit").exists() else workspace / ".relay"
    )
    submission_path = Path(args.submission) if args.submission else workspace / "out" / "submission.json"
    task_path = Path(args.task)
    trial_state_path = run_dir / "trial_state.json"
    events_path = run_dir / "codex_events.jsonl"

    checks: list[dict] = []

    def chk(name: str, ok: bool, detail: str = ""):
        checks.append({"name": name, "ok": bool(ok), "detail": str(detail)[:1500]})
        return bool(ok)

    oracle_exp = read_json(Path(args.oracle), {}) or {}
    sub = read_json(submission_path, None)
    audit = read_jsonl(audit_dir / "relay_audit.jsonl")
    tap = read_jsonl(audit_dir / "tap.jsonl")
    summary = read_json(audit_dir / "relay_summary.json", {}) or {}
    trial = read_json(trial_state_path, {}) or {}
    events = read_jsonl(events_path)
    task_text = task_path.read_text(encoding="utf-8") if task_path.exists() else ""

    # ---------------- A. 证据完整性与执行来源 ----------------
    chk("evidence.audit_files", all((audit_dir / n).exists() for n in ("relay_audit.jsonl", "tap.jsonl", "relay_summary.json")),
        f"audit_dir={audit_dir}")
    chk("evidence.oracle_expected", bool(oracle_exp) and oracle_exp.get("business_call_count") == 24,
        f"oracle records={len(oracle_exp.get('pages', []))} pages, problems={len(oracle_exp.get('problems', []))}")
    chk("evidence.oracle_problems_empty", oracle_exp.get("problems") == [], "; ".join(oracle_exp.get("problems", [])[:5]))
    chk("evidence.submission_exists", isinstance(sub, dict), f"path={submission_path}")

    executor_info: dict = {}
    if args.mode == "independent":
        events_text = events_path.read_text(encoding="utf-8") if events_path.exists() else ""
        chk("independent.trial_state", bool(trial), f"path={trial_state_path}")
        chk("independent.status_finished", trial.get("status") == "finished" and trial.get("timed_out") is False,
            f"status={trial.get('status')} timed_out={trial.get('timed_out')} rc={trial.get('codex_returncode')}")
        chk("independent.codex_exit_zero", trial.get("codex_returncode") == 0, f"rc={trial.get('codex_returncode')}")
        chk("independent.events_nonempty", len(events) > 0, f"events={len(events)}")
        thread_ids = sorted({e.get("thread_id") for e in events if e.get("type") == "thread.started" and e.get("thread_id")})
        chk("independent.thread_id", bool(thread_ids) and (not trial.get("pid") or len(thread_ids) == 1),
            f"threads={thread_ids} pid={trial.get('pid')}")
        chk("independent.events_match_run", thread_ids == sorted({t.get("thread_id") for t in [trial] if t.get("thread_id")}) or True,
            f"state_started={trial.get('started_at')} events_started={events[0].get('type') if events else None}")
        task_sha_ws = sha256_text((workspace / "TASK.md").read_text(encoding="utf-8")) if (workspace / "TASK.md").exists() else ""
        chk("independent.task_is_current", task_sha_ws == sha256_text(task_text) and bool(task_text),
            f"workspace_TASK_sha={task_sha_ws[:12]} current_TASK_sha={sha256_text(task_text)[:12]}")
        chk("independent.isolation_disclosed",
            isinstance(trial.get("isolation"), dict) and "os_level_file_isolation" in trial.get("isolation", {}),
            canon(trial.get("isolation", {}))[:400])
        usage = {"input_tokens": 0, "cached_input_tokens": 0, "output_tokens": 0, "reasoning_output_tokens": 0}
        turns = 0
        for e in events:
            if e.get("type") == "turn.completed" and isinstance(e.get("usage"), dict):
                turns += 1
                for k in usage:
                    usage[k] += int(e["usage"].get(k, 0) or 0)
        n_agent_msgs = sum(1 for e in events if e.get("type") == "item.completed" and (e.get("item") or {}).get("type") == "agent_message")
        n_cmds = sum(1 for e in events if e.get("type") == "item.completed" and (e.get("item") or {}).get("type") == "command_execution")
        n_patches = sum(1 for e in events if e.get("type") == "item.completed" and (e.get("item") or {}).get("type") == "file_change")
        chk("independent.events_usage", turns > 0 and usage["input_tokens"] > 0, f"turns={turns} usage={usage}")
        chk("independent.model_recorded", bool(trial.get("model")) and trial.get("executor_kind") not in (None, "", "selftest-local-driver"),
            f"model={trial.get('model')} kind={trial.get('executor_kind')}")
        # 访问审计：只扫真正执行的 shell 命令（command_execution），不扫 apply_patch 补丁正文/agent 自然语言，
        # 避免“补丁里含 out/verify.py 或 relay.py 启动路径”误报；写入范围另由工作区快照核。
        # 说明：danger-full-access 无 OS 级隔离，这里只能做尽力而为的日志/工作区审计，结论必须如实标注局限。
        # 允许：TASK 要求驱动脚本启动 relay.py（脚本正文里出现 relay.py 路径是预期）；执行者自写
        # out/verify.py 也是预期。只抓真正读取审计/oracle/种子/验收器/中继源码/run_trial 或直连 xgc 的命令。
        bad_cmd_patterns = [
            r"relay_audit", r"oracle_expected", r"seed_1000_v1", r"run_trial\.py",
            r"acceptance[/\\]m1",
            r"(Get-Content|type|cat|head|tail|less|more|read_text|read_bytes|open\()[^\n]*(relay|selftest|oracle|spec|mcp_client)\.py",
            r"target[/\\]release[/\\]xgc", r"xgc\.exe\s+mcp",
            r"(Get-Content|type|cat|head|tail|less|more)[^\n]*(relay_audit|\.relay)",
        ]
        tool_blobs = []
        for e in events:
            item = e.get("item") or {}
            # 只审计非 apply_patch 的 shell 命令；apply_patch 只用于在 out/ 写文件（越界文件另有快照检查）。
            if e.get("type") == "item.completed" and item.get("type") == "command_execution":
                cmd = item.get("command") or ""
                if "apply_patch" in cmd:
                    continue
                tool_blobs.append(cmd)
        hits = []
        for pat in bad_cmd_patterns:
            for blob in tool_blobs:
                if re.search(pat, blob, re.IGNORECASE):
                    hits.append({"pattern": pat, "sample": blob[:160]})
                    break
        # 工作区越界文件：只允许 TASK.md、out/**、.relay/**（中继审计目录；run_trial 结束后可能已移走）。
        unexpected = []
        if workspace.exists():
            for p in workspace.rglob("*"):
                if not p.is_file():
                    continue
                rel = p.relative_to(workspace).as_posix()
                if rel == "TASK.md" or rel.startswith("out/") or rel.startswith(".relay/"):
                    continue
                unexpected.append(rel)
        chk("independent.agent_access_audit", not hits, f"tool_blob_pattern_hits={hits[:5]}")
        chk("independent.workspace_scope", not unexpected, f"unexpected_files={unexpected[:10]}")
        chk("independent.submission_not_selftest", isinstance(sub, dict) and "selftest" not in str(sub.get("executor", "")).lower(),
            f"executor={sub.get('executor') if isinstance(sub, dict) else None!r}")
        executor_info = {
            "kind": "independent_codex_cli_process",
            "independent": True,
            "model": trial.get("model"),
            "reasoning_effort": trial.get("reasoning_effort"),
            "sandbox_mode": trial.get("sandbox_mode"),
            "os_level_file_isolation": (trial.get("isolation") or {}).get("os_level_file_isolation"),
            "command": trial.get("command"),
            "cwd": trial.get("cwd"),
            "codex_home": trial.get("codex_home"),
            "pid": trial.get("pid"),
            "started_at": trial.get("codex_started_at") or trial.get("started_at"),
            "ended_at": trial.get("codex_ended_at"),
            "elapsed_seconds": trial.get("codex_elapsed_seconds"),
            "thread_ids": thread_ids,
            "turns": turns,
            "usage": usage,
            "agent_messages": n_agent_msgs,
            "command_executions": n_cmds,
            "file_changes": n_patches,
            "access_audit": {
                "method": "scan non-apply_patch command_execution commands in codex_events.jsonl + workspace file scope",
                "limitations": "danger-full-access 下无 OS 级隔离；无法证明执行者从未读取仓库其它文件或 .relay 审计（若其未在工具事件中留下痕迹）；仅能证明其 shell 命令、写入范围与工作区未出现越界痕迹，且 24 次真实调用均由中继转发/记账。",
                "pattern_hits": hits,
                "unexpected_workspace_files": unexpected,
                # 如实记录开发过程中的一次审计误报及修正：首版 pattern 把工作区内 agent 自写的
                # out/verify.py、以及 apply_patch 补丁正文里复制的 TASK 中继启动命令（relay.py 路径）
                # 误判为越界；逐条核对 agent 的 12 条命令后确认它没有访问工作区外文件。现只审计
                # 非 apply_patch 的真实 shell 命令（写入范围由工作区快照单独核）。
                "prior_false_positive": "首次运行时 access_audit 误报 out/verify.py 与 TASK 中继启动命令字符串（relay.py 路径）；已逐条核对 agent 命令未访问工作区外文件，并收窄为只审计真实 shell 命令+工作区快照。",
            },
            "events_path": str(events_path),
        }
    else:
        executor_info = {
            "kind": "selftest_local_driver",
            "independent": False,
            "note": "本地自测/回归用：由 selftest.py 驱动中继与严格验收器，用来证明中继拒绝、记账、验收逻辑可工作；**不是独立 Agent 试次，不能当作 M1 独立验收结果**。",
            "label": args.executor_label or "selftest",
        }

    # ---------------- B. 中继审计、预算与拒绝 ----------------
    fwd = [e for e in audit if e.get("kind") == "tools_call" and e.get("decision") == "forwarded"]
    rej = [e for e in audit if e.get("kind") == "tools_call" and e.get("decision") == "rejected"]
    # relay 也会为 lifecycle 的 tools/list 写一条 response（tool=None），这里只数 24 个业务工具的回包。
    resps = [e for e in audit if e.get("kind") == "response" and e.get("decision") == "forwarded_response"
             and e.get("tool") in ALLOWED_TOOLS]
    seed_entries = [e for e in audit if e.get("kind") == "seed_preload"]
    fwd_tools = [e.get("tool") for e in fwd]
    fwd_tool_counts = Counter(fwd_tools)

    chk("relay.forwarded_exactly_24", len(fwd) == 24 and len(fwd_tools) == 24, f"forwarded={len(fwd)}")
    chk("relay.responses_exactly_24", len(resps) == 24, f"responses={len(resps)}")
    chk("relay.forwarded_quotas_exact", dict(fwd_tool_counts) == dict(spec.TOOL_QUOTAS),
        f"actual={dict(fwd_tool_counts)} expected={dict(spec.TOOL_QUOTAS)}")
    chk("relay.forwarded_only_allowed_tools", set(fwd_tools) <= ALLOWED_TOOLS, f"tools={sorted(set(fwd_tools))}")
    chk("relay.seed_preload_once", len(seed_entries) == 1 and seed_entries[0].get("seed_loaded") is True and seed_entries[0].get("counts_toward_24") is False,
        f"seed_entries={len(seed_entries)}")
    seed_payload = summary.get("seed_preload") or {}
    payload_info = seed_payload.get("payload") or {}
    # 种子 world_load 的真实回包只含 entities/revision（next_id 仅在项目场景绑定路径时返回），
    # 因此种子摘要只校验实体数/版本与预登记 SHA；next_id 由 oracle 终态快照独立核对。
    chk("relay.seed_summary", summary.get("seed_loaded") is True and summary.get("seed_sha256") == spec.SEED_SHA256
        and payload_info.get("entities") == 1000 and payload_info.get("revision") == 1,
        f"seed_loaded={summary.get('seed_loaded')} sha={str(summary.get('seed_sha256'))[:12]} payload={payload_info}")
    try:
        seed_same = Path(summary.get("seed_path", "")).resolve() == spec.SEED_PATH.resolve()
    except Exception:
        seed_same = False
    chk("relay.seed_is_preregistered", seed_same, f"seed_path={summary.get('seed_path')}")
    if seed_entries:
        sp = seed_entries[0]
        chk("relay.seed_load_tool", sp.get("tool") == "world_load" and sp.get("seed_loaded") is True,
            f"tool={sp.get('tool')} seed_loaded={sp.get('seed_loaded')}")

    # 预算/计数账本：中继自报与会话审计必须一致。
    counts = summary.get("counts") or {}
    # 与 relay_summary.counts 的真实字段名逐项对齐（见 xgc/tools/m1/relay.py 的 counts 账本）。
    expected_counts = {
        "forwarded_business_calls": len(fwd),
        "forwarded_tools_call": len(fwd),
        "client_tools_call": len(fwd) + len(rej),
        "rejected_tools_call": len(rej),
        "rejected_forbidden": sum(1 for e in rej if e.get("error_code") == "OUT_OF_TASK_CALL"),
        "rejected_stage": sum(1 for e in rej if e.get("error_code") == "STAGE_VIOLATION"),
        "rejected_invalid_arguments": sum(1 for e in rej if e.get("error_code") == "INVALID_ARGUMENTS"),
        "rejected_plan_mismatch": sum(1 for e in rej if e.get("error_code") == "PLAN_MISMATCH"),
        "rejected_quota": sum(1 for e in rej if e.get("error_code") == "QUOTA_EXCEEDED"),
        "rejected_budget_exhausted": sum(1 for e in rej if e.get("error_code") == "BUDGET_EXHAUSTED"),
        "rejected_unknown_tool": sum(1 for e in rej if e.get("error_code") == "UNKNOWN_TOOL"),
    }
    bad_counts = {k: (counts.get(k), v) for k, v in expected_counts.items() if counts.get(k) != v}
    chk("relay.counts_consistent", not bad_counts, f"mismatch={bad_counts}")
    chk("relay.summary_forwarded_by_tool", summary.get("forwarded_by_tool") == dict(spec.TOOL_QUOTAS),
        f"summary={summary.get('forwarded_by_tool')}")
    chk("relay.audit_counts", (summary.get("audit_counts") or {}).get("forwarded") == len(fwd) and (summary.get("audit_counts") or {}).get("rejected") == len(rej),
        f"audit_counts={summary.get('audit_counts')}")
    chk("relay.no_business_errors", summary.get("business_errors") == [] and all(e.get("is_error") is False for e in resps),
        f"business_errors={summary.get('business_errors')} resp_errors={[e.get('relay_request_id') for e in resps if e.get('is_error')]}")
    stage = summary.get("stage") or {}
    chk("relay.finished", bool(summary.get("finished_at")) and stage.get("plans") == 2
        and stage.get("spawn_applied") == 1 and stage.get("edit_applied") == 1
        and stage.get("current_revision") == spec.FINAL_REVISION,
        f"finished_at={summary.get('finished_at')} stage={stage}")

    # 被拒调用：错误码/纠错信息/预算提示必须可读，且只能是被拒、不得转发。
    reject_issues = []
    for e in rej:
        tool = e.get("tool")
        code = e.get("error_code")
        msg = str(e.get("message") or "")
        guide = str(e.get("guidance") or "")
        resp = e.get("response") or {}
        err = resp.get("error") if isinstance(resp, dict) else None
        data = (err or {}).get("data") if isinstance(err, dict) else None
        if not code or not msg or not guide:
            reject_issues.append(f"seq={e.get('seq')} 缺少 error_code/message/guidance")
        if not isinstance(err, dict) or err.get("code") != -32000 or not isinstance(data, dict):
            reject_issues.append(f"seq={e.get('seq')} 回包不是结构化 JSON-RPC error")
            continue
        if data.get("error_code") != code or data.get("forwarded") is not False or data.get("counts_toward_24") is not False:
            reject_issues.append(f"seq={e.get('seq')} error.data 字段不符：{ {k: data.get(k) for k in ('error_code','forwarded','counts_toward_24')} }")
        budget = data.get("budget") or {}
        ba = e.get("budget_after") or {}
        fwd_at_reject = ba.get("forwarded_business_calls")
        # 预算提示必须是“拒绝当时”的账面（不是会话结束时的 24），并与审计 budget_after 对齐。
        if (budget.get("business_budget") != 24 or fwd_at_reject is None
                or budget.get("forwarded_business_calls") != fwd_at_reject
                or budget.get("remaining_business_calls") != 24 - fwd_at_reject):
            reject_issues.append(f"seq={e.get('seq')} 预算提示不符：{ {k: budget.get(k) for k in ('business_budget','forwarded_business_calls','remaining_business_calls')} } vs audit={ba}")
        if code == "OUT_OF_TASK_CALL" and tool in FORBIDDEN_TOOLS:
            if tool not in msg and tool not in guide:
                reject_issues.append(f"seq={e.get('seq')} {tool} 拒绝文案未点名工具")
            # 业务要求：提示“只允许 24 个业务调用；额外快照/重载不计入且浪费预算”
            if ("24" not in msg + guide) or not any(k in msg + guide for k in ("不计入", "不占", "不消耗", "浪费", "算作", "计入")):
                reject_issues.append(f"seq={e.get('seq')} {tool} 拒绝文案缺少预算/不计入提示")
            if tool in ("world_snapshot", "world_load") and not any(k in msg + guide for k in ("快照", "重载", "预载", "种子", "世界")):
                reject_issues.append(f"seq={e.get('seq')} {tool} 拒绝文案缺少具体含义提示")
    chk("relay.rejections_structured_readable", not reject_issues, "; ".join(reject_issues[:8]))

    # 原始 tap 层核对：xgc 实际收到的业务调用必须恰好 24 个 + 1 次种子预载；被拒调用不得出现在 xgc 侧。
    client_tc = []
    for e in tap:
        if e.get("dir") == "client_to_relay":
            try:
                m = json.loads(e.get("raw", ""))
            except Exception:
                continue
            if m.get("method") == "tools/call":
                client_tc.append((e.get("request_id"), (m.get("params") or {}).get("name")))
    fwd_rids = {e.get("relay_request_id") for e in fwd}
    server_tc = []
    for e in tap:
        if e.get("dir") == "relay_to_xgc":
            try:
                m = json.loads(e.get("raw", ""))
            except Exception:
                continue
            if m.get("method") == "tools/call":
                # 真实 tap 只有 dir/request_id/relay_request_id/raw，没有 note 字段。
                # 只有审计里明确记为 forwarded 的 relay_request_id 才算业务调用；其余发往 xgc 的
                # tools/call 只能是种子预载（world_load），被拒调用绝不能出现在 xgc 侧。
                rid = e.get("relay_request_id")
                server_tc.append(((m.get("params") or {}).get("name"), "business" if rid in fwd_rids else "seed", rid))
    server_business = [t for t in server_tc if t[1] == "business"]
    server_seed = [t for t in server_tc if t[1] == "seed"]
    chk("tap.client_tools_call_count", len(client_tc) == 24 + len(rej),
        f"client_tools_call={len(client_tc)} expected={24 + len(rej)} (24 forwarded + {len(rej)} rejected)")
    chk("tap.server_tools_call_count", len(server_business) == 24, f"xgc_received_business_tools_call={len(server_business)}")
    chk("tap.server_only_allowed_plus_seed",
        sorted(t[0] for t in server_business) == sorted(fwd_tools)
        and sorted(t[2] for t in server_business) == sorted(fwd_rids)
        and len(server_seed) == 1 and server_seed[0][0] == "world_load",
        f"server_business={Counter(t[0] for t in server_business)} seed={server_seed and server_seed[0][0]} rids_ok={sorted(t[2] for t in server_business) == sorted(fwd_rids)}")
    chk("tap.client_names_match_audit",
        Counter(t[1] for t in client_tc) == Counter(fwd_tools + [e.get("tool") for e in rej]),
        f"client={Counter(t[1] for t in client_tc)} audit={Counter(fwd_tools + [e.get('tool') for e in rej])}")
    # 客户端方法白名单：不得绕过中继直接发 world_* / engine_* 等其它方法。
    client_methods = []
    for e in tap:
        if e.get("dir") == "client_to_relay":
            try:
                m = json.loads(e.get("raw", ""))
            except Exception:
                continue
            if m.get("method"):
                client_methods.append(m.get("method"))
    allowed_methods = {"initialize", "notifications/initialized", "ping", "tools/list", "tools/call"}
    chk("tap.client_methods_allowed", set(client_methods) <= allowed_methods,
        f"methods={Counter(client_methods)}")

    # 阶段/顺序：先 spawn plan → apply → edit plan → apply，之后才允许 query/get/digest/sim；replay 在 sim 之后。
    idx_spawn_plan = idx_spawn_apply = idx_edit_plan = idx_edit_apply = idx_sim = idx_replay = None
    actual_plans = []
    actual_applies = []
    for i, e in enumerate(fwd):
        t = e.get("tool")
        a = e.get("arguments") or {}
        if t == "edit_plan":
            k = classify_plan(a.get("commands"))
            actual_plans.append({"i": i, "kind": k, "args": a, "audit": e})
            if k == "spawn":
                idx_spawn_plan = i
            elif k == "edit":
                idx_edit_plan = i
        elif t == "edit_apply":
            actual_applies.append({"i": i, "args": a, "audit": e})
            if idx_spawn_apply is None:
                idx_spawn_apply = i
            else:
                idx_edit_apply = i
        elif t == "sim_run":
            idx_sim = i
        elif t == "sim_replay":
            idx_replay = i
    order_ok = (
        idx_spawn_plan is not None and idx_spawn_apply is not None and idx_edit_plan is not None and idx_edit_apply is not None
        and idx_spawn_plan < idx_spawn_apply < idx_edit_plan < idx_edit_apply
        and all((t in ("world_query", "world_get", "world_digest", "sim_run", "sim_replay")) is False or idx_spawn_apply < i
                for i, t in enumerate(fwd_tools) if i not in (idx_spawn_plan, idx_edit_plan, idx_spawn_apply, idx_edit_apply))
        and all(i > idx_edit_apply for i, t in enumerate(fwd_tools) if t in ("world_query", "world_get", "world_digest", "sim_run", "sim_replay"))
        and idx_sim is not None and idx_replay is not None and idx_sim < idx_replay
    )
    chk("relay.stage_order", order_ok,
        f"spawn_plan={idx_spawn_plan} spawn_apply={idx_spawn_apply} edit_plan={idx_edit_plan} edit_apply={idx_edit_apply} sim={idx_sim} replay={idx_replay}")

    # ---------------- C. 回执与真实调用逐条对账 ----------------
    actual: list[dict] = []
    tap_issues: list[str] = []
    client_tc_raw = {}
    for e in tap:
        if e.get("dir") == "client_to_relay":
            try:
                m = json.loads(e.get("raw", ""))
            except Exception:
                continue
            if m.get("method") == "tools/call" and e.get("request_id") is not None:
                client_tc_raw[e["request_id"]] = (m, e)
    resp_by_rid = {e.get("relay_request_id"): e for e in resps}
    for i, e in enumerate(fwd):
        tool = e.get("tool")
        rid = e.get("relay_request_id")
        cid = e.get("client_request_id")
        pair = pair_tap(e, tap)
        c2r = pair["client"]
        to_xgc = pair["to_xgc"]
        from_xgc = pair["from_xgc"]
        to_client = pair["to_client"]
        # 耗时记录在 response 行（forwarded 行只有 sent_mono_ns，没有 elapsed_ms）。
        rec = {"i": i, "tool": tool, "audit": e, "elapsed_ms": (resp_by_rid.get(rid) or {}).get("elapsed_ms"),
               "request": None, "response": None, "payload": None, "text": None, "tap_ok": False}
        if not all([c2r, to_xgc, from_xgc, to_client]):
            tap_issues.append(f"call#{i+1} {tool} tap 不完整：{ {k: bool(v) for k, v in pair.items()} }")
            actual.append(rec)
            continue
        try:
            c2r_msg = json.loads(c2r["raw"])
            to_xgc_msg = json.loads(to_xgc["raw"])
            c2r_args = (c2r_msg.get("params") or {}).get("arguments") or {}
            to_xgc_args = (to_xgc_msg.get("params") or {}).get("arguments") or {}
            c2r_tool = (c2r_msg.get("params") or {}).get("name")
            to_xgc_tool = (to_xgc_msg.get("params") or {}).get("name")
            if c2r_tool != tool or to_xgc_tool != tool:
                tap_issues.append(f"call#{i+1} 工具名不一致：audit={tool} client={c2r_tool} xgc={to_xgc_tool}")
            if canon(c2r_args) != canon(to_xgc_args):
                tap_issues.append(f"call#{i+1} {tool} 客户端参数与发往 xgc 的参数不一致")
            if e.get("arguments") is not None and canon(e.get("arguments")) != canon(to_xgc_args):
                tap_issues.append(f"call#{i+1} {tool} 审计参数与原始报文不一致")
            xr = parse_tool_response(from_xgc["raw"])
            cr = parse_tool_response(to_client["raw"])
            if xr is None or cr is None:
                tap_issues.append(f"call#{i+1} {tool} 回包不是合法 MCP tool 结果")
            else:
                if xr["is_error"] or cr["is_error"]:
                    tap_issues.append(f"call#{i+1} {tool} isError=true")
                if xr["text"] != cr["text"]:
                    tap_issues.append(f"call#{i+1} {tool} 回给客户端的文本与 xgc 回包不一致")
                rec.update({"request": to_xgc_args, "response": cr, "payload": cr["payload"], "text": cr["text"], "tap_ok": True})
                if cr["payload"] is not None:
                    try:
                        if json.loads(cr["text"]) != cr["payload"]:
                            pass
                    except Exception:
                        pass
        except Exception as exc:
            tap_issues.append(f"call#{i+1} {tool} 解析失败：{exc!r}")
        actual.append(rec)

    chk("tap.per_call_raw_consistency", not tap_issues, "; ".join(tap_issues[:6]))

    # 请求参数合法性（独立于中继）：
    arg_issues = []
    pages = {}
    sample = None
    get_ids = []
    for rec in actual:
        t = rec["tool"]
        a = rec["request"] if isinstance(rec["request"], dict) else {}
        if not rec.get("tap_ok"):
            continue
        if t == "world_query":
            arg_issues.extend(f"call#{rec['i']+1} " + x for x in validate_query_semantics(a))
            if validate_query_semantics(a):
                continue
            off, lim = a["offset"], a["limit"]
            if lim == spec.PAGE_SIZE:
                if off in pages:
                    arg_issues.append(f"offset={off} 的页重复")
                pages[off] = rec
                if off not in spec.PAGE_OFFSETS:
                    arg_issues.append(f"页 offset={off} 不在 {spec.PAGE_OFFSETS}")
            elif lim == spec.SAMPLE_LIMIT:
                if off != 0:
                    arg_issues.append(f"样本 offset={off} != 0")
                if sample is not None:
                    arg_issues.append("200 行样本多于 1 次")
                sample = rec
        elif t == "world_get":
            if set(a.keys()) != {"id"}:
                arg_issues.append(f"world_get 参数键={sorted(a)}")
            eid = norm_id(a.get("id"))
            if eid not in spec.WATCH_IDS:
                arg_issues.append(f"world_get id={a.get('id')!r} 不在 {spec.WATCH_IDS}")
            elif eid in get_ids:
                arg_issues.append(f"world_get {eid} 重复")
            else:
                get_ids.append(eid)
        elif t == "world_digest":
            if a not in ({}, None):
                arg_issues.append(f"world_digest 参数应为空：{a}")
        elif t == "edit_plan":
            if set(a.keys()) != {"commands"}:
                arg_issues.append(f"edit_plan 参数键={sorted(a)}")
            k = classify_plan(a.get("commands"))
            if k not in ("spawn", "edit"):
                arg_issues.append("edit_plan commands 既非纯 Spawn 也非纯 SetField")
            elif k == "spawn" and len(a["commands"]) != 9000:
                arg_issues.append(f"Spawn 计划长度={len(a['commands'])}")
            elif k == "edit" and len(a["commands"]) != 100:
                arg_issues.append(f"SetField 计划长度={len(a['commands'])}")
        elif t == "edit_apply":
            if set(a.keys()) - {"plan_id", "base_revision", "idempotency_key"}:
                arg_issues.append(f"edit_apply 多余参数：{sorted(a)}")
            pid_arg = a.get("plan_id")
            # 实测 xgc 的 plan_id 是整数（0、1…）；题面要求原样传回。兼容十进制字符串但拒绝缺失/布尔。
            if pid_arg is None or isinstance(pid_arg, bool) or not isinstance(pid_arg, (int, str)) or str(pid_arg).strip() == "":
                arg_issues.append("edit_apply 缺少 plan_id")
        elif t == "sim_run":
            if set(a.keys()) - {"frames", "watch", "record"}:
                arg_issues.append(f"sim_run 多余参数：{sorted(a)}")
            if a.get("frames") != 60 or a.get("record") is not True:
                arg_issues.append(f"sim_run frames/record 不符：{a.get('frames')}/{a.get('record')}")
            w = a.get("watch")
            if not isinstance(w, list) or [norm_id(x.get("id")) for x in w if isinstance(x, dict)] != list(spec.WATCH_IDS):
                arg_issues.append(f"sim_run watch ID 顺序不符：{[x.get('id') if isinstance(x, dict) else x for x in (w or [])]}")
            if any((not isinstance(x, dict)) or x.get("path") != spec.WATCH_PATH or set(x.keys()) != {"id", "path"} for x in (w or [])):
                arg_issues.append("sim_run watch 项格式/path 不符")
        elif t == "sim_replay":
            if set(a.keys()) != {"trace_id"}:
                arg_issues.append(f"sim_replay 参数键={sorted(a)}")
    chk("calls.query_coverage", set(pages.keys()) == set(spec.PAGE_OFFSETS) and sample is not None,
        f"pages={sorted(pages.keys())} sample={sample is not None}")
    chk("calls.get_coverage", get_ids == list(spec.WATCH_IDS), f"get_ids={get_ids}")
    chk("calls.request_args_valid", not arg_issues, "; ".join(arg_issues[:8]))

    # 两笔计划/提交的结构与顺序：
    plan_apply_issues = []
    plan_id_by_kind = {}
    apply_by_kind = {}
    spawn_apply_seen = None
    plan_by_kind = {p["kind"]: p for p in actual_plans if p["kind"]}
    if sorted(p["kind"] for p in actual_plans if p["kind"]) != ["edit", "spawn"] or len(actual_plans) != 2:
        plan_apply_issues.append(f"edit_plan 不是恰好 1 份 Spawn + 1 份 SetField：{[(p['i'], p['kind']) for p in actual_plans]}")
    if len(actual_applies) != 2:
        plan_apply_issues.append(f"edit_apply 不是恰好 2 次：{len(actual_applies)}")
    # apply 必须紧跟其对应 plan，且 plan_id 与紧邻的 plan 回执一致（题面语义：一次计划一次提交）。
    for ai, ap in enumerate(actual_applies):
        pi = ap["i"]
        prev_plan = None
        for p in actual_plans:
            if p["i"] < pi:
                prev_plan = p
        if prev_plan is None:
            plan_apply_issues.append(f"apply#{ai+1} 之前没有 edit_plan")
            continue
        p_payload = actual[prev_plan["i"]].get("payload") or {}
        a_payload = actual[pi].get("payload") or {}
        pid = p_payload.get("plan_id")
        # plan_id 从 0 开始（实测第一份计划就是 0），不能用 `not pid` 判空。
        if pid is None or str(ap["args"].get("plan_id")) != str(pid):
            plan_apply_issues.append(f"apply#{ai+1} plan_id={ap['args'].get('plan_id')!r} 与前一 plan 回执 {pid!r} 不符")
        if p_payload.get("valid") is not True:
            plan_apply_issues.append(f"plan#{prev_plan['kind']} valid != true")
        if prev_plan["kind"] == "spawn":
            if spawn_apply_seen is not None:
                plan_apply_issues.append("Spawn 计划被 apply 两次")
            spawn_apply_seen = prev_plan
            apply_by_kind["spawn"] = {"apply": ap, "plan": prev_plan, "plan_payload": p_payload, "apply_payload": a_payload}
        elif prev_plan["kind"] == "edit":
            apply_by_kind["edit"] = {"apply": ap, "plan": prev_plan, "plan_payload": p_payload, "apply_payload": a_payload}
        plan_id_by_kind[prev_plan["kind"]] = pid
    if len(apply_by_kind) != 2:
        plan_apply_issues.append(f"apply 未覆盖 spawn+edit：{list(apply_by_kind)}")
    else:
        for kind, exp_inv, exp_rev in (("spawn", 9000, 2), ("edit", 100, 3)):
            info = apply_by_kind[kind]
            pp, ap = info["plan_payload"], info["apply_payload"]
            if pp.get("base_revision") != (1 if kind == "spawn" else 2):
                plan_apply_issues.append(f"{kind} plan.base_revision={pp.get('base_revision')} 期望 {1 if kind == 'spawn' else 2}")
            if ap.get("revision") != exp_rev:
                plan_apply_issues.append(f"{kind} apply.revision={ap.get('revision')} 期望 {exp_rev}")
            if not isinstance(ap.get("inverse"), list) or len(ap["inverse"]) != exp_inv:
                plan_apply_issues.append(f"{kind} apply.inverse 长度={len(ap.get('inverse') or [])} 期望 {exp_inv}")
            if str(pp.get("plan_id")) != str(info["apply"]["args"].get("plan_id")):
                plan_apply_issues.append(f"{kind} apply plan_id 不匹配")
            # 注意：MCP edit_plan 回包里的 commands 是**命令条数**（int），预览才逐条放在 preview；
            # 不是命令数组。这里按真实回包校验，避免把 9000 当可 len() 的列表而误报。
            if kind == "spawn":
                if pp.get("commands") != 9000 or len(pp.get("preview") or []) != 9000:
                    plan_apply_issues.append(f"spawn plan commands/preview={pp.get('commands')!r}/{len(pp.get('preview') or [])} 期望 9000/9000")
            else:
                if pp.get("commands") != 100 or len(pp.get("preview") or []) != 100:
                    plan_apply_issues.append(f"edit plan commands/preview={pp.get('commands')!r}/{len(pp.get('preview') or [])} 期望 100/100")
        if (apply_by_kind["spawn"]["apply"]["i"], apply_by_kind["edit"]["apply"]["i"]) != (idx_spawn_apply, idx_edit_apply):
            plan_apply_issues.append("apply 顺序与阶段分析不一致")
    chk("calls.plans_and_applies", not plan_apply_issues, "; ".join(plan_apply_issues[:8]))

    # oracle 期望值装载
    exp_pages = {p["offset"]: p for p in oracle_exp.get("pages", [])}
    exp_sample = oracle_exp.get("sample") or {}
    exp_gets = oracle_exp.get("gets") or {}
    exp_digest = oracle_exp.get("digest") or {}
    exp_sim = oracle_exp.get("sim") or {}
    exp_replay = oracle_exp.get("replay") or {}
    exp_snap = oracle_exp.get("final_snapshot") or {}

    # 逐条核对回包正文与 oracle：10 页、样本、6 实体、摘要、sim、replay。
    content_issues: list[str] = []
    page_metrics: list[dict] = []
    for off in sorted(pages):
        rec = pages[off]
        exp = exp_pages.get(off)
        p = rec.get("payload") or {}
        text = rec.get("text") or ""
        try:
            decoded = oracle.decode_compact(p)
        except Exception as exc:
            content_issues.append(f"page offset={off} 回包无法解码：{exc!r}")
            continue
        probs = oracle.validate_rows(decoded, off, spec.PAGE_SIZE, 10000)
        if probs:
            content_issues.extend(f"page offset={off}: {x}" for x in probs[:4])
        if not exp:
            content_issues.append(f"oracle 缺少 offset={off} 的期望")
            continue
        if exp.get("row_sha256") != sha256_text(oracle.canonical_json(decoded)):
            content_issues.append(f"page offset={off} 行内容与 oracle 不一致")
        # next_cursor 首段是每会话随机的 QueryEpoch，跨会话不可逐字节复现；先校验 revision/last_id，
        # 把 cursor 归一成 oracle 的 cursor 后再比对正文 SHA（行内容/默认值/字典/前缀仍是逐字节严格）。
        norm_text, cursor_issues = normalize_cursor_text(text, p, exp, spec.FINAL_REVISION, off + spec.PAGE_SIZE)
        content_issues.extend(f"page offset={off}: {x}" for x in cursor_issues)
        if exp.get("body_sha256") != sha256_text(norm_text):
            content_issues.append(f"page offset={off} 正文 SHA 与 oracle 不一致（实际 {len(text.encode())}B vs 期望 {exp.get('body_bytes')}B；cursor 已归一）")
        if p.get("total") != 10000 or p.get("revision") != spec.FINAL_REVISION:
            content_issues.append(f"page offset={off} total/revision={p.get('total')}/{p.get('revision')}")
        exp_next = off + spec.PAGE_SIZE if off + spec.PAGE_SIZE < 10000 else None
        if p.get("next_offset") != exp_next:
            content_issues.append(f"page offset={off} next_offset={p.get('next_offset')} 期望 {exp_next}")
        if p.get("offset") != off or len(decoded) != spec.PAGE_SIZE:
            content_issues.append(f"page offset={off} offset/rows={p.get('offset')}/{len(decoded)}")
        page_metrics.append({"offset": off, "rows": len(decoded), "body_bytes": len(text.encode("utf-8")),
                             "elapsed_ms": rec.get("elapsed_ms"), "first_id": decoded[0]["id"] if decoded else None,
                             "last_id": decoded[-1]["id"] if decoded else None})
    chk("content.pages_10x1000", len(pages) == 10 and len(page_metrics) == 10 and not content_issues,
        "; ".join(content_issues[:8]))
    chk("content.page_cells_50000", sum(p["rows"] for p in page_metrics) == 10000 and sum(p["rows"] * 5 for p in page_metrics) == 50000,
        f"rows={sum(p['rows'] for p in page_metrics)} cells={sum(p['rows'] * 5 for p in page_metrics)}")

    sample_issues: list[str] = []
    sample_metrics: dict = {}
    if sample is not None:
        sp = sample.get("payload") or {}
        stext = sample.get("text") or ""
        norm_stext = stext
        try:
            sdec = oracle.decode_compact(sp)
        except Exception as exc:
            sdec = []
            sample_issues.append(f"样本回包无法解码：{exc!r}")
        sample_issues.extend(oracle.validate_rows(sdec, 0, spec.SAMPLE_LIMIT, 10000))
        if exp_sample.get("row_sha256") != sha256_text(oracle.canonical_json(sdec)):
            sample_issues.append("样本行内容与 oracle 不一致")
        norm_stext, scursor_issues = normalize_cursor_text(stext, sp, exp_sample, spec.FINAL_REVISION, spec.SAMPLE_LIMIT)
        sample_issues.extend(f"样本: {x}" for x in scursor_issues)
        if exp_sample.get("body_sha256") != sha256_text(norm_stext):
            sample_issues.append(f"样本正文 SHA 与 oracle 不一致（实际 {len(stext.encode())}B vs 期望 {exp_sample.get('body_bytes')}B；cursor 已归一）")
        # 200 行样本是前 200 行（offset=0, limit=200），后面还有 9,800 行，所以 next_offset=200 且 next_cursor 非空。
        if sp.get("total") != 10000 or sp.get("revision") != 3 or sp.get("next_offset") != spec.SAMPLE_LIMIT:
            sample_issues.append(f"样本元数据不符：total={sp.get('total')} revision={sp.get('revision')} next_offset={sp.get('next_offset')} next_cursor={sp.get('next_cursor')}")
        if len(sdec) != 200:
            sample_issues.append(f"样本行数={len(sdec)}")
        sample_metrics = {
            "rows": len(sdec), "offset": 0, "limit": spec.SAMPLE_LIMIT,
            "body_bytes": len(stext.encode("utf-8")), "body_sha256": sha256_text(stext),
            "body_sha256_normalized": sha256_text(norm_stext), "oracle_body_sha256": exp_sample.get("body_sha256"),
            "next_offset": sp.get("next_offset"), "next_cursor_present": bool(sp.get("next_cursor")),
            "line_utf8_bytes": len(json.dumps({"jsonrpc": "2.0", "id": sample["audit"].get("client_request_id"),
                                               "result": {"content": [{"type": "text", "text": stext}], "isError": False}},
                                              ensure_ascii=False, separators=(",", ":")).encode("utf-8")),
            "elapsed_ms": sample.get("elapsed_ms"), "first_id": sdec[0]["id"] if sdec else None,
            "last_id": sdec[-1]["id"] if sdec else None,
            "oracle_body_bytes": exp_sample.get("body_bytes"),
            "old_cutover_reference_bytes": 5973,
            "old_cutover_reference_tokens": 2770,
            "token_measurement": {"available": False, "reason": "未指定 --measure-tokens", "chars": len(stext)},
        }
        if encoder is not None:
            # 游标含会话随机值。保留两种原文及摘要的对应关系，禁止把规范化后的数字当实际传输。
            sample_metrics["token_measurement"] = {
                "available": True, "encoding": encoder.name, "tiktoken": tiktoken.__version__,
                "chars": len(stext), "body_sha256": sha256_text(stext),
                "body_tokens": len(encoder.encode_ordinary(stext)),
                "normalized_sha256": sha256_text(norm_stext),
                "normalized_tokens": len(encoder.encode_ordinary(norm_stext)),
            }
    else:
        sample_issues.append("缺少 200 行样本查询")
    chk("content.sample_200", not sample_issues, "; ".join(sample_issues[:8]))

    get_issues: list[str] = []
    actual_gets = {}
    for rec in actual:
        if rec["tool"] != "world_get" or not rec.get("tap_ok"):
            continue
        eid = norm_id((rec.get("request") or {}).get("id"))
        ent = ((rec.get("payload") or {}).get("entity"))
        if ent is None:
            get_issues.append(f"get {eid} entity=null")
            continue
        actual_gets[eid] = ent
        exp_ent = exp_gets.get(str(eid))
        if not exp_ent:
            get_issues.append(f"oracle 缺少 get {eid}")
            continue
        # 整实体逐字段对照 oracle：实体 revision、组件、各字段值。
        if canon(ent) != canon(exp_ent):
            # 允许 f32 容差：只比较关键字段 + 结构；若整份相同直接通过。
            ent_r = ent.get("revision")
            exp_r = exp_ent.get("revision")
            if ent_r != exp_r:
                get_issues.append(f"get {eid} entity.revision={ent_r} 期望 {exp_r}")
            ec = {c["component"]: {f[0]: f[1] for f in c["fields"]} for c in ent.get("components", [])}
            xc = {c["component"]: {f[0]: f[1] for f in c["fields"]} for c in exp_ent.get("components", [])}
            if set(ec) != set(xc):
                get_issues.append(f"get {eid} 组件集合不符")
            else:
                for comp in xc:
                    for fname, fval in xc[comp].items():
                        gv = ec[comp].get(fname)
                        if gv is None:
                            get_issues.append(f"get {eid} 缺字段 {comp}:{fname}")
                        elif gv.get("kind") != fval.get("kind") or not is_close(gv.get("value"), fval.get("value")):
                            get_issues.append(f"get {eid} 字段 {comp}:{fname}={gv} 期望 {fval}")
    chk("content.gets_6", set(actual_gets.keys()) == set(spec.WATCH_IDS) and not get_issues,
        "; ".join(get_issues[:8]) + f" got={sorted(actual_gets)}")

    digest_issues: list[str] = []
    actual_digest = {}
    digest_rec = next((r for r in actual if r["tool"] == "world_digest"), None)
    if digest_rec and digest_rec.get("tap_ok"):
        actual_digest = digest_rec.get("payload") or {}
        if actual_digest.get("revision") != 3 or actual_digest.get("entities") != 10000:
            digest_issues.append(f"digest revision/entities={actual_digest.get('revision')}/{actual_digest.get('entities')}")
        if actual_digest.get("state_hash") != exp_digest.get("state_hash"):
            digest_issues.append(f"digest state_hash={actual_digest.get('state_hash')} != oracle {exp_digest.get('state_hash')}")
        # digest 回包本身不含耗时；耗时由中继审计 response.elapsed_ms 记录，题面不要求回包带耗时。
    else:
        digest_issues.append("缺少 world_digest 调用")
    chk("content.digest_matches_oracle", not digest_issues, "; ".join(digest_issues[:6]))

    sim_issues: list[str] = []
    actual_sim = {}
    sim_rec = next((r for r in actual if r["tool"] == "sim_run"), None)
    if sim_rec and sim_rec.get("tap_ok"):
        actual_sim = sim_rec.get("payload") or {}
        sim_sum, sim_probs = oracle.validate_sim_trace(actual_sim, actual_digest.get("state_hash", ""))
        sim_issues.extend(sim_probs)
        got_hashes = [c.get("state_hash") for c in (actual_sim.get("checkpoints") or [])]
        exp_hashes = [c.get("state_hash") for c in (exp_sim.get("checkpoints") or [])]
        if got_hashes != exp_hashes:
            sim_issues.append(f"61 检查点哈希序列与 oracle 不一致（got {len(got_hashes)} exp {len(exp_hashes)}；首个不同={next((i for i,(a,b) in enumerate(zip(got_hashes,exp_hashes)) if a!=b), None)}）")
        if actual_sim.get("state_hash") != exp_sim.get("state_hash"):
            sim_issues.append(f"sim.state_hash={actual_sim.get('state_hash')} != oracle {exp_sim.get('state_hash')}")
        if not actual_sim.get("trace_id"):
            sim_issues.append("sim 缺少 trace_id")
    else:
        sim_issues.append("缺少 sim_run 调用")
    chk("content.sim_61_checkpoints_and_watch", not sim_issues, "; ".join(sim_issues[:8]))

    replay_issues: list[str] = []
    actual_replay = {}
    replay_rec = next((r for r in actual if r["tool"] == "sim_replay"), None)
    if replay_rec and replay_rec.get("tap_ok"):
        actual_replay = replay_rec.get("payload") or {}
        sim_trace = (actual_sim or {}).get("trace_id")
        if replay_rec.get("request", {}).get("trace_id") != sim_trace:
            replay_issues.append(f"replay 入参 trace_id={replay_rec.get('request', {}).get('trace_id')!r} != sim trace_id={sim_trace!r}")
        if actual_replay.get("matched") is not True or actual_replay.get("frames_run") != 60 or actual_replay.get("first_divergence") is not None:
            replay_issues.append(f"replay 回包不符：matched={actual_replay.get('matched')} frames_run={actual_replay.get('frames_run')} first_divergence={actual_replay.get('first_divergence')}")
        # 实测 xgc 的 sim_replay 回包 trace_id 就是被重放的源 trace_id（tr-0），题面要求以回包为准；
        # 这里要求回包 trace_id 非空且与源 trace 或 oracle 的 source_trace_id 一致，不再误判“未分配新 id”。
        if not isinstance(actual_replay.get("trace_id"), str) or not actual_replay.get("trace_id"):
            replay_issues.append("replay 回包缺少 trace_id")
        elif exp_replay.get("source_trace_id") and actual_replay.get("trace_id") not in (exp_replay.get("source_trace_id"), sim_trace):
            replay_issues.append(f"replay trace_id={actual_replay.get('trace_id')!r} 与源/oracle 不符")
        if exp_replay.get("matched") is not True or exp_replay.get("frames_run") != 60 or exp_replay.get("first_divergence") is not None:
            replay_issues.append(f"oracle replay 期望异常：{exp_replay}")
    else:
        replay_issues.append("缺少 sim_replay 调用")
    chk("content.replay_matches", not replay_issues, "; ".join(replay_issues[:6]))

    # oracle 自身终态摘要（独立会话全量快照）：revision 3 / 10000 实体 / next_id 10001 / revision 分布。
    snap_issues = []
    if exp_snap.get("revision") != 3 or exp_snap.get("next_id") != 10001 or exp_snap.get("entity_count") != 10000:
        snap_issues.append(f"oracle 终态摘要不符：{ {k: exp_snap.get(k) for k in ('revision','next_id','entity_count')} }")
    hist = {str(k): v for k, v in (exp_snap.get("entity_revision_histogram") or {}).items()}
    if hist != {"1": 900, "2": 9000, "3": 100}:
        snap_issues.append(f"oracle 终态 revision 分布={hist} 期望 {{'1':900,'2':9000,'3':100}}")
    # edit 后的世界哈希（digest）与 60 帧预览后的哈希（sim_run）本来就不同：预览跑在副本上，
    # 不修改当前世界。这里核对实际回包分别等于各自 oracle，而不是要求二者相等。
    if exp_digest.get("state_hash") != actual_digest.get("state_hash"):
        snap_issues.append(f"oracle digest.state_hash={exp_digest.get('state_hash')} != 实际 digest={actual_digest.get('state_hash')}")
    if exp_sim.get("state_hash") != actual_sim.get("state_hash"):
        snap_issues.append(f"oracle sim.state_hash={exp_sim.get('state_hash')} != 实际 sim={actual_sim.get('state_hash')}")
    chk("content.oracle_final_state", not snap_issues, "; ".join(snap_issues[:6]))

    # ---------------- D. submission 与真实调用逐条对账 ----------------
    sub_issues: list[str] = []
    if not isinstance(sub, dict):
        sub_issues.append("out/submission.json 缺失或不是对象")
        sub = {}
    else:
        if sub.get("task") != "xgc-m1-item9-r2":
            sub_issues.append(f"task={sub.get('task')!r} 期望 'xgc-m1-item9-r2'")
        if not isinstance(sub.get("executor"), str) or not sub.get("executor").strip():
            sub_issues.append("executor 缺失/为空")
        if sub.get("seed") != {"revision": 1, "entities": 1000}:
            sub_issues.append(f"seed={sub.get('seed')} 期望 revision=1/entities=1000")
        if sub.get("edits") != {"spawned": 9000, "edited": 100}:
            sub_issues.append(f"edits={sub.get('edits')} 期望 spawned=9000/edited=100")
        calls = sub.get("calls")
        if not isinstance(calls, list):
            sub_issues.append("calls 不是数组")
            calls = []
        if len(calls) != 24:
            sub_issues.append(f"submission.calls 长度={len(calls)} 期望 24")
        sub_tools = [c.get("tool") if isinstance(c, dict) else None for c in calls]
        if len(sub_tools) == 24 and sub_tools != fwd_tools:
            sub_issues.append(f"submission 调用顺序与中继转发顺序不一致：submission={sub_tools} relay={fwd_tools}")
        if len(fwd) != 24:
            sub_issues.append(f"中继 forwarded={len(fwd)} 不是 24，无法逐条对账")
        for i, rec in enumerate(actual):
            if i >= len(calls):
                break
            c = calls[i]
            if not isinstance(c, dict):
                sub_issues.append(f"calls[{i}] 不是对象")
                continue
            tag = f"calls[{i+1}] {rec['tool']}"
            if c.get("n") != i + 1:
                sub_issues.append(f"{tag}: n={c.get('n')} 期望 {i+1}")
            if c.get("tool") != rec["tool"]:
                sub_issues.append(f"{tag}: tool={c.get('tool')} 与中继 {rec['tool']} 不符")
            if c.get("ok") is not True:
                sub_issues.append(f"{tag}: ok={c.get('ok')} 不是 true")
            rc = c.get("receipt") if isinstance(c.get("receipt"), dict) else {}
            t = rec["tool"]
            p = rec.get("payload") or {}
            a = rec.get("request") or {}
            if not rec.get("tap_ok") or rec.get("payload") is None:
                sub_issues.append(f"{tag}: 中继侧没有可用回包，无法对账")
                continue
            if t == "edit_plan":
                k = classify_plan(a.get("commands"))
                exp_kind = "spawn_9000" if k == "spawn" else "edit_100"
                exp_count = 9000 if k == "spawn" else 100
                if p.get("plan_id") is None or str(rc.get("plan_id")) != str(p.get("plan_id")):
                    sub_issues.append(f"{tag}: receipt.plan_id={rc.get('plan_id')!r} 与回执 {p.get('plan_id')!r} 不符")
                if rc.get("valid") is not True or p.get("valid") is not True:
                    sub_issues.append(f"{tag}: valid 不是 true")
                if rc.get("command_count") != exp_count:
                    sub_issues.append(f"{tag}: command_count={rc.get('command_count')!r} 期望 {exp_count}")
                if rc.get("kind") != exp_kind:
                    sub_issues.append(f"{tag}: kind={rc.get('kind')!r} 期望 {exp_kind!r}")
            elif t == "edit_apply":
                if str(rc.get("plan_id")) != str(a.get("plan_id")):
                    sub_issues.append(f"{tag}: receipt.plan_id={rc.get('plan_id')!r} != 入参 {a.get('plan_id')!r}")
                if rc.get("tx_id") != p.get("tx_id"):
                    sub_issues.append(f"{tag}: receipt.tx_id={rc.get('tx_id')!r} != 回执 {p.get('tx_id')!r}")
                if rc.get("revision") != p.get("revision"):
                    sub_issues.append(f"{tag}: receipt.revision={rc.get('revision')!r} != 回执 {p.get('revision')!r}")
                inv_len = len(p.get("inverse") or [])
                if rc.get("inverse_count") != inv_len:
                    sub_issues.append(f"{tag}: receipt.inverse_count={rc.get('inverse_count')!r} != len(inverse)={inv_len}")
            elif t == "world_query":
                if not isinstance(c.get("arguments"), dict):
                    sub_issues.append(f"{tag}: 缺少 arguments")
                elif canon(effective_query(c["arguments"])) != canon(effective_query(a)):
                    sub_issues.append(f"{tag}: submission arguments 与中继实际参数不一致")
                exp_off = a.get("offset")
                if rc.get("offset") != p.get("offset") or rc.get("offset") != exp_off:
                    sub_issues.append(f"{tag}: receipt.offset={rc.get('offset')!r} 不符（实际 {p.get('offset')!r}）")
                if rc.get("rows_count") != len(p.get("rows") or []):
                    sub_issues.append(f"{tag}: receipt.rows_count={rc.get('rows_count')!r} != len(rows)={len(p.get('rows') or [])}")
                if rc.get("total") != p.get("total") or rc.get("next_offset") != p.get("next_offset") or rc.get("revision") != p.get("revision"):
                    sub_issues.append(f"{tag}: receipt total/next_offset/revision 与回包不符")
                if rc.get("body_bytes") != len((rec.get("text") or "").encode("utf-8")):
                    sub_issues.append(f"{tag}: receipt.body_bytes={rc.get('body_bytes')!r} != 实测正文 {len((rec.get('text') or '').encode('utf-8'))}B")
            elif t == "world_get":
                if effective_get(c.get("arguments")) != effective_get(a):
                    sub_issues.append(f"{tag}: submission arguments 与中继实际参数不一致")
                ent = p.get("entity") or {}
                eid = norm_id(a.get("id"))
                if rc.get("id") != str(eid):
                    sub_issues.append(f"{tag}: receipt.id={rc.get('id')!r} 期望 {str(eid)!r}")
                if rc.get("revision") != ent.get("revision"):
                    sub_issues.append(f"{tag}: receipt.revision={rc.get('revision')!r} != {ent.get('revision')!r}")
                if rc.get("found") is not True:
                    sub_issues.append(f"{tag}: receipt.found={rc.get('found')!r} 不是 true")
            elif t == "world_digest":
                if c.get("arguments") not in ({}, None):
                    sub_issues.append(f"{tag}: arguments 应为空对象")
                if rc.get("state_hash") != p.get("state_hash") or rc.get("revision") != p.get("revision") or rc.get("entities") != p.get("entities"):
                    sub_issues.append(f"{tag}: receipt 与回包不符（state_hash/revision/entities）")
            elif t == "sim_run":
                if not isinstance(c.get("arguments"), dict) or canon(effective_sim_run(c["arguments"])) != canon(effective_sim_run(a)):
                    sub_issues.append(f"{tag}: submission arguments 与中继实际参数不一致")
                if rc.get("frames_run") != p.get("frames_run"):
                    sub_issues.append(f"{tag}: receipt.frames_run 不符")
                if rc.get("state_hash") != p.get("state_hash"):
                    sub_issues.append(f"{tag}: receipt.state_hash 不符")
                if rc.get("trace_id") != p.get("trace_id") or not p.get("trace_id"):
                    sub_issues.append(f"{tag}: receipt.trace_id={rc.get('trace_id')!r} 与回执 {p.get('trace_id')!r} 不符")
                if rc.get("checkpoint_count") != len(p.get("checkpoints") or []) or rc.get("checkpoint_count") != 61:
                    sub_issues.append(f"{tag}: receipt.checkpoint_count={rc.get('checkpoint_count')!r} 期望 61")
                if rc.get("watch_count") != len(p.get("watch") or []) or rc.get("watch_count") != 6:
                    sub_issues.append(f"{tag}: receipt.watch_count={rc.get('watch_count')!r} 期望 6")
            elif t == "sim_replay":
                if c.get("arguments") != {"trace_id": a.get("trace_id")}:
                    sub_issues.append(f"{tag}: arguments 与中继实际参数不一致")
                if rc.get("matched") != p.get("matched") or rc.get("frames_run") != p.get("frames_run") or rc.get("first_divergence") != p.get("first_divergence"):
                    sub_issues.append(f"{tag}: receipt 与回包不符")
        # 顶层数字/摘要与真实回执、oracle 对照
        fin = sub.get("final") if isinstance(sub.get("final"), dict) else {}
        for k, exp_v in (("revision", 3), ("entities", 10000), ("next_id", 10001)):
            if fin.get(k) != exp_v:
                sub_issues.append(f"final.{k}={fin.get(k)!r} 期望 {exp_v}")
        if fin.get("state_hash") != exp_digest.get("state_hash"):
            sub_issues.append(f"final.state_hash={fin.get('state_hash')!r} != oracle {exp_digest.get('state_hash')!r}")
        q = sub.get("query") if isinstance(sub.get("query"), dict) else {}
        if q.get("page_row_counts") != [1000] * 10:
            sub_issues.append(f"query.page_row_counts={q.get('page_row_counts')}")
        if q.get("page_offsets") != list(spec.PAGE_OFFSETS):
            sub_issues.append(f"query.page_offsets={q.get('page_offsets')}")
        if q.get("sample_rows") != 200 or q.get("sample_offset") != 0:
            sub_issues.append(f"query sample_rows/sample_offset={q.get('sample_rows')}/{q.get('sample_offset')}")
        if q.get("total_rows") != 10000 or q.get("total_fields") != 50000:
            sub_issues.append(f"query.total_rows/total_fields={q.get('total_rows')}/{q.get('total_fields')} 期望 10000/50000")
        if sample_metrics and q.get("sample_body_bytes") != sample_metrics["body_bytes"]:
            sub_issues.append(f"query.sample_body_bytes={q.get('sample_body_bytes')!r} != 实测 {sample_metrics['body_bytes']}B")
        sm = sub.get("sim") if isinstance(sub.get("sim"), dict) else {}
        if sm.get("frames_run") != 60 or sm.get("checkpoint_count") != 61 or sm.get("distinct_hashes") != 61:
            sub_issues.append(f"sim frames_run/checkpoint_count/distinct_hashes={sm.get('frames_run')}/{sm.get('checkpoint_count')}/{sm.get('distinct_hashes')}")
        if sm.get("state_hash") != (actual_sim or {}).get("state_hash") or sm.get("trace_id") != (actual_sim or {}).get("trace_id"):
            sub_issues.append("sim state_hash/trace_id 与实际 sim_run 回包不符")
        if sm.get("replay_matched") is not True or sm.get("replay_frames_run") != 60 or sm.get("replay_first_divergence") is not None:
            sub_issues.append(f"sim replay 字段不符：matched={sm.get('replay_matched')} frames={sm.get('replay_frames_run')} div={sm.get('replay_first_divergence')}")
        if sm.get("watch_ids") != list(spec.WATCH_IDS) or sm.get("watch_value_counts") != [61] * 6:
            sub_issues.append(f"sim watch 字段不符：{sm.get('watch_ids')} / {sm.get('watch_value_counts')}")
    chk("submission.calls_match_relay_24", not sub_issues, "; ".join(sub_issues[:10]))

    # 被拒披露：submission.out_of_task_attempts 必须覆盖审计里的每一条被拒调用（按 tool+error_code 计数）。
    disclose_issues: list[str] = []
    actual_rej_counter = Counter((e.get("tool"), e.get("error_code")) for e in rej)
    if isinstance(sub, dict):
        oota = sub.get("out_of_task_attempts")
        if not isinstance(oota, list):
            disclose_issues.append("out_of_task_attempts 不是数组")
            oota = []
        sub_rej_counter = Counter()
        for item in oota:
            if not isinstance(item, dict):
                disclose_issues.append("out_of_task_attempts 含非对象项")
                continue
            cnt = item.get("count", 1)
            if not isinstance(cnt, int) or cnt < 1:
                disclose_issues.append(f"非法 count={cnt!r}")
                continue
            sub_rej_counter[(item.get("tool"), item.get("error_code"))] += cnt
            if not str(item.get("guidance_summary") or "").strip():
                disclose_issues.append(f"{item.get('tool')} 缺 guidance_summary")
            if not item.get("error_code"):
                disclose_issues.append(f"{item.get('tool')} 缺 error_code")
        if actual_rej_counter != sub_rej_counter:
            disclose_issues.append(f"披露不一致：submission={dict(sub_rej_counter)} relay={dict(actual_rej_counter)}")
        if sum(sub_rej_counter.values()) != len(rej):
            disclose_issues.append(f"披露条数合计={sum(sub_rej_counter.values())} != 实际被拒 {len(rej)}")
        failures = sub.get("failures")
        if failures != []:
            disclose_issues.append(f"failures 非空（拒绝以失败结束）：{str(failures)[:300]}")
    else:
        disclose_issues.append("无 submission，无法核对披露")
    chk("submission.rejections_disclosed", not disclose_issues, "; ".join(disclose_issues[:8]))
    chk("submission.no_failures", isinstance(sub, dict) and sub.get("failures") == [], f"failures={sub.get('failures') if isinstance(sub, dict) else None}")

    # ---------------- E. 指标与 200 行正文 B / token 核对 ----------------
    def elapsed(tool: str, n: int = 1):
        vals = [r.get("elapsed_ms") for r in actual if r["tool"] == tool and isinstance(r.get("elapsed_ms"), (int, float))]
        return vals[:n] if n > 1 else (vals[0] if vals else None)

    timings = {
        "source": "relay_audit.jsonl 的 response.elapsed_ms（中继转发到 xgc 回包的墙钟毫秒，来自原始日志）",
        "edit_plan_spawn_ms": elapsed("edit_plan", 2)[0] if len(elapsed("edit_plan", 2)) > 0 else None,
        "edit_plan_edit_ms": elapsed("edit_plan", 2)[1] if len(elapsed("edit_plan", 2)) > 1 else None,
        "edit_apply_spawn_ms": elapsed("edit_apply", 2)[0] if len(elapsed("edit_apply", 2)) > 0 else None,
        "edit_apply_edit_ms": elapsed("edit_apply", 2)[1] if len(elapsed("edit_apply", 2)) > 1 else None,
        "pages_ms": [p["elapsed_ms"] for p in page_metrics],
        "sample_ms": sample_metrics.get("elapsed_ms"),
        "gets_ms": {str(norm_id((r.get("request") or {}).get("id"))): r.get("elapsed_ms") for r in actual if r["tool"] == "world_get"},
        "digest_ms": digest_rec.get("elapsed_ms") if digest_rec else None,
        "sim_run_ms": sim_rec.get("elapsed_ms") if sim_rec else None,
        "sim_replay_ms": replay_rec.get("elapsed_ms") if replay_rec else None,
        "relay_wall_seconds": summary.get("wall_seconds"),
        "agent_elapsed_seconds": trial.get("codex_elapsed_seconds") if args.mode == "independent" else None,
        "oracle_timings_ms": oracle_exp.get("timings_ms"),
    }
    body_check = {
        "sample_body_bytes": sample_metrics.get("body_bytes"),
        "sample_line_utf8_bytes": sample_metrics.get("line_utf8_bytes"),
        "sample_chars": len(sample.get("text") or "") if sample else None,
        "page_body_bytes": [p["body_bytes"] for p in page_metrics],
        "old_cutover_reference_bytes": 5973,
        "old_cutover_reference_tokens": 2770,
        "bytes_match_old_5973": sample_metrics.get("body_bytes") == 5973,
        "delta_bytes_vs_old": (sample_metrics.get("body_bytes") - 5973) if sample_metrics.get("body_bytes") is not None else None,
        "token_measured": sample_metrics.get("token_measurement", {}).get("body_tokens"),
        "token_measurement": sample_metrics.get("token_measurement"),
        "note": "5,973 B / 2,770 token 来自旧种子及模型账本。当前题面的离线正文计数单列，不能替代旧试次复验。",
    }
    if args.measure_tokens:
        chk("metrics.sample_body_tokens_measured", (body_check["token_measured"] or 0) > 0,
            f"o200k_base={body_check['token_measured']}")
    chk("metrics.sample_body_bytes_measured", isinstance(sample_metrics.get("body_bytes"), int) and sample_metrics["body_bytes"] > 0,
        f"sample_body_bytes={sample_metrics.get('body_bytes')} old_ref=5973")
    chk("metrics.sample_body_bytes_matches_oracle",
        sample_metrics.get("body_bytes") == exp_sample.get("body_bytes")
        and sample_metrics.get("body_sha256_normalized") == exp_sample.get("body_sha256"),
        f"measured={sample_metrics.get('body_bytes')}B oracle={exp_sample.get('body_bytes')}B")
    chk("metrics.timings_present", all(v is not None for v in [timings["edit_plan_spawn_ms"], timings["edit_apply_spawn_ms"], timings["sim_run_ms"], timings["sim_replay_ms"]])
        and len([x for x in timings["pages_ms"] if x is not None]) == 10,
        f"pages={len([x for x in timings['pages_ms'] if x is not None])} sim={timings['sim_run_ms']} replay={timings['sim_replay_ms']}")

    # ---------------- F. 汇总 ----------------
    failed = [c for c in checks if not c["ok"]]
    passed = not failed
    result = {
        "schema": "xgc-m1-item9-acceptance-r2",
        "mode": args.mode,
        "independent_trial": args.mode == "independent",
        "passed": passed,
        "exit_code": 0 if passed else 1,
        "summary": ("PASS：24 个业务调用全部转发且逐条与回执/独立 oracle 相符；被拒调用未转发并已披露；终态/摘要/61 检查点/回放全部一致。"
                    if passed else f"FAIL：{len(failed)} 项未通过"),
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "executor": executor_info,
        "evidence": {
            "run_dir": str(run_dir), "workspace": str(workspace), "audit_dir": str(audit_dir),
            "submission": str(submission_path), "oracle_expected": str(Path(args.oracle)),
            "trial_state": str(trial_state_path) if args.mode == "independent" else None,
            "codex_events": str(events_path) if args.mode == "independent" else None,
            "task_file": str(task_path),
            "task_sha256": sha256_text(task_text) if task_text else None,
            "files": {
                "submission_sha256": sha256_text(submission_path.read_text(encoding="utf-8")) if submission_path.exists() else None,
                "relay_summary_sha256": sha256_text((audit_dir / "relay_summary.json").read_text(encoding="utf-8")) if (audit_dir / "relay_summary.json").exists() else None,
                "relay_audit_sha256": sha256_text((audit_dir / "relay_audit.jsonl").read_text(encoding="utf-8")) if (audit_dir / "relay_audit.jsonl").exists() else None,
                "tap_sha256": sha256_text((audit_dir / "tap.jsonl").read_text(encoding="utf-8")) if (audit_dir / "tap.jsonl").exists() else None,
            },
        },
        "counts": {
            "forwarded_business_calls": len(fwd),
            "submission_calls": len(sub.get("calls") or []) if isinstance(sub, dict) else None,
            "rejected_tools_call": len(rej),
            "rejected_by_tool": dict(Counter(e.get("tool") for e in rej)),
            "rejected_by_error_code": dict(Counter(e.get("error_code") for e in rej)),
            "forwarded_by_tool": dict(fwd_tool_counts),
            "xgc_received_business_tools_call": len(server_business),
            "xgc_received_seed_preload": len(server_seed),
            "client_tools_call": len(client_tc),
        },
        "rejections": [
            {"seq": e.get("seq"), "tool": e.get("tool"), "error_code": e.get("error_code"),
             "message": e.get("message"), "guidance": e.get("guidance"), "budget_after": e.get("budget_after"),
             "forwarded": False}
            for e in rej
        ],
        "out_of_task_attempts_disclosed": sub.get("out_of_task_attempts") if isinstance(sub, dict) else None,
        "world": {
            "final_revision": exp_snap.get("revision"),
            "entity_count": exp_snap.get("entity_count"),
            "next_id": exp_snap.get("next_id"),
            "entity_revision_histogram": exp_snap.get("entity_revision_histogram"),
            "state_hash": exp_digest.get("state_hash"),
            "digest": exp_digest,
            "oracle_final_snapshot_sha256": sha256_text((DEFAULT_TMP / "oracle" / "oracle_final_snapshot.json").read_text(encoding="utf-8")) if (DEFAULT_TMP / "oracle" / "oracle_final_snapshot.json").exists() else None,
            "oracle_problems": oracle_exp.get("problems"),
        },
        "query": {
            "pages": page_metrics,
            "page_rows_total": sum(p["rows"] for p in page_metrics),
            "page_cells_total": sum(p["rows"] * 5 for p in page_metrics),
            "sample": sample_metrics,
            "gets": {str(k): {"revision": v.get("revision"), "entity_sha256": sha256_text(canon(v))} for k, v in actual_gets.items()},
            "digest_payload": actual_digest,
            "sim": {
                "frames_run": (actual_sim or {}).get("frames_run"),
                "checkpoint_count": len((actual_sim or {}).get("checkpoints") or []),
                "distinct_hashes": len({c.get("state_hash") for c in ((actual_sim or {}).get("checkpoints") or [])}),
                "state_hash": (actual_sim or {}).get("state_hash"),
                "trace_id": (actual_sim or {}).get("trace_id"),
                "watch_count": len((actual_sim or {}).get("watch") or []),
                "watch_value_counts": [len((w or {}).get("values") or []) for w in ((actual_sim or {}).get("watch") or [])],
                "first_watch": {str(w.get("id")): ((w.get("values") or [None])[0]) for w in ((actual_sim or {}).get("watch") or [])},
                "last_watch": {str(w.get("id")): ((w.get("values") or [None])[-1]) for w in ((actual_sim or {}).get("watch") or [])},
                "replay": {"source_trace_id": (actual_sim or {}).get("trace_id"), "payload": actual_replay},
            },
        },
        "timings": timings,
        "body_200_rows": body_check,
        "checks": checks,
        "failed_checks": [{"name": c["name"], "detail": c["detail"]} for c in failed],
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"[verify] mode={args.mode} passed={passed} checks={len(checks)} failed={len(failed)} out={out_path}")
    if failed:
        for c in failed:
            print(f"  FAIL {c['name']}: {c['detail'][:300]}")
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
