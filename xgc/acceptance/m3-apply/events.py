"""用港口工程副本检查变体事件改序、重名与恢复。两种协议都从干净副本开始。"""

import argparse
import json
import shutil
from pathlib import Path

from composition import BASE, FIXTURE, GUID, SCENE, VARIANT
from verify import CLI, run, session


def table(rows):
    return {"kind": "list", "value": [
        {"kind": "struct", "value": {"name": {"kind": "string", "value": name},
                                     "time": {"kind": "f64", "value": t}}}
        for name, t in rows]}


def runtime(out, mode, source, duration=1.0):
    # 另取副本，给基底提供有效时长和脚本。只观察运行时新生成的实例。
    project = out / (mode + "-play")
    shutil.copytree(source, project)
    harbor = project / "Scripts/harbor.lua"
    script = harbor.read_text(encoding="utf-8")
    start = "function start(ctx)"
    assert script.count(start) == 1
    harbor.write_text(script.replace(start, start + f'''
    local id = spawn_prefab(ctx, "{VARIANT}", 3, 3, 3)
    log(ctx, "EventSpawn " .. tostring(id))'''), encoding="utf-8")
    with (project / "Scripts/bob.lua").open("a", encoding="utf-8") as file:
        file.write('''
function on_anim_event(ctx, name)
    log(ctx, "EventReceived " .. tostring(self_id(ctx)) .. " " .. name .. " " .. tostring(time(ctx)))
end
''')
    base = project / BASE
    asset = json.loads(base.read_bytes())
    parts = asset["payload"]["world"]["entities"][0]["components"]
    assert all(c["component"] != 769 for c in parts)
    animator = next(c for c in parts if c["component"] == 1281)
    dict(animator["fields"])["duration"]["value"] = duration
    scripts = {"kind": "list", "value": [{"kind": "string", "value": "Scripts/bob.lua"}]}
    parts.append({"component": 769, "fields": [["paths", scripts]]})
    base.write_text(json.dumps(asset, ensure_ascii=False), encoding="utf-8")
    package = out / (mode + "-package")
    run(out, mode + "-pack", [CLI, "pack", project, package])
    assert (package / VARIANT).read_bytes() == (source / VARIANT).read_bytes()
    run(out, mode + "-run", [CLI, "run-cooked", package, "60"])
    # Lua 日志在标准错误流，取两路合并的实测原文。
    log = (out / (mode + "-run.log")).read_text(encoding="utf-8")
    spawned, = [line.split()[-1] for line in log.splitlines() if "EventSpawn " in line]
    assert spawned.isdecimal(), log
    rows = [line.split()[-3:] for line in log.splitlines() if "EventReceived " in line]
    assert [(entity, name) for entity, name, _ in rows] == [(spawned, "Jump"), (spawned, "Land")], log
    # 先跑脚本再推进动画，事件交给下一步的宿主。
    for (_, _, clock), tick in zip(rows, (16, 46)):
        assert abs(float(clock) - tick / 60) < 1e-5, log
    print(mode, "runtime", rows, flush=True)
    return rows


def check(out, mode):
    project = out / mode
    shutil.copytree(FIXTURE, project)
    scene, asset, leaf = (project / name for name in (SCENE, BASE, VARIANT))
    base = json.loads(asset.read_bytes())
    original = [("Land", 0.125), ("Jump", 0.25)]
    base["payload"]["world"]["entities"][0]["components"].append(
        {"component": 1281, "fields": [["events", table(original)]]})
    asset.write_text(json.dumps(base), encoding="utf-8")
    leaf.write_text(json.dumps({
        "format_version": base["format_version"], "kind": "prefab",
        "payload": {"form": "variant", "base": GUID, "structure": [], "overrides": []}
    }), encoding="utf-8")
    (project / (VARIANT + ".meta")).write_text(
        '(guid:"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",kind:Prefab)', encoding="utf-8")

    def files():
        return tuple(path.read_bytes() for path in (scene, asset, leaf, project / "project.xgc"))

    with session(project, mode) as (call, _):
        def apply(method, **params):
            plan = call(method, **params)
            assert plan["valid"], plan
            call("edit.apply", plan_id=plan["plan_id"], base_revision=plan["base_revision"])
            return plan.get("root")

        def edit(entity, rows):
            apply("edit.plan", commands=[{"SetField": {
                "entity": entity, "component": 1281, "field": "events", "value": table(rows)}}])

        call("world.load", path=str(scene))
        child = apply("edit.plan_prefab_instantiate", prefab=VARIANT)
        parent = apply("edit.plan_prefab_instantiate", prefab=BASE)
        call("world.save", path=str(scene))
        edit(child, [("Land", 0.75), original[1]])
        before = files()
        apply("edit.plan_prefab_apply", entity=child)
        saved = files()
        assert [i for i in range(4) if saved[i] != before[i]] == [2]
        override, = json.loads(leaf.read_bytes())["payload"]["overrides"]
        print(mode, override, flush=True)
        edit(parent, [original[0], ("Land", 0.25)])
        conflict = call("edit.plan_prefab_apply", entity=parent)
        problem, = conflict["diagnostics"]
        assert not conflict["valid"] and VARIANT in problem["message"], conflict
        assert problem["code"] == "EDIT.APPLY_FAILED" and problem["severity"] == "error"
        assert problem["subject"] == parent
        assert conflict["preview"][0]["changes"]
        assert files() == saved
        print(mode, problem["code"], VARIANT, flush=True)
        edit(parent, original[::-1])
        apply("edit.plan_prefab_apply", entity=parent)
        assert [i for i in range(4) if files()[i] != saved[i]] == [1]
        call("world.load", path=str(scene))
        apply("edit.plan_prefab_revert", entity=child)
        world = call("world.snapshot")["data"]
        row = next(r for r in world["entities"] if r["id"] == child)
        animator = next(c for c in row["components"] if c["component"] == 1281)
        actual = dict(animator["fields"])["events"]
        assert actual == table([original[1], ("Land", 0.75)]), actual
        assert override["field_path"] == 'events["name:Land"].time'
        print(mode, "blocked duplicate, reloaded Jump 0.25, Land 0.75", flush=True)

    before = files()
    report = run(out, mode + "-check", [CLI, "check", project])
    assert "problems=0" in report and files() == before, report
    return before, runtime(out, mode, project)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("请启用 Python 断言后运行")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    out = parser.parse_args().output.resolve()
    if out.is_relative_to(FIXTURE.resolve()):
        raise SystemExit("输出目录不能位于源工程内")
    out.mkdir(parents=True)
    assert check(out, "serve") == check(out, "mcp")
    print("JSON-RPC and MCP files identical")
