#!/usr/bin/env python3
"""M1 第 9 项参考执行器（oracle）：独立起一个全新 xgc MCP 会话，按题面规格复算期望值。

它**不是**独立执行者：oracle 直接驱动 xgc、不经过中继，也不读取执行 Agent 的产物。
它的职责是给验收器提供可复算的判据：
  - 终态 state_hash、实体数、revision；
  - 60 帧预览的 61 个检查点哈希与 6×61 位置轨迹；
  - 10 页 + 200 行样本的投影结果（与执行者回包逐字节/逐格对照）；
  - 6 个实体的 world_get 结果；
  - 参考耗时（仅作对照，验收数字取执行者原始日志）。

为什么单独起会话：xgc 的 state_hash 实现细节（FNV-1a 混入顺序）不重写一份到 Python，
避免“验收器与引擎同错”；同时用公式逐实体核对 10,000 实体的终态快照，防止 oracle
漏检。
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import shutil
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import spec  # noqa: E402
from mcp_client import MCPClient  # noqa: E402


def canonical_json(obj) -> str:
    """稳定序列化（用于哈希/摘要对比，不用于和 MCP 回包逐字节比较）。"""
    return json.dumps(obj, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def sha256_text(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def _vec3(value) -> list[float]:
    """回包里的数值可能是 int 也可能是 float；统一成 float 便于比较。"""
    return [float(x) for x in value]


def _close(a: list[float], b: list[float], eps: float = 2e-5) -> bool:
    return len(a) == len(b) and all(abs(x - y) <= eps for x, y in zip(a, b))


def seed_entity_data(entity_id: int) -> dict:
    return {
        "id": str(entity_id),
        "revision": 0,
        "components": [
            {
                "component": spec.COMP_TRANSFORM,
                "fields": [["position", {"kind": "vec3", "value": spec.seed_position(entity_id)}]],
            },
            {
                "component": spec.COMP_VELOCITY,
                "fields": [["linear", {"kind": "vec3", "value": spec.VELOCITY_LINEAR}]],
            },
            {
                "component": spec.COMP_NAME,
                "fields": [["value", {"kind": "string", "value": spec.entity_name(entity_id)}]],
            },
        ],
    }


def spawn_commands() -> list[dict]:
    # 为什么 revision 写 0：计划里的新实体尚未落库，apply 时由引擎置为当时的世界 revision。
    return [{"Spawn": {"data": seed_entity_data(i)}} for i in spec.SPAWN_IDS]


def edit_commands() -> list[dict]:
    return [
        {
            "SetField": {
                "entity": str(i),
                "component": spec.COMP_TRANSFORM,
                "field": "position",
                "value": {"kind": "vec3", "value": spec.edited_position(i)},
            }
        }
        for i in spec.EDIT_IDS
    ]


def query_args(offset: int, limit: int) -> dict:
    return {
        "offset": offset,
        "limit": limit,
        "select": list(spec.QUERY_FIELDS),
        "format": "compact",
        "include_defaults": False,
    }


def sim_run_args() -> dict:
    return {
        "frames": spec.PREVIEW_FRAMES,
        "watch": [{"id": i, "path": spec.WATCH_PATH} for i in spec.WATCH_IDS],
        "record": True,
    }


def decode_compact(payload: dict) -> list[dict]:
    """按 MCP schema 文档独立解码 compact 页：prefix / dictionary / default_rows / 尾格截断。

    返回每行 {"id": str, 字段名: 值或 None}。为什么自己解码而不是只信 rows：
    验收要逐格核对 50,000 个字段，必须把列式编码还原成可断言的单元格。
    """
    columns = payload["columns"]
    rows = payload["rows"]
    ncols = len(columns)
    decoded: list[dict] = []
    for ri, row in enumerate(rows):
        cells: list = [None] * ncols
        for ci in range(min(len(row), ncols)):
            cells[ci] = row[ci]
        for ci, col in enumerate(columns):
            if ci == 0:
                continue
            val = cells[ci]
            if val is None:
                # default_rows 是本页零起始 [start,end) 区间；区间内的 null/缺尾格补默认值。
                for start, end in (col.get("default_rows") or []):
                    if start <= ri < end:
                        val = [1.0, 1.0, 1.0] if col["name"] == "core.transform:scale" else None
                        break
            elif "prefix" in col and isinstance(val, str):
                val = col["prefix"] + val
            elif "dictionary" in col and isinstance(val, int) and not isinstance(val, bool):
                val = col["dictionary"][val]
            cells[ci] = val
        item = {"id": str(cells[0])}
        for ci in range(1, ncols):
            item[columns[ci]["name"]] = cells[ci]
        decoded.append(item)
    return decoded


def expected_row(entity_id: int) -> dict:
    pos = spec.edited_position(entity_id) if entity_id in set(spec.EDIT_IDS) else spec.seed_position(entity_id)
    return {
        "id": str(entity_id),
        "core.transform:position": pos,
        "core.transform:scale": [1.0, 1.0, 1.0],
        "core.name:value": spec.entity_name(entity_id),
        "core.velocity:linear": list(spec.VELOCITY_LINEAR),
    }


def validate_rows(decoded: list[dict], offset: int, limit: int, total: int) -> list[str]:
    """逐格核对一页数据与公式，返回违规列表（空 = 通过）。"""
    problems: list[str] = []
    expect_ids = list(range(offset + 1, min(offset + limit, total) + 1))
    if len(decoded) != len(expect_ids):
        return [f"行数不符：offset={offset} limit={limit} 实际 {len(decoded)} 期望 {len(expect_ids)}"]
    for row, eid in zip(decoded, expect_ids):
        exp = expected_row(eid)
        if row["id"] != exp["id"]:
            problems.append(f"ID 不符：实际 {row['id']} 期望 {exp['id']}")
            continue
        got_pos = row.get("core.transform:position")
        if not isinstance(got_pos, list) or not _close(_vec3(got_pos), exp["core.transform:position"]):
            problems.append(f"实体 {eid} position 不符：{got_pos} != {exp['core.transform:position']}")
            continue
        got_scale = row.get("core.transform:scale")
        if not isinstance(got_scale, list) or not _close(_vec3(got_scale), exp["core.transform:scale"]):
            problems.append(f"实体 {eid} scale 不符：{got_scale} != {exp['core.transform:scale']}")
        if row.get("core.name:value") != exp["core.name:value"]:
            problems.append(f"实体 {eid} name 不符：{row.get('core.name:value')!r}")
        got_vel = row.get("core.velocity:linear")
        if not isinstance(got_vel, list) or not _close(_vec3(got_vel), exp["core.velocity:linear"]):
            problems.append(f"实体 {eid} velocity 不符：{got_vel!r}")
        if len(problems) >= 8:
            break
    return problems


def validate_final_snapshot(snapshot: dict) -> tuple[dict, list[str]]:
    """用公式核对 oracle 自己的终态快照（10,000 实体全量），并返回摘要。"""
    problems: list[str] = []
    data = snapshot.get("data") if isinstance(snapshot, dict) else None
    if not isinstance(data, dict):
        return {}, ["world_snapshot 回包缺少 data"]
    revision = data.get("revision")
    next_id = data.get("next_id")
    entities = data.get("entities") or []
    if revision != spec.FINAL_REVISION:
        problems.append(f"终态 revision={revision} 期望 {spec.FINAL_REVISION}")
    if next_id != spec.NEXT_ID_AFTER_SPAWN:
        problems.append(f"终态 next_id={next_id} 期望 {spec.NEXT_ID_AFTER_SPAWN}")
    if len(entities) != len(spec.SEED_IDS) + len(spec.SPAWN_IDS):
        problems.append(f"终态实体数={len(entities)} 期望 10000")
    seen_ids: list[int] = []
    entity_revisions: dict[str, int] = {}
    for ent in entities:
        try:
            eid = int(ent["id"])
        except Exception:
            problems.append(f"非法实体 id：{ent.get('id')!r}")
            continue
        seen_ids.append(eid)
        entity_revisions[str(ent.get("revision"))] = entity_revisions.get(str(ent.get("revision")), 0) + 1
        comps = {c["component"]: {f[0]: f[1] for f in c["fields"]} for c in ent.get("components", [])}
        if set(comps) != {spec.COMP_TRANSFORM, spec.COMP_VELOCITY, spec.COMP_NAME}:
            problems.append(f"实体 {eid} 组件集不符：{sorted(comps)}")
            continue
        pos = comps[spec.COMP_TRANSFORM].get("position", {}).get("value")
        rot = comps[spec.COMP_TRANSFORM].get("rotation", {}).get("value")
        scale = comps[spec.COMP_TRANSFORM].get("scale", {}).get("value")
        lin = comps[spec.COMP_VELOCITY].get("linear", {}).get("value")
        name = comps[spec.COMP_NAME].get("value", {}).get("value")
        exp_pos = spec.edited_position(eid) if eid in set(spec.EDIT_IDS) else spec.seed_position(eid)
        if not isinstance(pos, list) or not _close(_vec3(pos), exp_pos):
            problems.append(f"实体 {eid} position={pos} 期望 {exp_pos}")
        if not isinstance(rot, list) or not _close(_vec3(rot), [0.0, 0.0, 0.0, 1.0]):
            problems.append(f"实体 {eid} rotation={rot} 期望单位四元数")
        if not isinstance(scale, list) or not _close(_vec3(scale), [1.0, 1.0, 1.0]):
            problems.append(f"实体 {eid} scale={scale} 期望 [1,1,1]")
        if not isinstance(lin, list) or not _close(_vec3(lin), spec.VELOCITY_LINEAR):
            problems.append(f"实体 {eid} velocity={lin} 期望 {spec.VELOCITY_LINEAR}")
        if name != spec.entity_name(eid):
            problems.append(f"实体 {eid} name={name!r} 期望 {spec.entity_name(eid)!r}")
        if len(problems) >= 12:
            break
    if seen_ids != list(range(1, 10001)):
        problems.append("终态实体 ID 不是 1..10000 的有序全集")
    summary = {
        "revision": revision,
        "next_id": next_id,
        "entity_count": len(entities),
        "entity_revision_histogram": entity_revisions,
    }
    return summary, problems


def validate_sim_trace(payload: dict, digest_hash: str) -> tuple[dict, list[str]]:
    """核对 61 检查点、6×61 位置轨迹和物理公式（x 每帧 +0.5/60）。"""
    problems: list[str] = []
    frames = payload.get("frames_run")
    cps = payload.get("checkpoints") or []
    watch = payload.get("watch") or []
    if frames != spec.PREVIEW_FRAMES:
        problems.append(f"frames_run={frames} 期望 {spec.PREVIEW_FRAMES}")
    if len(cps) != spec.PREVIEW_FRAMES + 1:
        problems.append(f"检查点数={len(cps)} 期望 {spec.PREVIEW_FRAMES + 1}")
    if [c.get("frame") for c in cps] != list(range(spec.PREVIEW_FRAMES + 1)):
        problems.append("检查点帧号不是 0..60")
    hashes = [c.get("state_hash") for c in cps]
    if len(set(hashes)) != len(hashes):
        problems.append(f"61 个检查点哈希存在重复（distinct={len(set(hashes))}）")
    if cps and cps[0].get("state_hash") != digest_hash:
        problems.append(f"检查点 0 哈希 {cps[0].get('state_hash')} != 终态摘要 {digest_hash}")
    if cps and payload.get("state_hash") != cps[-1].get("state_hash"):
        problems.append("sim_run.state_hash != 最后一个检查点哈希")
    watch_ids = [str(w.get("id")) for w in watch]
    if watch_ids != [str(i) for i in spec.WATCH_IDS]:
        problems.append(f"watch ID 顺序不符：{watch_ids}")
    starts = {i: (spec.edited_position(i)[0] if i in set(spec.EDIT_IDS) else spec.seed_position(i)[0]) for i in spec.WATCH_IDS}
    ys = {i: (spec.EDITED_POSITION_Y if i in set(spec.EDIT_IDS) else spec.SEED_POSITION_Y) for i in spec.WATCH_IDS}
    zs = {i: (spec.edited_position(i)[2] if i in set(spec.EDIT_IDS) else spec.seed_position(i)[2]) for i in spec.WATCH_IDS}
    dt = 1.0 / 60.0
    for wi, w in enumerate(watch):
        eid = spec.WATCH_IDS[wi]
        vals = w.get("values") or []
        if w.get("path") != spec.WATCH_PATH:
            problems.append(f"watch {eid} path={w.get('path')!r}")
        if len(vals) != spec.PREVIEW_FRAMES + 1:
            problems.append(f"watch {eid} 采样点数={len(vals)} 期望 61")
            continue
        for f, item in enumerate(vals):
            got = item.get("value") if isinstance(item, dict) else item
            if not isinstance(got, list) or len(got) != 3:
                problems.append(f"watch {eid} 第 {f} 帧值非法：{item!r}")
                break
            exp_x = starts[eid] + spec.VELOCITY_LINEAR[0] * dt * f
            # f32 在大坐标(10000)上每步积分有 ~1e-3 量级舍入（x 每帧 +0.5/60，加在 1001/10000 上会被舍入到 ~6e-5/1e-3 的格点，
            # 累积 60 帧可达数毫格）；容差按经验取 2e-3 绝对 + 1e-6 相对，只用于轨迹数值核对，不放松哈希/行内容比对。
            tol = 1e-3 + abs(exp_x) * 3e-6
            if not _close(_vec3(got), [exp_x, ys[eid], zs[eid]], eps=tol):
                problems.append(f"watch {eid} 第 {f} 帧={got} 期望≈{[exp_x, ys[eid], zs[eid]]}")
                break
    summary = {
        "frames_run": frames,
        "checkpoint_count": len(cps),
        "checkpoints": cps,
        "watch_count": len(watch),
        "watch_values_per_id": [len(w.get("values") or []) for w in watch],
        "first_watch": {str(w.get("id")): (w.get("values") or [None])[0] for w in watch},
        "last_watch": {str(w.get("id")): (w.get("values") or [None])[-1] for w in watch},
        "distinct_hashes": len(set(hashes)),
        "state_hash": payload.get("state_hash"),
    }
    return summary, problems


def run_oracle(
    xgc_exe: str | Path,
    *,
    seed_path: str | Path,
    out_dir: str | Path,
    keep_snapshot: bool = True,
) -> dict:
    """执行一次参考会话，写 oracle_expected.json / oracle_wire.jsonl / oracle_stderr.log。"""
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    wire = out / "oracle_wire.jsonl"
    if wire.exists():
        wire.unlink()
    client = MCPClient(
        [str(xgc_exe), "mcp", "stdio"],
        cwd=spec.REPO_ROOT,
        stderr_path=out / "oracle_stderr.log",
        wire_path=wire,
        label="oracle",
    )
    result: dict = {
        "oracle": "direct xgc MCP session (fresh process, no relay, not the independent executor)",
        "xgc_exe": str(xgc_exe),
        "seed_path": str(seed_path),
        "started_at": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "timings_ms": {},
        "problems": [],
        "business_call_count": 0,
    }
    try:
        init = client.initialize()
        result["server_info"] = (init["response"].get("result") or {}).get("serverInfo")
        # 载入预登记种子：oracle 自身要从同一初始态出发；这不算业务调用。
        load = client.call_tool("world_load", {"path": str(seed_path)})
        if load["is_error"]:
            raise RuntimeError(f"oracle 加载种子失败：{load['text']}")
        if (load["payload"] or {}).get("entities") != len(spec.SEED_IDS):
            raise RuntimeError(f"oracle 种子实体数异常：{load['payload']}")

        # 12 个业务调用：两笔计划 + 两次提交 + 10 页 + 200 行 + 6 读取 + 摘要 + 预览 + 回放 = 24
        calls: list[dict] = []

        def call(name: str, args: dict) -> dict:
            r = client.call_tool(name, args)
            calls.append({"tool": name, "arguments": args, "elapsed_ms": r["elapsed_ms"], "is_error": r["is_error"]})
            if r["is_error"]:
                raise RuntimeError(f"oracle 调用 {name} 失败：{r['text'][:500]}")
            return r

        spawn_plan = call("edit_plan", {"commands": spawn_commands()})
        spawn_plan_id = spawn_plan["payload"]["plan_id"]
        spawn_apply = call("edit_apply", {"plan_id": spawn_plan_id})
        result["spawn"] = {
            "plan_id": spawn_plan_id,
            "commit_count": len(spawn_commands()),
            "plan_valid": spawn_plan["payload"].get("valid"),
            "plan_ms": spawn_plan["elapsed_ms"],
            "apply_ms": spawn_apply["elapsed_ms"],
            "apply": spawn_apply["payload"],
        }
        edit_plan = call("edit_plan", {"commands": edit_commands()})
        edit_plan_id = edit_plan["payload"]["plan_id"]
        edit_apply = call("edit_apply", {"plan_id": edit_plan_id})
        result["edit"] = {
            "plan_id": edit_plan_id,
            "commit_count": len(edit_commands()),
            "plan_valid": edit_plan["payload"].get("valid"),
            "plan_ms": edit_plan["elapsed_ms"],
            "apply_ms": edit_apply["elapsed_ms"],
            "apply": edit_apply["payload"],
        }

        # 10 页列式查询（10,000 行 × 5 列 = 50,000 字段）
        pages = []
        total_cells = 0
        for offset in spec.PAGE_OFFSETS:
            r = call("world_query", query_args(offset, spec.PAGE_SIZE))
            payload = r["payload"]
            body = r["text"]
            decoded = decode_compact(payload)
            probs = validate_rows(decoded, offset, spec.PAGE_SIZE, len(spec.SEED_IDS) + len(spec.SPAWN_IDS))
            result["problems"].extend(probs)
            if payload.get("total") != 10000 or payload.get("revision") != spec.FINAL_REVISION:
                result["problems"].append(f"页 {offset} total/revision 不符：{payload.get('total')}/{payload.get('revision')}")
            if len(decoded) != spec.PAGE_SIZE:
                result["problems"].append(f"页 {offset} 行数={len(decoded)}")
            total_cells += sum(len(row) for row in decoded)
            pages.append(
                {
                    "offset": offset,
                    "limit": spec.PAGE_SIZE,
                    "rows": len(decoded),
                    "total": payload.get("total"),
                    "revision": payload.get("revision"),
                    "next_offset": payload.get("next_offset"),
                    "next_cursor": payload.get("next_cursor"),
                    "columns": payload.get("columns"),
                    "body_bytes": len(body.encode("utf-8")),
                    "body_sha256": sha256_text(body),
                    "row_sha256": sha256_text(canonical_json(decoded)),
                    "first_id": decoded[0]["id"] if decoded else None,
                    "last_id": decoded[-1]["id"] if decoded else None,
                    "elapsed_ms": r["elapsed_ms"],
                }
            )
        # 200 行样本（单独一次查询；正文 B 是旧 CUTOVER 的 5,973 B 对照点）
        r = call("world_query", query_args(0, spec.SAMPLE_LIMIT))
        sample_payload = r["payload"]
        sample_body = r["text"]
        sample_decoded = decode_compact(sample_payload)
        result["problems"].extend(validate_rows(sample_decoded, 0, spec.SAMPLE_LIMIT, 10000))
        sample = {
            "offset": 0,
            "limit": spec.SAMPLE_LIMIT,
            "rows": len(sample_decoded),
            "total": sample_payload.get("total"),
            "revision": sample_payload.get("revision"),
            "next_offset": sample_payload.get("next_offset"),
            "next_cursor": sample_payload.get("next_cursor"),
            "columns": sample_payload.get("columns"),
            "body_bytes": len(sample_body.encode("utf-8")),
            "body_sha256": sha256_text(sample_body),
            "row_sha256": sha256_text(canonical_json(sample_decoded)),
            "first_id": sample_decoded[0]["id"] if sample_decoded else None,
            "last_id": sample_decoded[-1]["id"] if sample_decoded else None,
            "elapsed_ms": r["elapsed_ms"],
        }
        if sample["rows"] != spec.SAMPLE_LIMIT:
            result["problems"].append(f"样本行数={sample['rows']} 期望 {spec.SAMPLE_LIMIT}")

        gets: dict[str, dict] = {}
        for eid in spec.WATCH_IDS:
            r = call("world_get", {"id": eid})
            ent = (r["payload"] or {}).get("entity")
            if ent is None:
                result["problems"].append(f"world_get {eid} 返回 entity=null")
                continue
            gets[str(eid)] = ent
            comps = {c["component"]: {f[0]: f[1] for f in c["fields"]} for c in ent.get("components", [])}
            exp = expected_row(eid)
            got_pos = comps.get(spec.COMP_TRANSFORM, {}).get("position", {}).get("value")
            got_scale = comps.get(spec.COMP_TRANSFORM, {}).get("scale", {}).get("value")
            got_name = comps.get(spec.COMP_NAME, {}).get("value", {}).get("value")
            got_vel = comps.get(spec.COMP_VELOCITY, {}).get("linear", {}).get("value")
            if not isinstance(got_pos, list) or not _close(_vec3(got_pos), exp["core.transform:position"]):
                result["problems"].append(f"get {eid} position={got_pos}")
            if not isinstance(got_scale, list) or not _close(_vec3(got_scale), [1.0, 1.0, 1.0]):
                result["problems"].append(f"get {eid} scale={got_scale}")
            if got_name != exp["core.name:value"]:
                result["problems"].append(f"get {eid} name={got_name!r}")
            if not isinstance(got_vel, list) or not _close(_vec3(got_vel), spec.VELOCITY_LINEAR):
                result["problems"].append(f"get {eid} velocity={got_vel}")

        digest_r = call("world_digest", {})
        digest = digest_r["payload"]
        if digest.get("entities") != 10000 or digest.get("revision") != spec.FINAL_REVISION:
            result["problems"].append(f"digest 不符：{digest}")

        sim_r = call("sim_run", sim_run_args())
        sim_payload = sim_r["payload"]
        sim_summary, sim_probs = validate_sim_trace(sim_payload, digest.get("state_hash", ""))
        result["problems"].extend(sim_probs)
        trace_id = sim_payload.get("trace_id")
        replay_r = call("sim_replay", {"trace_id": trace_id})
        replay_payload = replay_r["payload"]
        replay = {
            "source_trace_id": trace_id,
            "matched": replay_payload.get("matched"),
            "frames_run": replay_payload.get("frames_run"),
            "first_divergence": replay_payload.get("first_divergence"),
        }
        if replay["matched"] is not True or replay["frames_run"] != spec.PREVIEW_FRAMES or replay["first_divergence"] is not None:
            result["problems"].append(f"replay 不符：{replay}")

        # 额外取一次终态快照（非业务调用，不计 24）：全量核对 10,000 实体并证明 next_id。
        snap = client.call_tool("world_snapshot", {})
        if snap["is_error"]:
            result["problems"].append(f"oracle 快照失败：{snap['text'][:300]}")
            snap_summary, snap_probs = {}, []
        else:
            snap_summary, snap_probs = validate_final_snapshot(snap["payload"] or {})
            if keep_snapshot:
                (out / "oracle_final_snapshot.json").write_text(
                    json.dumps(snap["payload"], ensure_ascii=False), encoding="utf-8"
                )
        result["problems"].extend(snap_probs)

        result.update(
            {
                "finished_at": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
                "business_call_count": len(calls),
                "business_tools_used": {t: sum(1 for c in calls if c["tool"] == t) for t in spec.BUSINESS_TOOLS},
                "digest": digest,
                "pages": pages,
                "page_rows_total": sum(p["rows"] for p in pages),
                "page_cells_total": total_cells,
                "sample": sample,
                "gets": gets,
                "sim": sim_summary,
                "replay": replay,
                "final_snapshot": snap_summary,
                "timings_ms": {
                    "spawn_plan": result["spawn"]["plan_ms"],
                    "spawn_apply": result["spawn"]["apply_ms"],
                    "spawn_plan_plus_apply": result["spawn"]["plan_ms"] + result["spawn"]["apply_ms"],
                    "edit_plan": result["edit"]["plan_ms"],
                    "edit_apply": result["edit"]["apply_ms"],
                    "edit_plan_plus_apply": result["edit"]["plan_ms"] + result["edit"]["apply_ms"],
                    "pages": [p["elapsed_ms"] for p in pages],
                    "sample": sample["elapsed_ms"],
                    "gets": [r["elapsed_ms"] for r in client.wire_records if False],  # 占位，见下
                    "sim_run": sim_r["elapsed_ms"],
                    "sim_replay": replay_r["elapsed_ms"],
                },
            }
        )
        result["timings_ms"]["gets"] = []  # 如需可另记；主验收数字取执行者日志
        (out / "oracle_expected.json").write_text(
            json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8"
        )
        return result
    finally:
        try:
            client.close()
        except Exception:
            pass


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--xgc", default=str(spec.REPO_ROOT / "xgc" / "target" / "release" / "xgc.exe"))
    parser.add_argument("--seed", default=str(spec.SEED_PATH))
    parser.add_argument("--out", default=str(spec.REPO_ROOT / "tmp" / "xgc-m1-acceptance-r2" / "oracle"))
    args = parser.parse_args()
    res = run_oracle(args.xgc, seed_path=args.seed, out_dir=args.out)
    print(json.dumps({k: res[k] for k in ("business_call_count", "business_tools_used", "digest", "final_snapshot", "timings_ms")}, ensure_ascii=False, indent=2))
    print("page_body_bytes:", [p["body_bytes"] for p in res["pages"]], "sample_body_bytes:", res["sample"]["body_bytes"])
    print("sim:", {k: res["sim"][k] for k in ("frames_run", "checkpoint_count", "watch_count", "watch_values_per_id", "distinct_hashes")})
    print("problems:", res["problems"][:20], "count:", len(res["problems"]))
    return 0 if not res["problems"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
