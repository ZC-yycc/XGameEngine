"""从同一原生项目运行编辑命令、MCP 和 JSON-RPC 的两轮结构 Apply、整树 Revert 和父子变换。输出目录必须是新目录。"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
XGC = ROOT / "xgc"
CLI = Path(os.environ.get("CARGO_TARGET_DIR", XGC / "target")) / "debug/xgc.exe"
SCENE = "scenes/showcase.json"
ASSET = "Prefabs/Pillar.prefab.json"
FILES = [SCENE, ASSET, ASSET + ".meta", "project.xgc"]
SPINNER = 2147483649


def digests(project):
    return {name: hashlib.sha256((project / name).read_bytes()).hexdigest() for name in FILES}


def run(out, name, args, **env):
    result = subprocess.run(args, cwd=XGC, env={**os.environ, **env}, capture_output=True,
                            encoding="utf-8", errors="replace", timeout=900)
    (out / (name + ".log")).write_text(result.stdout + result.stderr, encoding="utf-8")
    assert result.returncode == 0, (name, result.stdout, result.stderr)
    return result.stdout


def edit(out, name, **env):
    log = run(out, name, ["cargo", "test", "--locked", "--offline", "-p", "xgc-editor",
                          "--test", "prefab_apply", "--", "--ignored", "--exact", name, "--nocapture"], **env)
    assert "1 passed; 0 failed" in log and name in log, log


def commands():
    def add(component, name, kind, value):
        fields = [[name, {"kind": kind, "value": value}]]
        return {"AddComponent": {"entity": "40", "component": {"component": component, "fields": fields}}}

    def paths(*names):
        value = [{"kind": "string", "value": "Scripts/" + name + ".lua"} for name in names]
        return {"SetField": {"entity": "40", "component": 769, "field": "paths",
                             "value": {"kind": "list", "value": value}}}

    yield [add(258, "linear", "vec3", [0, 0, 0]), add(SPINNER, "speed", "f64", 75.0),
           add(769, "paths", "list", []), paths("Spinner")]
    yield [paths("Spinner", "Jumper"),
           {"RemoveComponent": {"entity": "40", "component": 258}},
           {"RemoveComponent": {"entity": "40", "component": SPINNER}}]


@contextmanager
def session(project, mode):
    argv = [CLI, mode, "--project", project / "project.xgc"]
    with (project.parent / (mode + ".jsonl")).open("w", encoding="utf-8") as wire, \
            subprocess.Popen(argv, cwd=XGC, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                             encoding="utf-8") as proc:
        step = 0

        def rpc(method, args):
            nonlocal step
            step += 1
            request = json.dumps(dict(jsonrpc="2.0", id=step, method=method, params=args))
            print(request, file=wire)
            print(request, file=proc.stdin, flush=True)
            line = proc.stdout.readline()
            wire.write(line)
            data = json.loads(line)
            assert data["id"] == step and "error" not in data, data
            return data["result"]

        def call(method, **params):
            if mode == "serve":
                return rpc(method, params)
            reply = rpc("tools/call", {"name": method.replace(".", "_"), "arguments": params})
            assert not reply["isError"], reply
            return json.loads(reply["content"][0]["text"])

        if mode == "mcp":
            rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                               "clientInfo": {"name": "m3-apply", "version": "1"}})
            print('{"jsonrpc":"2.0","method":"notifications/initialized"}', file=proc.stdin, flush=True)
            names = [item["name"] for item in rpc("tools/list", {})["tools"]]
            assert "edit_plan_prefab_apply" in names
        else:
            names = call("engine.describe")["methods"]
            assert "edit.plan_prefab_apply" in names
        try:
            yield call, names
        finally:
            proc.stdin.close()
            assert proc.wait(timeout=30) == 0


def protocol(project, mode):
    with session(project, mode) as (call, names):
        scene = str(project / SCENE)
        loaded = call("world.load", path=scene)
        assert loaded == {"entities": 27, "revision": 1, "next_entity_id": "42"}, loaded
        proofs = []
        revision = 1
        for number, edits in enumerate(commands(), 1):
            before = digests(project)
            for command in edits:
                plan = call("edit.plan", commands=[command])
                assert plan["valid"] and plan["base_revision"] == revision, plan
                result = call("edit.apply", plan_id=plan["plan_id"], base_revision=revision)
                revision += 1
                assert result["revision"] == revision
            assert call("world.validate")["valid"]
            plan = call("edit.plan_prefab_apply", entity="40")
            assert plan["valid"] and plan["base_revision"] == revision
            preview, = plan["preview"]
            assert preview["asset"] == ASSET and not preview["variant"]
            assert not preview["writes_manifest"] and preview["scene_writes"] == []
            rows = preview["changes"]
            action = "add_component" if number == 1 else "remove_component"
            assert any(row["kind"] == action and row["component"] == "core.velocity"
                       and row["source_id"] == "37" for row in rows), rows
            if number == 2:
                paths, = [r for r in rows if r.get("path") == "paths"]
                assert paths["before"]["value"] == paths["after"]["value"][:1]
                assert paths["after"]["value"][1]["value"] == "Scripts/Jumper.lua"
            assert digests(project) == before
            params = dict(plan_id=plan["plan_id"], base_revision=revision, idempotency_key=f"pillar-{number}")
            receipt = call("edit.apply", **params)
            assert receipt["prefab"]["members"] == 3 and receipt["tx_id"] is None
            after = digests(project)
            assert [k for k in FILES if before[k] != after[k]] == [ASSET]
            assert call("edit.apply", **params) == receipt and digests(project) == after
            assert call("world.save", path=scene)["revision"] == revision
            saved = digests(project)
            assert [k for k in FILES if saved[k] != after[k]] == [SCENE]
            proofs.append({"revision": revision, "asset": after[ASSET], "scene": saved[SCENE],
                           "preview": preview, "receipt": receipt})
    return {"methods": len(names), "rounds": proofs}


def check_project(out, mode, project, saved):
    check = run(out, "check-" + mode, [CLI, "check", project])
    assert "problems=0" in check and "check: OK" in check and saved == digests(project)
    return check.strip().splitlines()


def revert_parity(base, out):
    """从第二实例写回后的同一工程出发，选第一实例的子节点还原。"""
    out.mkdir()
    before = digests(base)
    results = {}
    for mode in ("editor", "mcp", "serve"):
        project = out / mode
        shutil.copytree(base, project)
        if mode == "editor":
            edit(out, "revert_pillar_native_project", XGC_PREFAB_REVERT_PROJECT=str(project))
        else:
            with session(project, mode) as (call, names):
                method = "edit.plan_prefab_revert"
                assert (method.replace(".", "_") if mode == "mcp" else method) in names
                scene = str(project / SCENE)
                loaded = call("world.load", path=scene)
                assert loaded == {"entities": 27, "revision": 8, "next_entity_id": "42"}, loaded
                initial = call("world.snapshot")
                plan = call(method, entity="23")
                assert plan["valid"] and plan["root"] == "22" and plan["base_revision"] == 8, plan
                assert plan["entities"] == [{"source_id": str(36 + i), "entity": str(22 + i)}
                                             for i in range(3)], plan
                assert plan["commands"] == 3
                assert [(row["kind"], row["entity"]) for row in plan["preview"]] == [
                    ("replace", "22"), ("replace", "23"), ("replace", "24")], plan
                assert call("world.snapshot") == initial and call("engine.history")["count"] == 0
                assert digests(project) == before
                params = dict(plan_id=plan["plan_id"], base_revision=8, idempotency_key="revert-pillar")
                receipt = call("edit.apply", **params)
                assert receipt["revision"] == 9 and len(receipt["inverse"]) == 3, receipt
                applied = call("world.snapshot")
                assert call("edit.apply", **params) == receipt
                assert call("world.snapshot") == applied
                assert call("engine.history")["count"] == 1
                assert call("world.validate")["valid"] and digests(project) == before
                assert call("world.save", path=scene)["revision"] == 9
        results[mode] = digests(project)
        assert [k for k in FILES if before[k] != results[mode][k]] == [SCENE]
        check_project(out, mode, project, results[mode])
    assert results["editor"] == results["mcp"] == results["serve"], results
    assert digests(base) == before
    return results


def transform_parity(base, out):
    """在已放好第二个实例的 revision 1 上单独测父子变换，三端都从同一份副本开始。"""
    out.mkdir()
    results = {}
    for mode in ("editor", "mcp", "serve"):
        project = out / mode
        shutil.copytree(base, project)
        if mode == "editor":
            log = run(out, mode, ["cargo", "test", "--locked", "--offline", "-p", "xgc-editor",
                                  "--test", "transform_parity", "--", "--ignored"],
                      XGC_TRANSFORM_PARITY_PROJECT=str(project))
            assert "1 passed; 0 failed" in log and "transform_parity_native_project" in log, log
        else:
            with session(project, mode) as (call, _):
                scene = str(project / SCENE)
                assert call("world.load", path=scene)["revision"] == 1
                for revision, change in enumerate([
                    {"position": [2.5, 1.5, -4.0]},
                    {"rotate": {"axis": [0, 1, 0], "degrees": 90}},
                    {"scale": [1.5, 2.0, 0.75]},
                ], 1):
                    plan = call("edit.plan", commands=[], transform={"entity": "13", **change})
                    assert plan["valid"] and plan["base_revision"] == revision, plan
                    result = call("edit.apply", plan_id=plan["plan_id"], base_revision=revision)
                    assert result["revision"] == revision + 1, result
                assert call("world.validate")["valid"]
                assert call("world.save", path=scene)["revision"] == 4
        results[mode] = digests(project)
    before = digests(base)
    assert [k for k in FILES if before[k] != results["editor"][k]] == [SCENE]
    assert results["editor"] == results["mcp"] == results["serve"], results
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--project", type=Path, default=ROOT / "projects/XGame")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    base = out / "base"
    source = args.project.resolve(strict=True)
    if not (source / "project.xgc").is_file():
        raise SystemExit("请先运行一键构建 -PrepareProject")
    if source == out or source in out.parents:
        raise SystemExit("证据目录必须位于被测项目之外")
    shutil.copytree(source, base, ignore=shutil.ignore_patterns(".xgc-project.lock", "Saves"))
    run(out, "build", ["cargo", "build", "--offline", "--locked", "-p", "xgc-cli"])
    run(out, "check-base", [CLI, "check", base])
    edit(out, "place_pillar_native_project", XGC_PREFAB_EDIT_PROJECT=str(base))
    initial = digests(base)
    report = {"cli_sha256": hashlib.sha256(CLI.read_bytes()).hexdigest(), "baseline": initial}
    for mode in ["editor", "mcp", "serve"]:
        project = out / mode
        shutil.copytree(base, project)
        if mode == "editor":
            edit(out, "structural_apply_native_project",
                    XGC_APPLY_PROJECT=str(project), XGC_APPLY_ENTITY="40")
            record = {}
        else:
            record = protocol(project, mode)
        final = digests(project)
        check = check_project(out, mode, project, final)
        assert [k for k in FILES if initial[k] != final[k]] == [SCENE, ASSET]
        report[mode] = {**record, "final": final, "check": check}
    assert report["mcp"] == report["serve"]
    assert report["editor"]["final"] == report["mcp"]["final"]
    report["revert"] = revert_parity(out / "editor", out / "revert")
    report["transform"] = transform_parity(base, out / "transform")
    assert initial == digests(base)
    text = json.dumps(report, ensure_ascii=False, indent=2)
    (out / "report.json").write_text(text + "\n", encoding="utf-8", newline="\n")
    print(text)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("请启用 Python 断言后运行")
    main()
