#!/usr/bin/env python3
"""LanternHarbor 冻结 / 发布替换 / 回滚 / 篡改拒绝演练（纯 CPU，可复跑）。

前置：已由 `generate.py` 生成旧格式项目并经 `xgc migrate` 得到 XGC 项目
（`--migrated tmp/xgc-m6-real/<ts>/migrated/LanternHarbor`，只读复制到 `--work`）。
本脚本只写 `--work` 目录（默认 `tmp/xgc-m6-real/<ts>/drill/`），不覆盖历史回执、
不写仓库外位置、不改源项目。

演练内容（对应设计 §15.6 与任务书第 4 项）：
  1. 冻结前检查 + 冻结 v1：`xgc check` → `xgc pack` → 包清单 SHA-256 → 包回放
     （CPU，无 `--capture`）→ 冻结清单 `freeze-v1.{manifest.json,sha256}` + `frozen/package`。
  2. 候选 v2：复制项目并改一处 HUD 文案/日志（可观察差异）→ `xgc pack` 到候选目录
     → 回放验证 v2 生效。
  3. 发布 v2（替换现有稳定包）：`xgc pack v2-src <release>/package`（输出已存在，
     走 previous/marker/release 事务）→ 校验：旧包已回收、无 marker/previous 残留、
     回放输出为 v2。
  4. 回滚到 v1：用冻结产物 `frozen/package` 恢复 `<release>/package` → 回放 + 清单
     哈希 = 冻结值。
  5. 工具级自动恢复：模拟「发布中断在旧包已移出、新包未就位」状态（output 缺失、
     `.xgc-pack-previous-package` 带 `.xgc-pack-transaction` 标记），跑一次必然失败的
     `xgc pack`（源项目缺模型 → 依赖闭包失败）；`PackTarget::prepare/recover_locked`
     应先把 previous 换回 output，再报错；校验恢复后的包 = 冻结 v1 且可回放。
  6. 篡改拒绝：a) 包内改脚本字节（不更新 cook.json）→ 期望 `xgc-player` 拒绝；
     b) 包内改 XGCB 世界字节 → 期望 `xgc-player` 拒绝；c) 项目删掉被引用模型 →
     `xgc check` 非 0 并在 problems 里点名。
     原生插件授权不再演练：LanternHarbor 无原生插件（`--trust-native-plugin` 不适用）。
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
from datetime import datetime

V2_LOG_FROM = "Lighthouse: beacon lit! voyage complete"
V2_LOG_TO = "Lighthouse: beacon lit! voyage complete [v2]"
V2_HUD_FROM = "Voyage complete. The harbor is safe tonight."
V2_HUD_TO = "Voyage complete. The harbor is safe tonight. [v2]"
MARKER = ".xgc-pack-transaction"


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def manifest(package_dir):
    """返回 (files[{path,size,sha256}], aggregate_digest)。排除事务标记与锁。"""
    entries = []
    for root, dirs, files in os.walk(package_dir):
        dirs[:] = sorted(d for d in dirs if d != MARKER)
        for name in sorted(files):
            if name == ".xgc-pack.lock":
                continue
            full = os.path.join(root, name)
            rel = os.path.relpath(full, package_dir).replace(os.sep, "/")
            entries.append({"path": rel, "size": os.path.getsize(full), "sha256": sha256_file(full)})
    entries.sort(key=lambda e: e["path"])
    lines = "".join(f"{e['sha256']}  {e['path']}\n" for e in entries)
    return entries, hashlib.sha256(lines.encode("utf-8")).hexdigest()


def dir_state(package_dir):
    """输出目录状态：是否存在、是否带事务标记、同父目录是否有 previous 残留。"""
    parent = os.path.dirname(os.path.abspath(package_dir))
    name = os.path.basename(os.path.abspath(package_dir))
    previous = os.path.join(parent, f".xgc-pack-previous-{name}")
    return {
        "exists": os.path.isdir(package_dir),
        "marked": os.path.isdir(os.path.join(package_dir, MARKER)),
        "previous_exists": os.path.isdir(previous),
        "lock_exists": os.path.isfile(os.path.join(parent, ".xgc-pack.lock")),
    }


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--xgc", default="xgc/target/debug/xgc.exe")
    ap.add_argument("--player", default="xgc/target/debug/xgc-player.exe")
    ap.add_argument("--migrated", required=True, help="已迁移的 XGC 项目目录（只读）")
    ap.add_argument("--inputs", required=True, help="inputs/ 目录（含 voyage-895.input）")
    ap.add_argument("--work", required=True, help="演练输出目录（必须不存在，防覆盖历史回执）")
    args = ap.parse_args()

    if os.path.exists(args.work):
        raise SystemExit(f"work 目录已存在，拒绝覆盖历史回执：{args.work}")
    os.makedirs(args.work)
    logs = os.path.join(args.work, "logs")
    os.makedirs(logs)
    results = []
    seq = [0]

    def run(name, argv):
        seq[0] += 1
        log = os.path.join(logs, f"{seq[0]:02d}-{name}.log")
        t0 = datetime.now().strftime("%H:%M:%S")
        with open(log, "w", encoding="utf-8", errors="replace") as f:
            f.write("$ " + " ".join(argv) + "\n")
            # 子进程（Rust CLI / player）输出 UTF-8；显式指定 encoding，避免在默认 locale 非
            # UTF-8 的 Windows 上（若 stdout 走管道解码）把中文错误文本读成乱码。
            proc = subprocess.run(
                argv, stdout=f, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace"
            )
            f.write(f"\n[exit code: {proc.returncode}]\n")
        t1 = datetime.now().strftime("%H:%M:%S")
        with open(log, encoding="utf-8", errors="replace") as f:
            out = f.read()
        rec = {"step": name, "argv": argv, "exit": proc.returncode, "start": t0, "end": t1,
               "log": os.path.relpath(log, args.work), "output": out}
        results.append(rec)
        print(f"[{t0}-{t1}] {name} exit={proc.returncode} log={rec['log']}")
        return rec

    def replay(name, package_dir, frames=895):
        out_dir = os.path.join(args.work, "replays", name)
        os.makedirs(os.path.dirname(out_dir), exist_ok=True)
        rec = run(f"replay-{name}",
                  [args.player, package_dir, str(frames), "--replay", os.path.join(args.inputs, "voyage-895.input"), out_dir])
        trace = os.path.join(out_dir, "trace.txt")
        final_row = None
        if os.path.isfile(trace):
            with open(trace, encoding="utf-8") as f:
                rows = [ln.rstrip("\n").split("\t") for ln in f if ln.strip()]
            if len(rows) > 1:
                final_row = rows[-1]
        return {
            "exit": rec["exit"],
            "out_dir": os.path.relpath(out_dir, args.work),
            "trace_sha256": sha256_file(trace) if os.path.isfile(trace) else None,
            "final_row": final_row,
            "stdout_tail": [ln for ln in rec["output"].splitlines()
                            if ln.startswith("[lua]") or ln.startswith("xgc-player:")][-5:],
            "v2_marker": "[v2]" in rec["output"],
        }

    def snapshot(name, package_dir):
        files, digest = manifest(package_dir)
        snap = {"files": files, "aggregate_sha256": digest, "file_count": len(files)}
        path = os.path.join(args.work, f"{name}.manifest.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump(snap, f, ensure_ascii=False, indent=2)
            f.write("\n")
        with open(os.path.join(args.work, f"{name}.sha256"), "w", encoding="utf-8") as f:
            for e in files:
                f.write(f"{e['sha256']}  {e['path']}\n")
            f.write(f"{digest}  <aggregate:{name}>\n")
        return {"file_count": len(files), "aggregate_sha256": digest,
                "manifest": os.path.basename(path), "sha256": f"{name}.sha256"}

    def copy_package(src, dst):
        shutil.copytree(src, dst)

    def replace_dir(new_src, dst):
        """用 new_src 的一份拷贝替换 dst 目录（回滚/状态模拟用，非 xgc 工具行为）。"""
        tmp = dst + ".replacing"
        if os.path.exists(tmp):
            shutil.rmtree(tmp)
        shutil.copytree(new_src, tmp)
        if os.path.exists(dst):
            shutil.rmtree(dst)
        os.rename(tmp, dst)

    summary = {"assertions": {}, "steps": [], "notes": []}

    def check_assert(key, cond, detail):
        summary["assertions"][key] = {"pass": bool(cond), "detail": detail}
        print(f"  ASSERT {key}: {'PASS' if cond else 'FAIL'} — {detail}")
        return bool(cond)

    migrated = os.path.abspath(args.migrated)
    inputs = os.path.abspath(args.inputs)
    src_v1 = os.path.join(args.work, "source-v1")
    shutil.copytree(migrated, src_v1)
    release_parent = os.path.join(args.work, "release")
    os.makedirs(release_parent)
    release_pkg = os.path.join(release_parent, "package")

    # ---------- 1) 冻结前检查 + 冻结 v1 ----------
    check = run("freeze-check-v1", [args.xgc, "check", src_v1])
    pack = run("freeze-pack-v1", [args.xgc, "pack", src_v1, release_pkg])
    freeze_manifest = snapshot("freeze-v1", release_pkg)
    frozen_copy = os.path.join(args.work, "frozen", "package")
    copy_package(release_pkg, frozen_copy)  # 冻结产物独立保存，供回滚
    replay_v1 = replay("v1", release_pkg)
    summary["freeze_v1"] = {
        "check_exit": check["exit"], "pack_exit": pack["exit"],
        "file_count": freeze_manifest["file_count"],
        "aggregate_sha256": freeze_manifest["aggregate_sha256"],
        "manifest": freeze_manifest["manifest"], "sha256": freeze_manifest["sha256"],
        "frozen_copy": "frozen/package", "state": dir_state(release_pkg), "replay": replay_v1,
    }
    ok = check_assert("freeze_check_exit0", check["exit"] == 0, f"xgc check exit={check['exit']}")
    ok &= check_assert("freeze_pack_exit0", pack["exit"] == 0, f"xgc pack exit={pack['exit']}")
    ok &= check_assert("freeze_replay_exit0", replay_v1["exit"] == 0 and not replay_v1["v2_marker"],
                       f"player exit={replay_v1['exit']} trace={replay_v1['trace_sha256']}")
    if not ok:
        raise SystemExit("冻结 v1 失败，后续不执行")

    # ---------- 2) 候选 v2 ----------
    src_v2 = os.path.join(args.work, "source-v2")
    shutil.copytree(src_v1, src_v2)
    lu = os.path.join(src_v2, "Scripts", "lighthouse.lua")
    with open(lu, encoding="utf-8") as f:
        lua = f.read()
    assert V2_LOG_FROM in lua and V2_HUD_FROM in lua, "v2 编辑锚点未找到（脚本已变更？）"
    lua = lua.replace(V2_LOG_FROM, V2_LOG_TO).replace(V2_HUD_FROM, V2_HUD_TO)
    with open(lu, "w", encoding="utf-8", newline="\n") as f:
        f.write(lua)
    candidate_pkg = os.path.join(args.work, "candidate-v2", "package")
    pack_v2 = run("pack-v2-candidate", [args.xgc, "pack", src_v2, candidate_pkg])
    cand_manifest = snapshot("candidate-v2", candidate_pkg)
    replay_v2_cand = replay("v2-candidate", candidate_pkg)
    summary["candidate_v2"] = {
        "pack_exit": pack_v2["exit"], "changed_file": "Scripts/lighthouse.lua",
        "file_count": cand_manifest["file_count"], "aggregate_sha256": cand_manifest["aggregate_sha256"],
        "replay": replay_v2_cand,
    }
    check_assert("candidate_pack_exit0", pack_v2["exit"] == 0, f"xgc pack exit={pack_v2['exit']}")
    check_assert("candidate_replay_v2_visible", replay_v2_cand["exit"] == 0 and replay_v2_cand["v2_marker"],
                 f"player exit={replay_v2_cand['exit']} v2_marker={replay_v2_cand['v2_marker']}")

    # ---------- 3) 发布 v2：替换现有稳定输出 ----------
    pack_release = run("release-v2-replace", [args.xgc, "pack", src_v2, release_pkg])
    rel_v2_manifest = snapshot("release-v2", release_pkg)
    rel_v2_state = dir_state(release_pkg)
    replay_v2 = replay("v2-released", release_pkg)
    diff_from_v1 = rel_v2_manifest["aggregate_sha256"] != freeze_manifest["aggregate_sha256"]
    summary["release_v2"] = {
        "pack_exit": pack_release["exit"],
        "file_count": rel_v2_manifest["file_count"],
        "aggregate_sha256": rel_v2_manifest["aggregate_sha256"],
        "differs_from_freeze_v1": diff_from_v1,
        "state_after": rel_v2_state,
        "replay": replay_v2,
    }
    check_assert("release_v2_pack_exit0", pack_release["exit"] == 0, f"xgc pack exit={pack_release['exit']}")
    check_assert("release_v2_replaced_old",
                 rel_v2_state["exists"] and not rel_v2_state["previous_exists"] and not rel_v2_state["marked"],
                 f"state={rel_v2_state}")
    check_assert("release_v2_replay_exit0_v2", replay_v2["exit"] == 0 and replay_v2["v2_marker"] and diff_from_v1,
                 f"exit={replay_v2['exit']} v2_marker={replay_v2['v2_marker']} digest_diff={diff_from_v1}")

    # ---------- 4) 回滚到 v1（恢复冻结产物） ----------
    replace_dir(frozen_copy, release_pkg)
    rb_manifest = snapshot("rollback-v1", release_pkg)
    rb_state = dir_state(release_pkg)
    replay_rb = replay("v1-rollback", release_pkg)
    summary["rollback_v1"] = {
        "restored_from": "frozen/package",
        "file_count": rb_manifest["file_count"],
        "aggregate_sha256": rb_manifest["aggregate_sha256"],
        "state_after": rb_state,
        "replay": replay_rb,
    }
    check_assert("rollback_manifest_matches_freeze",
                 rb_manifest["aggregate_sha256"] == freeze_manifest["aggregate_sha256"],
                 f"rollback={rb_manifest['aggregate_sha256']} freeze={freeze_manifest['aggregate_sha256']}")
    check_assert("rollback_replay_v1",
                 replay_rb["exit"] == 0 and not replay_rb["v2_marker"]
                 and replay_rb["trace_sha256"] == replay_v1["trace_sha256"],
                 f"exit={replay_rb['exit']} v2_marker={replay_rb['v2_marker']} "
                 f"trace==freeze:{replay_rb['trace_sha256'] == replay_v1['trace_sha256']}")

    # ---------- 5) 工具级自动恢复（模拟发布中断） ----------
    previous = os.path.join(release_parent, ".xgc-pack-previous-package")
    os.rename(release_pkg, previous)
    os.makedirs(os.path.join(previous, MARKER))
    interrupted_state = dir_state(release_pkg)
    src_broken = os.path.join(args.work, "source-broken")
    shutil.copytree(src_v1, src_broken)
    missing_model = os.path.join(src_broken, "Resources", "Models", "boat.glb")
    os.remove(missing_model)
    broken_pack = run("recovery-broken-pack", [args.xgc, "pack", src_broken, release_pkg])
    recovered_state = dir_state(release_pkg)
    recovered_manifest = snapshot("recovered-v1", release_pkg) if recovered_state["exists"] else None
    replay_recovered = replay("v1-recovered", release_pkg) if recovered_state["exists"] else None
    summary["recovery"] = {
        "simulated_interrupted_state": interrupted_state,
        "broken_source_missing": "Resources/Models/boat.glb",
        "broken_pack_exit": broken_pack["exit"],
        "broken_pack_output_tail": [ln for ln in broken_pack["output"].strip().splitlines()
                                    if ln and not ln.startswith("$ ") and not ln.startswith("[exit code")][-3:],
        "state_after": recovered_state,
        "aggregate_sha256": recovered_manifest["aggregate_sha256"] if recovered_manifest else None,
        "replay": replay_recovered,
    }
    check_assert("recovery_requires_failure", broken_pack["exit"] != 0,
                 f"broken pack exit={broken_pack['exit']} (期望非 0)")
    check_assert("recovery_restores_previous",
                 recovered_state["exists"] and not recovered_state["previous_exists"] and not recovered_state["marked"]
                 and recovered_manifest is not None
                 and recovered_manifest["aggregate_sha256"] == freeze_manifest["aggregate_sha256"],
                 f"state={recovered_state} digest==freeze:"
                 f"{recovered_manifest is not None and recovered_manifest['aggregate_sha256'] == freeze_manifest['aggregate_sha256']}")
    check_assert("recovery_replay_v1",
                 replay_recovered is not None and replay_recovered["exit"] == 0 and not replay_recovered["v2_marker"],
                 f"exit={replay_recovered['exit'] if replay_recovered else None}")

    # ---------- 6) 篡改拒绝 ----------
    tamper_dir = os.path.join(args.work, "tamper")
    os.makedirs(tamper_dir)

    # 6a) 包内脚本被改：不更新 cook.json
    bad_script = os.path.join(tamper_dir, "package-bad-script")
    shutil.copytree(release_pkg, bad_script)
    with open(os.path.join(bad_script, "Scripts", "bob.lua"), "a", encoding="utf-8", newline="\n") as f:
        f.write("\n-- tampered by m6-real drill\n")
    t_script = run("tamper-script-replay", [args.player, bad_script, "895", "--replay",
                                            os.path.join(inputs, "voyage-895.input"), os.path.join(tamper_dir, "out-script")])
    # 6b) 包内 XGCB 世界被改
    bad_world = os.path.join(tamper_dir, "package-bad-world")
    shutil.copytree(release_pkg, bad_world)
    world = os.path.join(bad_world, "Worlds", "scenes", "harbor.xgcb")
    with open(world, "ab") as f:
        f.write(b"\x00tampered")
    t_world = run("tamper-world-replay", [args.player, bad_world, "895", "--replay",
                                          os.path.join(inputs, "voyage-895.input"), os.path.join(tamper_dir, "out-world")])
    # 6c) 项目删模型后 xgc check
    bad_project = os.path.join(tamper_dir, "project-missing-model")
    shutil.copytree(src_v1, bad_project)
    os.remove(os.path.join(bad_project, "Resources", "Models", "lantern.glb"))
    t_check = run("tamper-project-check", [args.xgc, "check", bad_project])
    summary["tamper"] = {
        "a_script_modified": {"exit": t_script["exit"], "output_tail": t_script["output"].strip().splitlines()[-4:]},
        "b_world_modified": {"exit": t_world["exit"], "output_tail": t_world["output"].strip().splitlines()[-4:]},
        "c_project_missing_model": {"exit": t_check["exit"], "output_tail": t_check["output"].strip().splitlines()[-6:]},
    }
    check_assert("tamper_script_rejected", t_script["exit"] != 0, f"player exit={t_script['exit']}")
    check_assert("tamper_world_rejected", t_world["exit"] != 0, f"player exit={t_world['exit']}")
    check_assert("tamper_project_check_nonzero", t_check["exit"] != 0, f"xgc check exit={t_check['exit']}")

    # 汇总
    summary["steps"] = [{"step": r["step"], "exit": r["exit"], "start": r["start"], "end": r["end"],
                         "log": r["log"]} for r in results]
    summary["all_assertions_pass"] = all(a["pass"] for a in summary["assertions"].values())
    out_path = os.path.join(args.work, "drill-summary.json")
    with open(out_path, "w", encoding="utf-8") as f:
        json.dump(summary, f, ensure_ascii=False, indent=2)
        f.write("\n")
    print(f"\nsummary -> {out_path}")
    print(f"all_assertions_pass = {summary['all_assertions_pass']}")
    return 0 if summary["all_assertions_pass"] else 1


if __name__ == "__main__":
    sys.exit(main())
