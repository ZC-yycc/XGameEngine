"""两种协议验证基底调整动画图顺序、冲突和恢复，再用打包后的实例事件时刻核对实际播放速度。"""

import argparse
import json
import shutil
from pathlib import Path

from composition import BASE, FIXTURE, GUID, SCENE, VARIANT
from events import runtime, table
from verify import CLI, run, session

SPEED = 3.25


def states(names):
    return {"kind": "list", "value": [
        {"kind": "struct", "value": {"clip": {"kind": "string", "value": name},
                                     "name": {"kind": "string", "value": name},
                                     "looping": {"kind": "bool", "value": False},
                                     "speed": {"kind": "f64", "value": 1.0}}}
        for name in names]}


def check(out, mode):
    project = out / mode
    shutil.copytree(FIXTURE, project)
    scene, asset, leaf = (project / name for name in (SCENE, BASE, VARIANT))
    base = json.loads(asset.read_bytes())
    original = ["Idle", "Walk", "Run"]
    graph = {"kind": "struct", "value": {
        "initial": {"kind": "string", "value": "Idle"}, "states": states(original),
        "transitions": {"kind": "list", "value": []}}}
    # 事件时刻不随变体更新。只有 Idle 上的 3.25 倍速能在 1/4 和 3/4 秒处触发它们。
    markers = table([("Jump", 0.25 * SPEED), ("Land", 0.75 * SPEED)])
    base["payload"]["world"]["entities"][0]["components"].extend([
        {"component": 1281, "fields": [["events", markers]]},
        {"component": 1285, "fields": [["machine", graph]]},
    ])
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

        def edit(entity, field, value):
            apply("edit.plan", commands=[{"SetField": {
                "entity": entity, "component": 1285, "field": field, "value": value}}])

        call("world.load", path=str(scene))
        child = apply("edit.plan_prefab_instantiate", prefab=VARIANT)
        parent = apply("edit.plan_prefab_instantiate", prefab=BASE)
        call("world.save", path=str(scene))
        edit(child, "machine.states[0].speed", {"kind": "f64", "value": SPEED})
        before = files()
        apply("edit.plan_prefab_apply", entity=child)
        saved = files()
        assert [i for i in range(4) if saved[i] != before[i]] == [2]
        override, = json.loads(leaf.read_bytes())["payload"]["overrides"]
        print(mode, override, flush=True)
        assert override["field_path"] == 'machine.states["Idle"].speed'
        edit(parent, "machine.states[1].name", {"kind": "string", "value": "Idle"})
        conflict = call("edit.plan_prefab_apply", entity=parent)
        problem, = conflict["diagnostics"]
        assert not conflict["valid"] and VARIANT in problem["message"], conflict
        assert problem["code"] == "EDIT.APPLY_FAILED" and problem["severity"] == "error"
        assert problem["subject"] == parent
        assert conflict["preview"][0]["changes"]
        assert files() == saved
        print(mode, problem["code"], VARIANT, flush=True)
        edit(parent, "machine.states", states(original[::-1]))
        apply("edit.plan_prefab_apply", entity=parent)
        assert [i for i in range(4) if files()[i] != saved[i]] == [1]
        call("world.load", path=str(scene))
        apply("edit.plan_prefab_revert", entity=child)
        world = call("world.snapshot")["data"]
        row = next(r for r in world["entities"] if r["id"] == child)
        machine = next(c for c in row["components"] if c["component"] == 1285)
        rows = dict(machine["fields"])["machine"]["value"]["states"]["value"]
        actual = [(r["value"]["name"]["value"], r["value"]["speed"]["value"]) for r in rows]
        assert actual == [("Run", 1.0), ("Walk", 1.0), ("Idle", SPEED)], actual
        print(mode, "reloaded", actual, flush=True)

    before = files()
    report = run(out, mode + "-check", [CLI, "check", project])
    assert "problems=0" in report and files() == before, report
    return before, runtime(out, mode, project, duration=4.0)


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
