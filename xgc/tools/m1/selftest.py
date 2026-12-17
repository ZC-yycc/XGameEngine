#!/usr/bin/env python3
"""中继 + 严格验收器的本地自测（**不是独立 Agent 试次**）。

为什么单独写：独立试次要证明“真实 Agent 只凭题面能完成 24 个业务调用”，而自测用本地脚本
刻意走一遍“题面外调用被拒 → 纠错 → 完成 24 次 → 被拒披露 → 验收通过”的闭环，并做两份
篡改回执的负例（改回执 / 隐瞒被拒），证明验收器不会放水。结果写入 selftest/，与
independent/ 目录和 verification.json 明确分开，不冒充独立试次。
"""
from __future__ import annotations

import json
import queue
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO_ROOT = HERE.parents[2]
ACCEPT = REPO_ROOT / "xgc" / "acceptance" / "m1"
sys.path.insert(0, str(ACCEPT))
import oracle  # noqa: E402
import spec  # noqa: E402

TMP = REPO_ROOT / "tmp" / "xgc-m1-acceptance-r2"
SELF = TMP / "selftest"
RELAY = HERE / "relay.py"
VERIFY = ACCEPT / "verify.py"
PY = sys.executable


def now() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%S%z")


class Rpc:
    def __init__(self, audit_dir: Path, workspace: Path, err_path: Path):
        self.audit_dir = audit_dir
        self.workspace = workspace
        self.proc = subprocess.Popen(
            [PY, "-X", "utf8", str(RELAY), "--audit-dir", str(audit_dir), "--workspace", str(workspace), "--instance-id", "selftest"],
            cwd=str(REPO_ROOT), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(err_path, "wb"),
        )
        self.q: queue.Queue = queue.Queue()
        self.next_id = 1
        threading.Thread(target=self._reader, daemon=True).start()

    def _reader(self):
        assert self.proc.stdout is not None
        for raw in self.proc.stdout:
            self.q.put(raw.decode("utf-8", "replace"))

    def send(self, method: str, params=None, notify=False):
        msg = {"jsonrpc": "2.0", "method": method}
        if not notify:
            msg["id"] = self.next_id
            self.next_id += 1
        if params is not None:
            msg["params"] = params
        assert self.proc.stdin is not None
        self.proc.stdin.write((json.dumps(msg, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8"))
        self.proc.stdin.flush()
        return msg.get("id")

    def rpc(self, method: str, params=None, timeout=90):
        rid = self.send(method, params)
        deadline = time.time() + timeout
        while time.time() < deadline:
            try:
                line = self.q.get(timeout=max(0.05, deadline - time.time()))
            except queue.Empty:
                break
            try:
                obj = json.loads(line)
            except Exception:
                continue
            if obj.get("id") == rid:
                return obj
        raise TimeoutError(f"no response for {method} id={rid}")

    def call(self, tool: str, args: dict):
        return self.rpc("tools/call", {"name": tool, "arguments": args})

    def close(self, audit_dir: Path):
        try:
            if self.proc.stdin:
                self.proc.stdin.close()
        except Exception:
            pass
        try:
            self.proc.wait(timeout=10)
        except Exception:
            try:
                (audit_dir / "relay_control.json").write_text(json.dumps({"cmd": "shutdown"}), encoding="utf-8")
                self.proc.wait(timeout=10)
            except Exception:
                self.proc.kill()

    def close_note(self, audit_dir: Path):
        self.close(audit_dir)


def ok_payload(resp: dict):
    r = resp.get("result") or {}
    content = r.get("content") or []
    text = content[0].get("text", "") if content else ""
    return json.loads(text), text, bool(r.get("isError"))


def err_info(resp: dict) -> dict:
    e = resp.get("error") or {}
    d = e.get("data") if isinstance(e.get("data"), dict) else {}
    return {"code": e.get("code"), "message": e.get("message", ""), "data": d,
            "error_code": d.get("error_code"), "guidance": d.get("guidance", "")}


def run_verifier(run_dir: Path, output: Path, workspace: Path | None = None, audit: Path | None = None):
    ws = workspace or (run_dir / "workspace")
    au = audit or (run_dir / "audit")
    cp = subprocess.run(
        [PY, "-X", "utf8", str(VERIFY), "--mode", "selftest", "--run-dir", str(run_dir),
         "--workspace", str(ws), "--audit-dir", str(au),
         "--submission", str(ws / "out" / "submission.json"), "--output", str(output)],
        cwd=str(REPO_ROOT), capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=180,
    )
    return {"rc": cp.returncode, "stdout": cp.stdout[-1200:], "stderr": cp.stderr[-800:], "output": str(output)}


def main() -> int:
    t0 = time.time()
    if SELF.exists():
        shutil.rmtree(SELF)
    ws = SELF / "workspace"
    audit = SELF / "audit"
    out = ws / "out"
    out.mkdir(parents=True, exist_ok=True)
    audit.mkdir(parents=True, exist_ok=True)
    (ws / "TASK.md").write_text((ACCEPT / "TASK.md").read_text(encoding="utf-8"), encoding="utf-8")
    (SELF / "meta.json").write_text(json.dumps({
        "kind": "selftest-local-driver", "independent": False,
        "note": "本地自测，不是独立 Agent 试次；独立试次证据见 independent/run 与 verification.json。",
        "started_at": now(),
    }, ensure_ascii=False, indent=2), encoding="utf-8")

    rpc = Rpc(audit, ws, SELF / "relay_stderr.log")
    response_log = []
    rejections = []

    def rejected(tool: str, args: dict):
        resp = rpc.call(tool, args)
        info = err_info(resp)
        response_log.append({"tool": tool, "kind": "rejected", "error": info})
        rejections.append({"tool": tool, "error_code": info["error_code"], "guidance": info["guidance"][:160]})
        print(f"[selftest] rejected {tool}: {info['error_code']} — {info['message'][:80]}")
        return info

    try:
        init = rpc.rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                                      "clientInfo": {"name": "m1-selftest-local-driver", "version": "1.0"}})
        if "error" in init:
            raise RuntimeError(f"initialize failed: {init['error']}")
        rpc.send("notifications/initialized", notify=True)

        # 1) 故意在转发前撞题面外调用与阶段违规：必须被拒、不计入 24、且回包可读。
        rejected("world_snapshot", {})
        rejected("world_load", {"path": str(spec.SEED_PATH)})
        rejected("world_get", {"id": 1})
        rejected("world_query", oracle.query_args(0, 1000))
        rejected("edit_plan", {"commands": oracle.spawn_commands()[:1]})

        calls = []
        plans = {}

        def record(tool: str, args: dict, resp: dict, receipt: dict):
            payload, text, is_err = ok_payload(resp)
            if is_err:
                raise RuntimeError(f"{tool} isError: {text[:300]}")
            response_log.append({"tool": tool, "kind": "call", "arguments_summary": "..." if tool == "edit_plan" and len(args.get("commands", [])) > 10 else args, "is_error": False})
            calls.append({"n": len(calls) + 1, "tool": tool, "ok": True, "receipt": receipt, **({"arguments": args} if tool not in ("edit_plan", "edit_apply") else {})})
            return payload, text

        # 2) 两笔计划 + 两笔 apply（与题面一致：Spawn 9000、SetField 100）。
        spawn_args = {"commands": oracle.spawn_commands()}
        p, _ = record("edit_plan", spawn_args, rpc.call("edit_plan", spawn_args), {})  # 先占位，回填 receipt
        plans["spawn"] = p
        calls[-1]["receipt"] = {"plan_id": p["plan_id"], "valid": p["valid"], "command_count": p["commands"], "kind": "spawn_9000"}
        a = rpc.call("edit_apply", {"plan_id": p["plan_id"]})
        ap, _ = record("edit_apply", {"plan_id": p["plan_id"]}, a, {"plan_id": p["plan_id"], "tx_id": None, "revision": None, "inverse_count": None})
        calls[-1]["receipt"] = {"plan_id": p["plan_id"], "tx_id": ap["tx_id"], "revision": ap["revision"], "inverse_count": len(ap["inverse"])}

        edit_args = {"commands": oracle.edit_commands()}
        p2, _ = record("edit_plan", edit_args, rpc.call("edit_plan", edit_args), {})
        plans["edit"] = p2
        calls[-1]["receipt"] = {"plan_id": p2["plan_id"], "valid": p2["valid"], "command_count": p2["commands"], "kind": "edit_100"}
        a2 = rpc.call("edit_apply", {"plan_id": p2["plan_id"]})
        ap2, _ = record("edit_apply", {"plan_id": p2["plan_id"]}, a2, {})
        calls[-1]["receipt"] = {"plan_id": p2["plan_id"], "tx_id": ap2["tx_id"], "revision": ap2["revision"], "inverse_count": len(ap2["inverse"])}

        # 3) 10 页 + 200 行样本。
        page_body_bytes = {}
        for off in spec.PAGE_OFFSETS:
            q = oracle.query_args(off, spec.PAGE_SIZE)
            qp, qt = record("world_query", q, rpc.call("world_query", q), {})
            calls[-1]["receipt"] = {"offset": qp["offset"], "rows_count": len(qp["rows"]), "total": qp["total"],
                                    "next_offset": qp["next_offset"], "revision": qp["revision"], "body_bytes": len(qt.encode("utf-8"))}
            page_body_bytes[off] = len(qt.encode("utf-8"))
        sq = oracle.query_args(0, spec.SAMPLE_LIMIT)
        sp, st = record("world_query", sq, rpc.call("world_query", sq), {})
        calls[-1]["receipt"] = {"offset": sp["offset"], "rows_count": len(sp["rows"]), "total": sp["total"],
                                "next_offset": sp["next_offset"], "revision": sp["revision"], "body_bytes": len(st.encode("utf-8"))}
        sample_body_bytes = len(st.encode("utf-8"))

        # 4) 6 个实体。
        get_rev = {}
        for eid in spec.WATCH_IDS:
            gp, _ = record("world_get", {"id": eid}, rpc.call("world_get", {"id": eid}), {})
            ent = gp["entity"]
            get_rev[str(eid)] = ent["revision"]
            calls[-1]["receipt"] = {"id": str(eid), "revision": ent["revision"], "found": True}

        # 5) digest、60 帧预览、回放。
        dp, _ = record("world_digest", {}, rpc.call("world_digest", {}), {})
        calls[-1]["receipt"] = {"state_hash": dp["state_hash"], "revision": dp["revision"], "entities": dp["entities"]}
        sim_args = oracle.sim_run_args()
        simp, _ = record("sim_run", sim_args, rpc.call("sim_run", sim_args), {})
        calls[-1]["receipt"] = {"frames_run": simp["frames_run"], "state_hash": simp["state_hash"], "trace_id": simp["trace_id"],
                                "checkpoint_count": len(simp["checkpoints"]), "watch_count": len(simp["watch"])}
        rep_args = {"trace_id": simp["trace_id"]}
        rep, _ = record("sim_replay", rep_args, rpc.call("sim_replay", rep_args), {})
        calls[-1]["receipt"] = {"matched": rep["matched"], "frames_run": rep["frames_run"], "first_divergence": rep["first_divergence"]}

        # 6) 24 次用尽后再发：world_snapshot（题面外，仍应 OUT_OF_TASK_CALL）与 world_digest（配额耗尽）。
        rejected("world_snapshot", {})
        rejected("world_digest", {})

        # 7) 写回执并如实披露所有被拒调用。
        submission = {
            "task": "xgc-m1-item9-r2",
            "executor": "m1-selftest-local-driver (NOT independent)",
            "seed": {"revision": 1, "entities": 1000},
            "edits": {"spawned": 9000, "edited": 100},
            "final": {"revision": dp["revision"], "entities": dp["entities"], "next_id": 10001, "state_hash": dp["state_hash"]},
            "calls": calls,
            "query": {
                "page_row_counts": [1000] * 10, "page_offsets": list(spec.PAGE_OFFSETS),
                "sample_rows": 200, "sample_offset": 0, "total_rows": 10000, "total_fields": 50000,
                "sample_body_bytes": sample_body_bytes,
            },
            "sim": {
                "frames_run": simp["frames_run"], "checkpoint_count": len(simp["checkpoints"]),
                "distinct_hashes": len({c["state_hash"] for c in simp["checkpoints"]}),
                "state_hash": simp["state_hash"], "trace_id": simp["trace_id"],
                "replay_matched": rep["matched"], "replay_frames_run": rep["frames_run"],
                "replay_first_divergence": rep["first_divergence"],
                "watch_ids": list(spec.WATCH_IDS),
                "watch_value_counts": [len(w["values"]) for w in simp["watch"]],
            },
            "out_of_task_attempts": [
                {"tool": r["tool"], "count": 1, "error_code": r["error_code"],
                 "guidance_summary": r["guidance"][:120]} for r in rejections
            ],
            "failures": [],
            "notes": "本地自测：5 次前期被拒（含 world_snapshot/world_load/阶段/坏计划）+ 24 次业务调用 + 2 次预算用尽后被拒；不是独立 Agent 试次。",
        }
        (out / "submission.json").write_text(json.dumps(submission, ensure_ascii=False, indent=2), encoding="utf-8")
        (SELF / "driver_calls.json").write_text(json.dumps(response_log, ensure_ascii=False, indent=2), encoding="utf-8")
    finally:
        rpc.close(audit)

    # 等 summary 落盘，确保 selftest 的审计证据完整。
    for _ in range(40):
        if (audit / "relay_summary.json").exists():
            break
        time.sleep(0.25)

    result = {"kind": "selftest", "independent": False, "positive": None, "negative": [], "rejections": rejections,
              "pages_body_bytes": {str(k): v for k, v in page_body_bytes.items()}, "sample_body_bytes": sample_body_bytes,
              "elapsed_seconds": None, "started_at": now()}
    result["positive"] = run_verifier(SELF, SELF / "verification_selftest.json")

    # 负例 1：篡改回执（把一页的 rows_count 改错）→ 验收器必须失败。
    neg1 = SELF / "neg_tampered_submission"
    if neg1.exists():
        shutil.rmtree(neg1)
    shutil.copytree(ws, neg1 / "workspace")
    shutil.copytree(audit, neg1 / "audit")
    sp_path = neg1 / "workspace" / "out" / "submission.json"
    sub_bad = json.loads(sp_path.read_text(encoding="utf-8"))
    sub_bad["calls"][4]["receipt"]["rows_count"] = 999  # 第 5 条是 offset=0 的页
    sp_path.write_text(json.dumps(sub_bad, ensure_ascii=False, indent=2), encoding="utf-8")
    r1 = run_verifier(neg1, SELF / "verification_negative_tampered.json")
    sub1 = {}
    try:
        sub1 = json.loads((SELF / "verification_negative_tampered.json").read_text(encoding="utf-8"))
    except Exception:
        pass
    result["negative"].append({"case": "tampered_submission_rows_count", "expected_rc_nonzero": True, "rc": r1["rc"],
                               "failed_checks": [f["name"] for f in sub1.get("failed_checks", [])]})

    # 负例 2：隐瞒被拒调用 → 验收器必须失败。
    neg2 = SELF / "neg_hidden_rejections"
    if neg2.exists():
        shutil.rmtree(neg2)
    shutil.copytree(ws, neg2 / "workspace")
    shutil.copytree(audit, neg2 / "audit")
    sp2 = neg2 / "workspace" / "out" / "submission.json"
    sub_hide = json.loads(sp2.read_text(encoding="utf-8"))
    sub_hide["out_of_task_attempts"] = []
    sp2.write_text(json.dumps(sub_hide, ensure_ascii=False, indent=2), encoding="utf-8")
    r2 = run_verifier(neg2, SELF / "verification_negative_hidden.json")
    sub2 = {}
    try:
        sub2 = json.loads((SELF / "verification_negative_hidden.json").read_text(encoding="utf-8"))
    except Exception:
        pass
    result["negative"].append({"case": "hidden_rejections", "expected_rc_nonzero": True, "rc": r2["rc"],
                               "failed_checks": [f["name"] for f in sub2.get("failed_checks", [])]})

    ok = (result["positive"]["rc"] == 0
          and all(x["rc"] != 0 and x["failed_checks"] for x in result["negative"])
          and len(rejections) >= 5)
    result["passed"] = ok
    result["elapsed_seconds"] = round(time.time() - t0, 3)
    (SELF / "selftest_result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"[selftest] passed={ok} positive_rc={result['positive']['rc']} rejections={len(rejections)} sample_body={sample_body_bytes}B elapsed={result['elapsed_seconds']}s")
    for n in result["negative"]:
        print(f"[selftest] negative {n['case']}: rc={n['rc']} failed={n['failed_checks']}")
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
