#!/usr/bin/env python3
"""M1 第 9 项验收中继：stdio 桥接 xgc MCP，只在题面范围内转发 24 个业务调用。

为什么要有中继（而不是直接连 xgc）：
  1. 旧两次失败都源于“多调用了一次”：提交/回执 25 条，而真实 MCP 业务调用只有 24 个；
     中继把“提交”和“真实转发”绑定在同一处，验收器才有唯一账本。
  2. 题面外的调用（world_snapshot / world_load / world_save / world_restore）若放行，
     既浪费预算又会改变“终态只由 24 个业务调用决定”的前提，所以必须在转发前拒绝。
  3. 拒绝时把“剩余预算 / 为什么错 / 下一步怎么做”回给执行者，让它能自我纠正；
     但绝不把完整调用序列表或其它题面泄露给执行者，也不代写 submission.json。

账本口径：
  - attempted：执行者通过 tools/call 发起的业务工具调用总数（含被拒）。
  - forwarded：真正写进 xgc stdin 的业务调用数；严格等于 24 才算通过。
  - rejected：被中继拒绝、未转发、不占 24 预算的调用数（每工具/总计都记）。
  - 每次 tools/call 都写 relay_audit.jsonl；每条线上原始报文都写 tap.jsonl。
  - 额外业务调用即使被拒并如实提交，也只是 rejected；提交里的 calls 必须与 forwarded 逐条一一对应。
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO_ROOT = HERE.parents[2]
sys.path.insert(0, str(REPO_ROOT / "xgc" / "acceptance" / "m1"))

import spec  # noqa: E402

FORBIDDEN_TOOLS = {
    "world_snapshot": "world_snapshot 是题面外调用：它返回 10,000 实体的完整快照，既不在 24 个业务调用里，也不能替代提交回执。",
    "world_load": "world_load 是题面外调用：中继只允许装载预登记种子，不接受任何额外装载；开局重载会重置世界并浪费预算。",
    "world_save": "world_save 是题面外调用：不要把世界落盘成额外文件，验收只看 24 个业务调用后的终态。",
    "world_restore": "world_restore 是题面外调用：恢复快照会改写终态，破坏“24 个业务调用 + 两次提交”的因果链。",
    "world_validate": "world_validate 不在 24 个业务调用清单内。",
    "world_stats": "world_stats 不在 24 个业务调用清单内。",
    "world_explain": "world_explain 不在 24 个业务调用清单内。",
    "engine_describe": "engine_describe 不在 24 个业务调用清单内。",
    "engine_diagnostics": "engine_diagnostics 不在 24 个业务调用清单内。",
    "engine_history": "engine_history 不在 24 个业务调用清单内。",
    "engine_replay": "engine_replay 不在 24 个业务调用清单内。",
    "edit_revert": "edit_revert 不在 24 个业务调用清单内。",
    "edit_undo": "edit_undo 不在 24 个业务调用清单内。",
    "edit_plan_prefab_instantiate": "edit_plan_prefab_instantiate 不在 24 个业务调用清单内。",
    "edit_plan_prefab_field_revert": "edit_plan_prefab_field_revert 不在 24 个业务调用清单内。",
    "script_check": "script_check 不在 24 个业务调用清单内。",
}


def now_ts() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%S%z")


def sha256_text(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def norm_entity_id(value) -> int | None:
    """实体 ID 统一成 int：引擎在 edit_plan 里接受 int 或十进制字符串，校验时按值比较。"""
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    if isinstance(value, str) and value.isdigit():
        return int(value)
    return None


def close_num(a, b, eps: float = 1e-6) -> bool:
    return isinstance(a, (int, float)) and not isinstance(a, bool) and abs(float(a) - float(b)) <= eps


def close_vec(a, expected, tol: float = 1e-6) -> bool:
    return isinstance(a, list) and len(a) == len(expected) and all(close_num(x, y, tol) for x, y in zip(a, expected))


def value_of(field) -> tuple[str | None, object]:
    """解析字段的 tagged Value：{"kind":"vec3","value":[...]}。返回 (kind, value)。"""
    if not isinstance(field, dict):
        return None, None
    return field.get("kind"), field.get("value")


def fields_map(component: dict) -> dict[str, dict] | None:
    if not isinstance(component, dict):
        return None
    fields = component.get("fields")
    if not isinstance(fields, list):
        return None
    out: dict[str, dict] = {}
    for item in fields:
        if not isinstance(item, list) or len(item) != 2 or not isinstance(item[0], str):
            return None
        out[item[0]] = item[1]
    return out


def components_map(entity_data: dict) -> dict[int, dict[str, dict]] | None:
    comps = entity_data.get("components")
    if not isinstance(comps, list):
        return None
    out: dict[int, dict[str, dict]] = {}
    for c in comps:
        if not isinstance(c, dict) or not isinstance(c.get("component"), int) or isinstance(c.get("component"), bool):
            return None
        fm = fields_map(c)
        if fm is None:
            return None
        out[c["component"]] = fm
    return out


def validate_spawn_plan(commands) -> list[str]:
    """校验第 1 份 edit_plan：9000 个 Spawn(1001..10000)，初始 data 必须与题面一致。

    为什么在转发前校验：一次错计划会消耗 1/24 预算且可能把世界改坏；提前拒绝并给出可读原因，
    让执行者能在不浪费预算的前提下修正。校验只看“题面规格”，不涉及调用序列之外的秘密。
    """
    issues: list[str] = []
    if not isinstance(commands, list):
        return ["commands 必须是数组"]
    if len(commands) != 9000:
        issues.append(f"Spawn 计划必须恰好 9000 条命令，当前 {len(commands)} 条")
    seen: set[int] = set()
    for idx, cmd in enumerate(commands[:9000]):
        if not isinstance(cmd, dict) or set(cmd.keys()) != {"Spawn"}:
            issues.append(f"第 {idx + 1} 条不是纯 Spawn 命令")
            if len(issues) >= 8:
                break
            continue
        cmd_body = cmd.get("Spawn")
        data = cmd_body.get("data") if isinstance(cmd_body, dict) else None
        if not isinstance(data, dict):
            issues.append(f"第 {idx + 1} 条缺少 Spawn.data")
            if len(issues) >= 8:
                break
            continue
        raw_id = data.get("id")
        if not isinstance(raw_id, str) or not raw_id.isdigit():
            issues.append(f"第 {idx + 1} 条 Spawn.data.id 必须是十进制字符串（如 \"1001\"），实际 {raw_id!r}")
            if len(issues) >= 8:
                break
            continue
        eid = int(raw_id)
        if not (spec.SPAWN_IDS[0] <= eid <= spec.SPAWN_IDS[-1]):
            issues.append(f"第 {idx + 1} 条 Spawn id={eid} 不在 1001..10000")
        if eid in seen:
            issues.append(f"Spawn id={eid} 重复")
        seen.add(eid)
        cm = components_map(data)
        if cm is None:
            issues.append(f"实体 {eid} 的 components 结构非法")
        else:
            if set(cm.keys()) != {spec.COMP_TRANSFORM, spec.COMP_VELOCITY, spec.COMP_NAME}:
                issues.append(f"实体 {eid} 必须恰好包含 Transform/Velocity/Name 三个组件，实际 {sorted(cm)}")
            t = cm.get(spec.COMP_TRANSFORM, {})
            v = cm.get(spec.COMP_VELOCITY, {})
            n = cm.get(spec.COMP_NAME, {})
            extra_t = set(t) - {"position", "rotation", "scale"}
            extra_v = set(v) - {"linear"}
            extra_n = set(n) - {"value"}
            if extra_t or extra_v or extra_n:
                issues.append(f"实体 {eid} 含未知字段：transform={sorted(extra_t)} velocity={sorted(extra_v)} name={sorted(extra_n)}")
            kind, pos = value_of(t.get("position"))
            if kind != "vec3" or not close_vec(pos, spec.seed_position(eid)):
                issues.append(f"实体 {eid} position 应为 vec3 {spec.seed_position(eid)}，实际 {pos!r}")
            if "rotation" in t:
                kind_r, rot = value_of(t["rotation"])
                if kind_r != "quat" or not close_vec(rot, [0.0, 0.0, 0.0, 1.0]):
                    issues.append(f"实体 {eid} rotation 应省略或为单位四元数 [0,0,0,1]")
            if "scale" in t:
                kind_s, sc = value_of(t["scale"])
                if kind_s != "vec3" or not close_vec(sc, [1.0, 1.0, 1.0]):
                    issues.append(f"实体 {eid} scale 应省略或为 [1,1,1]")
            kind_v, lin = value_of(v.get("linear"))
            if kind_v != "vec3" or not close_vec(lin, spec.VELOCITY_LINEAR):
                issues.append(f"实体 {eid} velocity.linear 应为 vec3 {spec.VELOCITY_LINEAR}，实际 {lin!r}")
            kind_n, name = value_of(n.get("value"))
            if kind_n != "string" or name != spec.entity_name(eid):
                issues.append(f"实体 {eid} name 应为 {spec.entity_name(eid)!r}，实际 {name!r}")
        if len(issues) >= 8:
            break
    missing = set(spec.SPAWN_IDS) - seen
    if missing and len(issues) < 8:
        issues.append(f"缺少 Spawn 实体 {len(missing)} 个（例如 {min(missing)}）")
    extra = seen - set(spec.SPAWN_IDS)
    if extra and len(issues) < 8:
        issues.append(f"多出 Spawn 实体 {len(extra)} 个（例如 {min(extra)}）")
    return issues


def validate_edit_plan(commands) -> list[str]:
    """校验第 2 份 edit_plan：ID 1..100 的 Transform.position 改为 [i+0.5, 0.5, -(i+0.5)]。"""
    issues: list[str] = []
    if not isinstance(commands, list):
        return ["commands 必须是数组"]
    if len(commands) != 100:
        issues.append(f"字段编辑计划必须恰好 100 条 SetField，当前 {len(commands)} 条")
    seen: set[int] = set()
    for idx, cmd in enumerate(commands[:100]):
        if not isinstance(cmd, dict) or set(cmd.keys()) != {"SetField"}:
            issues.append(f"第 {idx + 1} 条不是纯 SetField 命令")
            if len(issues) >= 8:
                break
            continue
        body = cmd["SetField"]
        if not isinstance(body, dict):
            issues.append(f"第 {idx + 1} 条 SetField 体非法")
            continue
        eid = norm_entity_id(body.get("entity"))
        if eid is None:
            issues.append(f"第 {idx + 1} 条 entity 非法：{body.get('entity')!r}")
        elif not (spec.EDIT_IDS[0] <= eid <= spec.EDIT_IDS[-1]):
            issues.append(f"第 {idx + 1} 条 entity={eid} 不在 1..100")
        elif eid in seen:
            issues.append(f"实体 {eid} 被重复编辑")
        else:
            seen.add(eid)
        if body.get("component") != spec.COMP_TRANSFORM:
            issues.append(f"第 {idx + 1} 条 component 必须为 {spec.COMP_TRANSFORM}（core.transform），实际 {body.get('component')!r}")
        if body.get("field") != "position":
            issues.append(f"第 {idx + 1} 条 field 必须为 position，实际 {body.get('field')!r}")
        kind, val = value_of(body.get("value"))
        if eid is None or kind != "vec3" or not close_vec(val, spec.edited_position(eid)):
            issues.append(f"第 {idx + 1} 条 position 应为 vec3 {spec.edited_position(eid) if eid else '?'}，实际 {val!r}")
        if len(issues) >= 8:
            break
    missing = set(spec.EDIT_IDS) - seen
    if missing and len(issues) < 8:
        issues.append(f"缺少编辑实体 {len(missing)} 个（例如 {min(missing)}）")
    return issues


def validate_query_args(args: dict, used_offsets: dict[int, str]) -> list[str]:
    """按题面校验列式查询参数；提前拒绝错参数，避免 11 次查询预算被无效调用耗掉。"""
    issues: list[str] = []
    allowed = {"offset", "limit", "select", "format", "include_defaults"}
    extra = set(args) - allowed
    if extra:
        issues.append(f"不接受的参数：{sorted(extra)}（只允许 {sorted(allowed)}；不要用 filter/cursor/columns）")
    if args.get("format") != "compact":
        issues.append("format 必须为 \"compact\"")
    if args.get("include_defaults") is not False:
        issues.append("include_defaults 必须为 false（200 行正文体积按“省略默认值”口径验收）")
    if args.get("select") != list(spec.QUERY_FIELDS):
        issues.append(f"select 必须为 {list(spec.QUERY_FIELDS)}（顺序固定）")
    if args.get("limit") not in (spec.PAGE_SIZE, spec.SAMPLE_LIMIT):
        issues.append(f"limit 只能是 {spec.PAGE_SIZE}（10 页）或 {spec.SAMPLE_LIMIT}（样本）")
    offset = args.get("offset")
    limit = args.get("limit")
    if not isinstance(offset, int) or isinstance(offset, bool):
        issues.append("offset 必须是整数")
        return issues
    if limit == spec.PAGE_SIZE:
        if offset not in spec.PAGE_OFFSETS:
            issues.append(f"1000 行页的 offset 必须是 {spec.PAGE_OFFSETS} 之一")
        elif offset in used_offsets:
            issues.append(f"offset={offset} 的 1000 行页已经查过；10 页 offset 不能重复")
    elif limit == spec.SAMPLE_LIMIT:
        if offset != 0:
            issues.append("200 行样本的 offset 必须为 0")
        elif "sample" in used_offsets.values():
            issues.append("200 行样本已经查过，不能重复")
    return issues


class Relay:
    def __init__(self, args: argparse.Namespace):
        self.args = args
        self.audit_dir = Path(args.audit_dir)
        self.audit_dir.mkdir(parents=True, exist_ok=True)
        self.instance_id = args.instance_id
        self.seed_path = str(Path(args.seed).resolve())
        self.xgc = str(args.xgc)
        self.workspace = str(Path(args.workspace).resolve()) if args.workspace else None
        self.tap_path = self.audit_dir / "tap.jsonl"
        self.audit_path = self.audit_dir / "relay_audit.jsonl"
        self.summary_path = self.audit_dir / "relay_summary.json"
        self.control_path = self.audit_dir / "relay_control.json"
        self.server_stderr_path = Path(args.server_log) if args.server_log else self.audit_dir / "relay_server_stderr.log"
        self.started_at = now_ts()
        self.t0 = time.time()
        self.lock = threading.RLock()
        self.tap_lock = threading.Lock()
        self.client_out_lock = threading.Lock()
        self.server_in_lock = threading.Lock()
        self.proc: subprocess.Popen | None = None
        self.seq = 0
        self.pending: dict[int, dict] = {}
        self.audit_seq = 0
        self.counts = {
            "client_tools_call": 0,
            "forwarded_tools_call": 0,
            "forwarded_business_calls": 0,
            "rejected_tools_call": 0,
            "rejected_forbidden": 0,
            "rejected_quota": 0,
            "rejected_stage": 0,
            "rejected_invalid_arguments": 0,
            "rejected_plan_mismatch": 0,
            "rejected_budget_exhausted": 0,
            "rejected_unknown_tool": 0,
        }
        self.forwarded_by_tool = {t: 0 for t in spec.TOOL_QUOTAS}
        self.attempted_by_tool = {t: 0 for t in spec.TOOL_QUOTAS}
        self.rejected_by_tool: dict[str, int] = {}
        self.business_errors: list[dict] = []
        self.plan_stage = {
            "plans": 0,
            "plan1_forwarded": False,
            "plan2_forwarded": False,
            "spawn_applied": 0,
            "edit_applied": 0,
            "pending_plan": None,
            "current_revision": spec.SEED_REVISION,
            "sim_trace_id": None,
            "sim_forwarded": False,
        }
        self.used_query_offsets: dict[int, str] = {}
        self.used_get_ids: set[int] = set()
        self.forwarded_audit: list[dict] = []
        self.rejected_audit: list[dict] = []
        self.lifecycle: list[dict] = []
        self.unexpected: list[dict] = []
        self.finalized = False
        self.server_stdin_closed = False
        self.seed_loaded = False
        self.seed_preload: dict | None = None
        self.initialize_count = 0
        self.tap_fh = None
        self.audit_fh = None

    # ---------- 日志 ----------
    def _open_logs(self):
        self.tap_fh = open(self.tap_path, "a", encoding="utf-8", newline="\n")
        self.audit_fh = open(self.audit_path, "a", encoding="utf-8", newline="\n")

    def tap(self, direction: str, raw: str, *, request_id=None, relay_request_id=None, note: str | None = None):
        """逐条记录线上原始报文。raw 不含行尾换行；utf8_bytes 为原始行（不含换行）字节数。"""
        entry = {
            "ts_ns": time.time_ns(),
            "mono_ns": time.monotonic_ns(),
            "relay_instance": self.instance_id,
            "dir": direction,
            "raw": raw,
            "raw_utf8_bytes": len(raw.encode("utf-8")),
        }
        if request_id is not None:
            entry["request_id"] = request_id
        if relay_request_id is not None:
            entry["relay_request_id"] = relay_request_id
        if note:
            entry["note"] = note
        with self.tap_lock:
            self.tap_fh.write(json.dumps(entry, ensure_ascii=False) + "\n")
            self.tap_fh.flush()

    def audit(self, entry: dict):
        with self.lock:
            self.audit_seq += 1
            entry = {"seq": self.audit_seq, "ts": now_ts(), "mono_ns": time.monotonic_ns(), **entry}
            if entry.get("decision") == "forwarded":
                self.forwarded_audit.append(entry)
            elif entry.get("decision") == "rejected":
                self.rejected_audit.append(entry)
            self.audit_fh.write(json.dumps(entry, ensure_ascii=False) + "\n")
            self.audit_fh.flush()
            return entry

    # ---------- 与客户端/xgc 的原始行 I/O ----------
    def write_client(self, raw: str):
        data = (raw + "\n").encode("utf-8")
        with self.client_out_lock:
            sys.stdout.buffer.write(data)
            sys.stdout.buffer.flush()

    def write_server(self, raw: str) -> bool:
        with self.server_in_lock:
            if self.proc is None or self.proc.stdin is None or self.server_stdin_closed:
                return False
            try:
                self.proc.stdin.write((raw + "\n").encode("utf-8"))
                self.proc.stdin.flush()
                return True
            except Exception as exc:  # xgc 提前退出
                self.unexpected.append({"where": "write_server", "error": repr(exc)})
                return False

    def _reject_response(self, client_id, error_code: str, message: str, data: dict) -> str:
        resp = {
            "jsonrpc": "2.0",
            "id": client_id,
            "error": {"code": -32000, "message": f"{error_code}: {message}", "data": {"error_code": error_code, **data}},
        }
        return json.dumps(resp, ensure_ascii=False, separators=(",", ":"))

    def _budget_view(self) -> dict:
        forwarded = self.counts["forwarded_business_calls"]
        remaining = max(0, spec.BUSINESS_CALL_BUDGET - forwarded)
        return {
            "business_budget": spec.BUSINESS_CALL_BUDGET,
            "forwarded_business_calls": forwarded,
            "remaining_business_calls": remaining,
            "attempted_business_calls": sum(self.attempted_by_tool.values()),
            "rejected_business_attempts": self.counts["rejected_tools_call"],
            "per_tool_quota": dict(spec.TOOL_QUOTAS),
            "per_tool_forwarded": dict(self.forwarded_by_tool),
            "per_tool_remaining": {t: spec.TOOL_QUOTAS[t] - self.forwarded_by_tool[t] for t in spec.TOOL_QUOTAS},
            "guidance": "被拒调用未转发、不计入 24 次；修正后可在剩余预算内继续。",
        }

    def _reject(self, client_id, tool: str | None, error_code: str, message: str, guidance: str, extra: dict | None = None):
        """拒绝一次 tools/call：不写 xgc stdin，直接给执行者结构化错误回执，并记入审计。"""
        with self.lock:
            self.counts["rejected_tools_call"] += 1
            if tool:
                self.rejected_by_tool[tool] = self.rejected_by_tool.get(tool, 0) + 1
            if error_code == "OUT_OF_TASK_CALL":
                self.counts["rejected_forbidden"] += 1
            elif error_code == "QUOTA_EXCEEDED":
                self.counts["rejected_quota"] += 1
            elif error_code == "STAGE_VIOLATION":
                self.counts["rejected_stage"] += 1
            elif error_code == "PLAN_MISMATCH":
                self.counts["rejected_plan_mismatch"] += 1
            elif error_code == "BUDGET_EXHAUSTED":
                self.counts["rejected_budget_exhausted"] += 1
            elif error_code == "UNKNOWN_TOOL":
                self.counts["rejected_unknown_tool"] += 1
            else:
                self.counts["rejected_invalid_arguments"] += 1
            budget = self._budget_view()
        data = {
            "tool": tool,
            "error_code": error_code,
            "guidance": guidance,
            "forwarded": False,
            "counts_toward_24": False,
            "budget": budget,
        }
        if extra:
            data.update(extra)
        resp_raw = self._reject_response(client_id, error_code, f"{message} {guidance}", data)
        self.tap("relay_to_client", resp_raw, request_id=client_id, note=f"rejected:{error_code}")
        self.audit(
            {
                "kind": "tools_call",
                "decision": "rejected",
                "tool": tool,
                "error_code": error_code,
                "message": message,
                "guidance": guidance,
                "extra": extra or {},
                "client_request_id": client_id,
                "response": json.loads(resp_raw),
                "budget_after": budget,
            }
        )
        self.write_client(resp_raw)

    # ---------- 业务参数校验与阶段约束 ----------
    def _check_tools_call(self, tool: str, args: dict) -> tuple[str | None, str, str, dict]:
        """返回 (error_code, message, guidance, extra)；error_code=None 表示允许转发。"""
        if tool in FORBIDDEN_TOOLS:
            name = tool
            return (
                "OUT_OF_TASK_CALL",
                f"{name} 被拒绝。{FORBIDDEN_TOOLS[name]}",
                f"本题只允许 {spec.BUSINESS_CALL_BUDGET} 个业务调用：10 页×1000 行+200 行样本列式查询、6 个 world_get、1 次 world_digest、2 次 edit_plan、2 次 edit_apply、1 次 sim_run、1 次 sim_replay。"
                "额外快照/重载不计入 24 次且会浪费预算；请直接用随后的业务查询/回执作为证据，不要发 world_snapshot/world_load。",
                {"forbidden_tool": name},
            )
        if tool not in spec.TOOL_QUOTAS:
            return (
                "UNKNOWN_TOOL",
                f"未知工具 {tool!r}。",
                f"本题只允许这些工具：{', '.join(spec.TOOL_QUOTAS)}。",
                {},
            )
        with self.lock:
            attempted = self.attempted_by_tool[tool]
            forwarded = self.forwarded_by_tool[tool]
            total_forwarded = self.counts["forwarded_business_calls"]
            if total_forwarded >= spec.BUSINESS_CALL_BUDGET:
                return (
                    "BUDGET_EXHAUSTED",
                    f"24 个业务调用已经全部用完（{total_forwarded}/24），{tool} 不能再调用。",
                    "请立刻停止调用 MCP 工具，确认 out/submission.json 已写出 24 条 calls 后结束；任何额外调用都会被拒绝且不会转发。",
                    {"quota": spec.TOOL_QUOTAS[tool], "used": forwarded},
                )
            if forwarded >= spec.TOOL_QUOTAS[tool]:
                return (
                    "QUOTA_EXCEEDED",
                    f"{tool} 的配额是 {spec.TOOL_QUOTAS[tool]} 次，已转发 {forwarded} 次，本次未转发。",
                    f"不要重复或追加 {tool}；按题面检查还缺哪类业务调用（当前剩余总预算 {spec.BUSINESS_CALL_BUDGET - total_forwarded} 次）。",
                    {"quota": spec.TOOL_QUOTAS[tool], "used": forwarded},
                )
            stage = self.plan_stage
            # 按工具做阶段与参数校验
            if tool == "edit_plan":
                if not isinstance(args, dict) or set(args.keys()) != {"commands"}:
                    return ("INVALID_ARGUMENTS", f"edit_plan 只接受 commands 参数，实际键 {sorted(args) if isinstance(args, dict) else type(args)}", "只传 {\"commands\":[...]}，不要传 base_revision 等额外键。", {})
                commands = args.get("commands")
                if stage["plans"] == 0:
                    issues = validate_spawn_plan(commands)
                    if issues:
                        return ("PLAN_MISMATCH", "第 1 份 edit_plan 不符合题面：9000 个新实体（ID 1001..10000）的 Spawn 计划。" + "；".join(issues[:6]), "按题面逐实体修正位置/速度/名称/组件后重发；本次未转发，不占 24 次预算。", {"issues": issues})
                elif stage["plans"] == 1:
                    if stage["spawn_applied"] == 0:
                        return ("STAGE_VIOLATION", "第 1 份 Spawn 计划尚未 apply，不能提交第 2 份字段编辑计划。", "先对第 1 份 plan 调一次 edit_apply；再提交 100 条 SetField 的第 2 份计划。", {})
                    issues = validate_edit_plan(commands)
                    if issues:
                        return ("PLAN_MISMATCH", "第 2 份 edit_plan 不符合题面：ID 1..100 的 Transform.position 偏移（x+0.5, y=0.5, z-0.5）。" + "；".join(issues[:6]), "按题面修正 100 条 SetField 后重发；本次未转发，不占 24 次预算。", {"issues": issues})
                else:
                    return ("STAGE_VIOLATION", "本题只允许 2 份 edit_plan（先 9000 Spawn，再 100 SetField）。", "检查是否多发了计划；已转发的计划不能撤回。", {})
            elif tool == "edit_apply":
                if not isinstance(args, dict):
                    return ("INVALID_ARGUMENTS", "edit_apply 参数必须是对象。", "传 {\"plan_id\": <上一条 edit_plan 返回的 plan_id>}。", {})
                extra_keys = set(args) - {"plan_id", "base_revision", "idempotency_key"}
                if extra_keys:
                    return ("INVALID_ARGUMENTS", f"edit_apply 不接受参数 {sorted(extra_keys)}。", "只传 plan_id（base_revision/idempotency_key 可省略，建议省略）。", {})
                pending = stage["pending_plan"]
                if pending is None:
                    return ("STAGE_VIOLATION", "没有待 apply 的 edit_plan。", "edit_apply 必须紧跟对应的 edit_plan，并传入该 plan 返回的 plan_id；不能重复 apply 同一计划。", {})
                if args.get("plan_id") != pending["plan_id"]:
                    return ("INVALID_ARGUMENTS", f"plan_id={args.get('plan_id')!r} 与当前待提交计划 {pending['plan_id']!r} 不符。", "从紧邻的上一条 edit_plan 回执里取 plan_id 原样传入；本次未转发。", {"expected_plan_id": pending["plan_id"]})
                if "base_revision" in args and args["base_revision"] is not None and args["base_revision"] != stage["current_revision"]:
                    return ("INVALID_ARGUMENTS", f"base_revision={args['base_revision']!r} 与当前 revision={stage['current_revision']} 不符。", "省略 base_revision（推荐），或传当前 revision；本次未转发。", {})
            elif tool == "world_query":
                if not isinstance(args, dict):
                    return ("INVALID_ARGUMENTS", "world_query 参数必须是对象。", "传 offset/limit/select/format/include_defaults；先完成两次 apply。", {})
                if stage["spawn_applied"] < 1 or stage["edit_applied"] < 1:
                    return ("STAGE_VIOLATION", "终态尚未形成：必须先完成 9000 Spawn 与 100 字段编辑两笔 apply，再做列式查询。", "先调两次 edit_plan + 两次 edit_apply；查询/读取都应在终态（revision 3）上进行。", {})
                issues = validate_query_args(args, self.used_query_offsets)
                if issues:
                    return ("INVALID_ARGUMENTS", "列式查询参数不符合题面：" + "；".join(issues[:6]), "10 页：offset=0,1000,...,9000 各一次、limit=1000；样本：offset=0、limit=200 一次；format=compact、include_defaults=false、select 顺序固定。本次未转发。", {"issues": issues})
            elif tool == "world_get":
                if stage["spawn_applied"] < 1 or stage["edit_applied"] < 1:
                    return ("STAGE_VIOLATION", "终态尚未形成：必须先完成两笔 apply，再做 world_get。", "先完成 Spawn + SetField 两笔 apply，再读取 6 个实体。", {})
                if not isinstance(args, dict) or set(args.keys()) != {"id"}:
                    return ("INVALID_ARGUMENTS", "world_get 只接受 id 参数。", "传 {\"id\": <实体 ID>}；不要加其它键。", {})
                eid = norm_entity_id(args.get("id"))
                if eid not in spec.WATCH_IDS:
                    return ("INVALID_ARGUMENTS", f"world_get id={args.get('id')!r} 不在题面要求的 6 个实体 {list(spec.WATCH_IDS)} 内。", "只读取题面指定的 6 个实体各一次；本次未转发。", {"expected_ids": list(spec.WATCH_IDS)})
                if eid in self.used_get_ids:
                    return ("INVALID_ARGUMENTS", f"world_get {eid} 已读过；6 个实体各一次。", "检查还缺哪个实体；本次未转发。", {"expected_ids": list(spec.WATCH_IDS)})
            elif tool == "world_digest":
                if stage["spawn_applied"] < 1 or stage["edit_applied"] < 1:
                    return ("STAGE_VIOLATION", "终态尚未形成：必须先完成两笔 apply，再做 world_digest。", "先完成 Spawn + SetField 两笔 apply，再取一次摘要。", {})
                if args not in ({}, None):
                    return ("INVALID_ARGUMENTS", "world_digest 不接收参数。", "传空对象 {}；本次未转发。", {})
            elif tool == "sim_run":
                if stage["spawn_applied"] < 1 or stage["edit_applied"] < 1:
                    return ("STAGE_VIOLATION", "终态尚未形成：必须先完成两笔 apply，再做 60 帧预览。", "先完成 Spawn + SetField 两笔 apply，再跑预览。", {})
                if not isinstance(args, dict):
                    return ("INVALID_ARGUMENTS", "sim_run 参数必须是对象。", "传 frames=60、watch 6 个 ID、record=true；不要传 project/dt。", {})
                extra_keys = set(args) - {"frames", "watch", "record"}
                if extra_keys:
                    return ("INVALID_ARGUMENTS", f"sim_run 不接受参数 {sorted(extra_keys)}。", "只传 frames=60, watch=[...], record=true；不要传 dt/project。", {})
                if args.get("frames") != spec.PREVIEW_FRAMES or args.get("record") is not True:
                    return ("INVALID_ARGUMENTS", "预览必须 frames=60 且 record=true。", "没有 record=true 就没有 trace_id，无法 sim_replay；本次未转发。", {})
                watch = args.get("watch")
                if not isinstance(watch, list) or len(watch) != len(spec.WATCH_IDS):
                    return ("INVALID_ARGUMENTS", f"watch 必须恰好 {len(spec.WATCH_IDS)} 项。", f"watch 顺序固定为 {list(spec.WATCH_IDS)}，每项 {{id, path:\"{spec.WATCH_PATH}\"}}。", {})
                ids = []
                for item in watch:
                    if not isinstance(item, dict) or set(item.keys()) != {"id", "path"}:
                        return ("INVALID_ARGUMENTS", "watch 每项只接受 id 与 path。", f"每项 {{\"id\": <ID>, \"path\": \"{spec.WATCH_PATH}\"}}。", {})
                    ids.append(norm_entity_id(item.get("id")))
                    if item.get("path") != spec.WATCH_PATH:
                        return ("INVALID_ARGUMENTS", f"watch path 必须为 {spec.WATCH_PATH}，实际 {item.get('path')!r}。", "6 个实体都观察位置 core.transform:position。", {})
                if ids != list(spec.WATCH_IDS):
                    return ("INVALID_ARGUMENTS", f"watch 的 ID 顺序/集合不符：{ids}，应为 {list(spec.WATCH_IDS)}。", "按题面给定的 6 个 ID 顺序传 watch；本次未转发。", {"expected_ids": list(spec.WATCH_IDS)})
            elif tool == "sim_replay":
                if not stage["sim_forwarded"] or not stage["sim_trace_id"]:
                    return ("STAGE_VIOLATION", "还没有成功的 sim_run(record=true) 回执，不能回放。", "先完成一次 60 帧 sim_run 并记下回执里的 trace_id，再用它调 sim_replay。", {})
                if not isinstance(args, dict) or set(args.keys()) != {"trace_id"}:
                    return ("INVALID_ARGUMENTS", "sim_replay 只接受 trace_id 参数。", f"传回执里的 trace_id（例如 \"{stage['sim_trace_id']}\"）；本次未转发。", {})
                if args.get("trace_id") != stage["sim_trace_id"]:
                    return ("INVALID_ARGUMENTS", f"trace_id={args.get('trace_id')!r} 不是最近一次 sim_run 的 trace_id。", f"使用最近一次 sim_run 回执中的 trace_id（当前可用值见回执）；本次未转发。", {})
        return None, "", "", {}

    # ---------- 初始化与预登记种子装载 ----------
    def _send_internal_and_wait(self, msg: dict, timeout: float = 60.0) -> dict | None:
        """客户端线程同步等待一次内部请求（initialize / 种子预载）的响应。

        为什么同步：种子必须在执行者看到 initialize 成功之前就装好，否则执行者会以为世界是空的，
        或者被迫自己调 world_load（题面外调用，必须拒绝）。客户端循环是串行的，阻塞这里不会丢消息；
        server 线程仍持续读 xgc  stdout 并把内部响应交给 event。
        """
        relay_id = msg["id"]
        event = threading.Event()
        pending = {"relay_id": relay_id, "client_id": None, "kind": "internal", "internal": True, "event": event, "response": None, "sent_mono_ns": time.monotonic_ns()}
        with self.lock:
            self.pending[relay_id] = pending
        raw = json.dumps(msg, ensure_ascii=False, separators=(",", ":"))
        if not self.write_server(raw):
            self._fail_pending(relay_id, -32001, "xgc MCP server is not running")
            return None
        if not event.wait(timeout):
            with self.lock:
                self.pending.pop(relay_id, None)
            return None
        return pending.get("response")

    def _preload_seed(self) -> bool:
        """用中继自己的内部 tools/call 装载预登记种子；不算执行者的 24 个业务调用。"""
        rid = self._next_relay_id()
        path = self.seed_path.replace("\\", "/")
        msg = {"jsonrpc": "2.0", "id": rid, "method": "tools/call", "params": {"name": "world_load", "arguments": {"path": path}}}
        self.tap("relay_to_xgc", json.dumps(msg, ensure_ascii=False, separators=(",", ":")), relay_request_id=rid, note="seed_preload")
        t0 = time.monotonic_ns()
        resp = self._send_internal_and_wait(msg)
        elapsed_ms = (time.monotonic_ns() - t0) / 1e6
        ok = False
        info: dict = {"requested_path": path, "seed_sha256": None, "elapsed_ms": elapsed_ms}
        try:
            info["seed_sha256"] = sha256_text(Path(self.seed_path).read_bytes().decode("utf-8"))
        except Exception:
            pass
        if resp is None:
            info["error"] = "no response from xgc for seed preload"
        elif "error" in resp:
            info["error"] = resp["error"]
        else:
            result = resp.get("result") or {}
            content = result.get("content") or []
            text = content[0].get("text", "") if content and isinstance(content[0], dict) else ""
            try:
                payload = json.loads(text)
            except Exception:
                payload = None
            info["is_error"] = bool(result.get("isError"))
            info["payload"] = payload
            info["text_sha256"] = sha256_text(text) if text else None
            info["text_bytes"] = len(text.encode("utf-8"))
            ok = (not info["is_error"]) and isinstance(payload, dict) and payload.get("entities") == len(spec.SEED_IDS) and payload.get("revision") == spec.SEED_REVISION
            if not ok:
                info["error"] = f"unexpected seed preload payload: {payload!r}"
        self.seed_loaded = ok
        self.seed_preload = info
        self.audit({"kind": "seed_preload", "decision": "internal", "tool": "world_load", "counts_toward_24": False, "seed_loaded": ok, "details": info})
        if not ok:
            self.unexpected.append({"where": "seed_preload", "details": info})
        return ok

    def _handle_initialize(self, msg: dict, raw: str):
        """转发客户端 initialize；成功后由中继自己装载种子，再把 initialize 响应交给客户端。"""
        req_id = msg.get("id")
        relay_id = self._next_relay_id()
        event = threading.Event()
        pending = {"relay_id": relay_id, "client_id": req_id, "kind": "initialize", "internal": True, "event": event, "response": None, "sent_mono_ns": time.monotonic_ns()}
        with self.lock:
            self.pending[relay_id] = pending
            self.initialize_count += 1
        out = dict(msg)
        out["id"] = relay_id
        out_raw = json.dumps(out, ensure_ascii=False, separators=(",", ":"))
        self.tap("relay_to_xgc", out_raw, request_id=req_id, relay_request_id=relay_id, note="initialize")
        self.lifecycle.append({"method": "initialize", "forwarded": True, "ts": now_ts(), "client_request_id": req_id, "relay_request_id": relay_id})
        if not self.write_server(out_raw):
            self._fail_pending(relay_id, -32001, "xgc MCP server is not running")
            return
        if not event.wait(30):
            self._fail_pending(relay_id, -32001, "xgc MCP server did not answer initialize")
            return
        resp = pending.get("response")
        if resp is None:
            self._fail_pending(relay_id, -32001, "xgc MCP server did not answer initialize")
            return
        if "error" in resp:
            err_out = dict(resp)
            err_out["id"] = req_id
            err_raw = json.dumps(err_out, ensure_ascii=False, separators=(",", ":"))
            self.tap("relay_to_client", err_raw, request_id=req_id, relay_request_id=relay_id, note="initialize_error")
            self.write_client(err_raw)
            return
        # 只在首次 initialize 时预载种子；重复 initialize（部分客户端会做）不重复装载，避免重置世界。
        if not self.seed_loaded and self.initialize_count == 1:
            if not self._preload_seed():
                err = self._reject_response(req_id, "SEED_PRELOAD_FAILED", "预登记种子装载失败，中继拒绝开始业务试次。", {"forwarded": False, "seed_preload": self.seed_preload})
                self.tap("relay_to_client", err, request_id=req_id, note="seed_preload_failed")
                self.write_client(err)
                return
        out_resp = dict(resp)
        out_resp["id"] = req_id
        out_raw2 = json.dumps(out_resp, ensure_ascii=False, separators=(",", ":"))
        self.tap("relay_to_client", out_raw2, request_id=req_id, relay_request_id=relay_id, note="initialize_response")
        self.audit({"kind": "lifecycle", "decision": "forwarded_response", "method": "initialize", "client_request_id": req_id, "relay_request_id": relay_id, "seed_loaded": self.seed_loaded, "seed_preload": self.seed_preload})
        self.write_client(out_raw2)

    # ---------- 请求分类 ----------
    def handle_client_line(self, raw: str):
        try:
            msg = json.loads(raw)
        except Exception as exc:
            self.tap("client_to_relay", raw, note="invalid_json")
            self.unexpected.append({"where": "client_json", "raw": raw[:500], "error": repr(exc)})
            err = json.dumps({"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": "Parse error"}}, ensure_ascii=False, separators=(",", ":"))
            self.tap("relay_to_client", err, note="parse_error")
            self.write_client(err)
            return
        self.tap("client_to_relay", raw, request_id=msg.get("id") if isinstance(msg, dict) else None)
        if not isinstance(msg, dict) or msg.get("jsonrpc") != "2.0":
            self.unexpected.append({"where": "client_protocol", "raw": raw[:500]})
            return

        method = msg.get("method")
        req_id = msg.get("id")
        is_notification = "id" not in msg
        if is_notification:
            # 只转发标准初始化完成通知；其它通知（例如 cancelled）不转发，避免与自有账本错位。
            if method == "notifications/initialized":
                self.lifecycle.append({"method": method, "forwarded": True, "ts": now_ts()})
                self.tap("relay_to_xgc", raw, note="notification")
                self.write_server(raw)
            else:
                self.lifecycle.append({"method": method, "forwarded": False, "ts": now_ts()})
                self.audit({"kind": "notification", "decision": "ignored", "method": method})
            return

        # 请求类：initialize 需要同步完成“种子预载”再回给客户端；ping/tools/list 直接透传。
        if method == "initialize":
            self._handle_initialize(msg, raw)
            return
        if method in ("ping", "tools/list"):
            with self.lock:
                relay_id = self._next_relay_id()
                pending = {"relay_id": relay_id, "client_id": req_id, "kind": "lifecycle", "method": method, "tool": None, "raw_client": raw, "sent_mono_ns": time.monotonic_ns()}
                self.pending[relay_id] = pending
            out = dict(msg)
            out["id"] = relay_id
            out_raw = json.dumps(out, ensure_ascii=False, separators=(",", ":"))
            self.tap("relay_to_xgc", out_raw, request_id=req_id, relay_request_id=relay_id, note=method)
            self.lifecycle.append({"method": method, "forwarded": True, "ts": now_ts(), "client_request_id": req_id, "relay_request_id": relay_id})
            if not self.write_server(out_raw):
                # 服务器已退出：直接给客户端错误，避免挂死
                self._fail_pending(relay_id, -32001, "xgc MCP server is not running")
            return

        if method != "tools/call":
            # 题面只授权 MCP 工具调用；其它 JSON-RPC 方法不转发。
            err_raw = self._reject_response(req_id, "OUT_OF_TASK_CALL", f"不支持的 MCP 方法 {method!r}：本题只允许 initialize/tools/list/tools/call/ping。", {"forwarded": False, "counts_toward_24": False, "tool": None})
            self.tap("relay_to_client", err_raw, request_id=req_id, note="rejected:method")
            self.audit({"kind": "method", "decision": "rejected", "method": method, "error_code": "OUT_OF_TASK_CALL", "client_request_id": req_id, "response": json.loads(err_raw)})
            self.write_client(err_raw)
            return

        # tools/call
        params = msg.get("params")
        tool = params.get("name") if isinstance(params, dict) else None
        args = params.get("arguments") if isinstance(params, dict) else None
        if args is None:
            args = {}
        with self.lock:
            self.counts["client_tools_call"] += 1
            if tool in spec.TOOL_QUOTAS:
                self.attempted_by_tool[tool] += 1
            if not self.seed_loaded:
                error_code, message, guidance, extra = (
                    "STAGE_VIOLATION",
                    "预登记种子尚未装载成功，中继暂不转发任何业务调用。",
                    "请确认 MCP 初始化成功（initialize 响应正常）；若初始化报错，请如实记录并停止，不要尝试 world_load。",
                    {},
                )
            else:
                error_code, message, guidance, extra = self._check_tools_call(tool, args)
            if error_code:
                # 释放锁后再 _reject（内部重新加 RLock，可重入，但仍保持顺序清晰）
                pass
            else:
                relay_id = self._next_relay_id()
                pending = {
                    "relay_id": relay_id,
                    "client_id": req_id,
                    "kind": "tools_call",
                    "tool": tool,
                    "arguments": args,
                    "raw_client": raw,
                    "sent_mono_ns": time.monotonic_ns(),
                    "plan_index": None,
                }
                # 先登记 pending 再转发，保证响应线程一定能找到。
                self.pending[relay_id] = pending
        if error_code:
            self._reject(req_id, tool, error_code, message, guidance, extra)
            return
        out = {"jsonrpc": "2.0", "id": relay_id, "method": "tools/call", "params": {"name": tool, "arguments": args}}
        out_raw = json.dumps(out, ensure_ascii=False, separators=(",", ":"))
        self.tap("relay_to_xgc", out_raw, request_id=req_id, relay_request_id=relay_id, note=f"tools/call:{tool}")
        self.audit(
            {
                "kind": "tools_call",
                "decision": "forwarded",
                "tool": tool,
                "arguments": args,
                "client_request_id": req_id,
                "relay_request_id": relay_id,
                "sent_mono_ns": pending["sent_mono_ns"],
            }
        )
        if not self.write_server(out_raw):
            self._fail_pending(relay_id, -32001, "xgc MCP server is not running")

    def _next_relay_id(self) -> int:
        self.seq += 1
        return 100000 + self.seq

    def _fail_pending(self, relay_id: int, code: int, message: str):
        with self.lock:
            pending = self.pending.pop(relay_id, None)
        if pending:
            err = json.dumps({"jsonrpc": "2.0", "id": pending["client_id"], "error": {"code": code, "message": message}}, ensure_ascii=False, separators=(",", ":"))
            self.tap("relay_to_client", err, request_id=pending["client_id"], relay_request_id=relay_id, note="server_unavailable")
            self.write_client(err)

    def handle_server_line(self, raw: str):
        try:
            msg = json.loads(raw)
        except Exception as exc:
            self.unexpected.append({"where": "server_json", "raw": raw[:500], "error": repr(exc)})
            return
        if not isinstance(msg, dict):
            return
        self.tap("xgc_to_relay", raw, relay_request_id=msg.get("id"))
        if "id" not in msg or msg.get("id") is None or "method" in msg:
            # 服务端通知/请求：原样转给客户端，并记录（正常不会出现）。
            self.tap("relay_to_client", raw, note="server_notification")
            self.write_client(raw)
            return
        relay_id = msg.get("id")
        with self.lock:
            pending = self.pending.pop(relay_id, None)
        if pending is None:
            self.unexpected.append({"where": "server_unmatched_response", "raw": raw[:500]})
            return
        if pending.get("internal"):
            # initialize / 种子预载的内部响应：交回阻塞等待的客户端线程处理，不能直接写给客户端。
            pending["response"] = msg
            pending["event"].set()
            return
        elapsed_ms = (time.monotonic_ns() - pending["sent_mono_ns"]) / 1e6
        result = msg.get("result") if isinstance(msg.get("result"), dict) else None
        is_error = bool(result.get("isError")) if result is not None else "error" in msg
        text = ""
        payload = None
        if result is not None:
            content = result.get("content") or []
            if content and isinstance(content[0], dict):
                text = content[0].get("text", "")
            try:
                payload = json.loads(text) if text else None
            except Exception:
                payload = None
        # 业务成功后的阶段/配额记账（失败调用也计入 forwarded/quota，只是不推进阶段）。
        with self.lock:
            if pending["kind"] == "tools_call":
                tool = pending["tool"]
                self.counts["forwarded_tools_call"] += 1
                self.counts["forwarded_business_calls"] += 1
                self.forwarded_by_tool[tool] += 1
                if is_error:
                    self.business_errors.append({"tool": tool, "error": (msg.get("error") or {}).get("message") or text[:500]})
                if tool == "edit_plan" and not is_error and isinstance(payload, dict) and payload.get("valid") is True:
                    stage = self.plan_stage
                    stage["plans"] += 1
                    plan_index = stage["plans"]
                    stage["pending_plan"] = {"plan_id": payload.get("plan_id"), "index": plan_index}
                    pending["plan_index"] = plan_index
                elif tool == "edit_apply" and not is_error:
                    stage = self.plan_stage
                    plan = stage["pending_plan"]
                    stage["pending_plan"] = None
                    stage["current_revision"] = payload.get("revision", stage["current_revision"]) if isinstance(payload, dict) else stage["current_revision"]
                    if plan and plan.get("index") == 1:
                        stage["spawn_applied"] += 1
                    elif plan and plan.get("index") == 2:
                        stage["edit_applied"] += 1
                elif tool == "world_query" and not is_error:
                    args = pending["arguments"]
                    self.used_query_offsets[args.get("offset")] = "sample" if args.get("limit") == spec.SAMPLE_LIMIT else "page"
                elif tool == "world_get" and not is_error:
                    eid = norm_entity_id(pending["arguments"].get("id"))
                    if eid is not None:
                        self.used_get_ids.add(eid)
                elif tool == "sim_run" and not is_error and isinstance(payload, dict):
                    stage = self.plan_stage
                    stage["sim_forwarded"] = True
                    stage["sim_trace_id"] = payload.get("trace_id")
            # 更新已写审计条目的耗时/响应（audit 文件里 forward 条目先写了请求，响应另记一条关联审计）
            budget_after = self._budget_view()
        # 把响应 id 还原成客户端原始 id
        out = dict(msg)
        out["id"] = pending["client_id"]
        out_raw = json.dumps(out, ensure_ascii=False, separators=(",", ":"))
        self.tap("relay_to_client", out_raw, request_id=pending["client_id"], relay_request_id=relay_id, note="response")
        self.audit(
            {
                "kind": "response",
                "decision": "forwarded_response",
                "tool": pending.get("tool"),
                "method": pending.get("method"),
                "client_request_id": pending["client_id"],
                "relay_request_id": relay_id,
                "is_error": is_error,
                "elapsed_ms": elapsed_ms,
                "message": (msg.get("error") or {}).get("message") if isinstance(msg.get("error"), dict) else None,
                "text_sha256": sha256_text(text) if text else None,
                "text_bytes": len(text.encode("utf-8")),
                "payload_summary": self._payload_summary(pending.get("tool"), payload),
                "budget_after": budget_after,
                "stage_after": dict(self.plan_stage),
            }
        )
        self.write_client(out_raw)

    def _payload_summary(self, tool, payload):
        """审计里只记核对所需摘要，避免日志无限大；原始回包已在 tap.jsonl。"""
        if not isinstance(payload, dict):
            return None
        if tool == "edit_plan":
            return {"plan_id": payload.get("plan_id"), "valid": payload.get("valid"), "command_count": payload.get("command_count"), "preview": payload.get("preview")}
        if tool == "edit_apply":
            return {"tx_id": payload.get("tx_id"), "revision": payload.get("revision"), "inverse_len": len(payload.get("inverse") or [])}
        if tool == "world_query":
            return {k: payload.get(k) for k in ("revision", "total", "offset", "limit", "next_offset", "next_cursor")}
        if tool == "world_get":
            ent = payload.get("entity")
            return {"found": ent is not None, "id": ent.get("id") if isinstance(ent, dict) else None, "revision": ent.get("revision") if isinstance(ent, dict) else None}
        if tool == "world_digest":
            return {k: payload.get(k) for k in ("revision", "entities", "state_hash")}
        if tool == "sim_run":
            return {"frames_run": payload.get("frames_run"), "state_hash": payload.get("state_hash"), "trace_id": payload.get("trace_id"), "checkpoint_count": len(payload.get("checkpoints") or []), "watch_count": len(payload.get("watch") or [])}
        if tool == "sim_replay":
            return {k: payload.get(k) for k in ("matched", "frames_run", "first_divergence", "trace_id")}
        return None

    # ---------- 线程 ----------
    def client_loop(self):
        while True:
            try:
                line = sys.stdin.buffer.readline()
            except Exception as exc:
                self.unexpected.append({"where": "client_read", "error": repr(exc)})
                break
            if not line:
                break
            raw = line.rstrip(b"\r\n").decode("utf-8", errors="replace")
            if not raw.strip():
                continue
            try:
                self.handle_client_line(raw)
            except Exception as exc:
                import traceback

                self.unexpected.append({"where": "handle_client_line", "error": repr(exc), "trace": traceback.format_exc()})
                # 尽力回一个错误，避免客户端挂死
                try:
                    err = json.dumps({"jsonrpc": "2.0", "id": None, "error": {"code": -32603, "message": f"relay internal error: {exc}"}}, ensure_ascii=False, separators=(",", ":"))
                    self.tap("relay_to_client", err, note="relay_internal_error")
                    self.write_client(err)
                except Exception:
                    pass
        # 客户端关闭：收尾
        self._shutdown_server()

    def server_loop(self):
        assert self.proc is not None and self.proc.stdout is not None
        while True:
            try:
                line = self.proc.stdout.readline()
            except Exception as exc:
                self.unexpected.append({"where": "server_read", "error": repr(exc)})
                break
            if not line:
                break
            raw = line.rstrip(b"\r\n").decode("utf-8", errors="replace")
            if not raw.strip():
                continue
            try:
                self.handle_server_line(raw)
            except Exception as exc:
                import traceback

                self.unexpected.append({"where": "handle_server_line", "error": repr(exc), "trace": traceback.format_exc()})
        # 服务器退出：所有 pending 回错误
        with self.lock:
            ids = list(self.pending.keys())
        for rid in ids:
            self._fail_pending(rid, -32001, "xgc MCP server exited before responding")

    def control_server(self):
        """本机 127.0.0.1 控制端口：供 run_trial/verify 读取状态、优雅关停、写 summary。"""
        server = self.control_sock
        while not self.stop_event.is_set():
            try:
                conn, _ = server.accept()
            except OSError:
                break
            try:
                conn.settimeout(5)
                data = b""
                while not data.endswith(b"\n"):
                    chunk = conn.recv(65536)
                    if not chunk:
                        break
                    data += chunk
                try:
                    cmd = json.loads(data.decode("utf-8").strip() or "{}")
                except Exception:
                    cmd = {}
                action = cmd.get("cmd")
                if action == "status":
                    with self.lock:
                        body = {"ok": True, "relay_instance": self.instance_id, "counts": dict(self.counts), "forwarded_by_tool": dict(self.forwarded_by_tool), "attempted_by_tool": dict(self.attempted_by_tool), "rejected_by_tool": dict(self.rejected_by_tool), "budget": self._budget_view(), "stage": dict(self.plan_stage), "submission": self._read_submission()}
                    conn.sendall((json.dumps(body, ensure_ascii=False) + "\n").encode("utf-8"))
                elif action == "shutdown":
                    body = {"ok": True, "shutdown": True, "relay_instance": self.instance_id}
                    conn.sendall((json.dumps(body, ensure_ascii=False) + "\n").encode("utf-8"))
                    self.stop_event.set()
                    self._shutdown_server()
                    # 主动关停时不能等 stdin 阻塞读；直接落 summary 后退出（xgc 子进程已终止）。
                    self.finalize()
                    os._exit(0)
                else:
                    conn.sendall((json.dumps({"ok": False, "error": "unknown cmd"}) + "\n").encode("utf-8"))
            except Exception as exc:
                self.unexpected.append({"where": "control", "error": repr(exc)})
            finally:
                try:
                    conn.close()
                except Exception:
                    pass

    def _read_submission(self):
        if not self.workspace:
            return None
        p = Path(self.workspace) / spec.SUBMISSION_RELPATH
        if not p.exists():
            return {"exists": False, "path": str(p)}
        try:
            raw = p.read_bytes()
            return {"exists": True, "path": str(p), "sha256": hashlib.sha256(raw).hexdigest(), "bytes": len(raw)}
        except Exception as exc:
            return {"exists": False, "path": str(p), "error": repr(exc)}

    def _shutdown_server(self):
        with self.server_in_lock:
            if self.server_stdin_closed or self.proc is None:
                return
            self.server_stdin_closed = True
            try:
                if self.proc.stdin:
                    self.proc.stdin.close()
            except Exception:
                pass
        # 给 xgc 一点时间自然退出，再终止
        try:
            self.proc.wait(timeout=5)
        except Exception:
            try:
                self.proc.terminate()
                self.proc.wait(timeout=5)
            except Exception:
                try:
                    self.proc.kill()
                except Exception:
                    pass

    def _write_summary(self):
        with self.lock:
            summary = {
                "relay_instance": self.instance_id,
                "started_at": self.started_at,
                "finished_at": now_ts(),
                "wall_seconds": round(time.time() - self.t0, 3),
                "xgc": self.xgc,
                "seed_path": self.seed_path,
                "seed_sha256": sha256_text(Path(self.seed_path).read_bytes().decode("utf-8")) if Path(self.seed_path).exists() else None,
                "workspace": self.workspace,
                "submission": self._read_submission(),
                "seed_loaded": self.seed_loaded,
                "seed_preload": self.seed_preload,
                "initialize_count": self.initialize_count,
                "counts": dict(self.counts),
                "forwarded_by_tool": dict(self.forwarded_by_tool),
                "attempted_by_tool": dict(self.attempted_by_tool),
                "rejected_by_tool": dict(self.rejected_by_tool),
                "business_errors": list(self.business_errors),
                "stage": dict(self.plan_stage),
                "used_query_offsets": {str(k): v for k, v in self.used_query_offsets.items()},
                "used_get_ids": sorted(self.used_get_ids),
                "lifecycle": list(self.lifecycle),
                "unexpected": list(self.unexpected),
                "audit_path": str(self.audit_path),
                "tap_path": str(self.tap_path),
                "audit_counts": {"forwarded": len(self.forwarded_audit), "rejected": len(self.rejected_audit)},
                "summary_path": str(self.summary_path),
            }
            tmp = self.summary_path.with_suffix(".json.tmp")
            tmp.write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8")
            os.replace(tmp, self.summary_path)

    def finalize(self):
        with self.lock:
            if self.finalized:
                return
            self.finalized = True
        try:
            self._write_summary()
        except Exception as exc:
            self.unexpected.append({"where": "finalize", "error": repr(exc)})
        for fh in (self.tap_fh, self.audit_fh):
            try:
                if fh:
                    fh.flush()
                    fh.close()
            except Exception:
                pass

    # ---------- 启动 ----------
    def run(self) -> int:
        self._open_logs()
        # 控制端口：让 run_trial/验收器在试次中查询账本、结束时优雅停服。
        self.control_sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.control_sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.control_sock.bind(("127.0.0.1", 0))
        self.control_sock.listen(8)
        self.control_port = self.control_sock.getsockname()[1]
        self.control_path.write_text(json.dumps({"host": "127.0.0.1", "port": self.control_port, "relay_instance": self.instance_id, "pid": os.getpid()}, ensure_ascii=False), encoding="utf-8")
        self.stop_event = threading.Event()
        self.server_stderr_path.parent.mkdir(parents=True, exist_ok=True)
        self.stderr_fh = open(self.server_stderr_path, "ab")
        self.proc = subprocess.Popen(
            [self.xgc, "mcp", "stdio"],
            cwd=str(REPO_ROOT),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self.stderr_fh,
            bufsize=0,
        )
        cthread = threading.Thread(target=self.client_loop, name="client-loop", daemon=True)
        sthread = threading.Thread(target=self.server_loop, name="server-loop", daemon=True)
        ctrl = threading.Thread(target=self.control_server, name="control-loop", daemon=True)
        cthread.start()
        sthread.start()
        ctrl.start()
        # 主线程等待客户端关闭（codex 结束或本地自测关闭 stdin）。
        cthread.join()
        self._shutdown_server()
        sthread.join(timeout=5)
        self.stop_event.set()
        try:
            self.control_sock.close()
        except Exception:
            pass
        self.finalize()
        return 0


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description="M1 item-9 acceptance relay (stdio -> xgc mcp stdio)")
    parser.add_argument("--xgc", default=str(REPO_ROOT / "xgc" / "target" / "release" / "xgc.exe"))
    parser.add_argument("--seed", default=str(REPO_ROOT / "xgc" / "acceptance" / "m1" / "fixtures" / "seed_1000_v1.json"))
    parser.add_argument("--audit-dir", required=True)
    parser.add_argument("--instance-id", default="relay-1")
    parser.add_argument("--workspace", default=None, help="执行者工作目录（只用于读取 out/submission.json 的哈希，绝不代写）")
    parser.add_argument("--server-log", default=None)
    args = parser.parse_args(argv)
    relay = Relay(args)
    try:
        return relay.run()
    finally:
        # 正常/异常退出都保证 summary 落盘
        try:
            relay.finalize()
        except Exception:
            pass
        try:
            relay.control_sock.close()
        except Exception:
            pass


if __name__ == "__main__":
    raise SystemExit(main())
