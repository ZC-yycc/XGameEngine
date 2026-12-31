"""核对两种协议的 LOD 变体，再把整包回放的远近画面与固定模型对照。"""

import argparse
import json
import shutil
from pathlib import Path

from composition import BASE, FIXTURE, GUID, SCENE, VARIANT
from verify import CLI, run, session

CUBE = "builtin://cube"
BALL = "builtin://sphere"
PLANE = "builtin://plane"


def levels(rows):
    return {"kind": "list", "value": [
        {"kind": "struct", "value": {"model": {"kind": "string", "value": name},
                                     "max_distance": {"kind": "f64", "value": distance}}}
        for name, distance in rows]}


def check(out, mode):
    project = out / mode
    shutil.copytree(FIXTURE, project)
    scene, asset, leaf = (project / name for name in (SCENE, BASE, VARIANT))
    base = json.loads(asset.read_bytes())
    original = [(CUBE, 8.0), (BALL, 24.0), (PLANE, 40.0)]
    base["payload"]["world"]["entities"][0]["components"].append(
        {"component": 516, "fields": [["levels", levels(original)]]})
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
                "entity": entity, "component": 516, "field": field, "value": value}}])

        call("world.load", path=str(scene))
        child = apply("edit.plan_prefab_instantiate", prefab=VARIANT)
        parent = apply("edit.plan_prefab_instantiate", prefab=BASE)
        call("world.save", path=str(scene))
        edit(child, "levels[0].max_distance", {"kind": "f64", "value": 3.25})
        edit(child, "levels[2].model", {"kind": "string", "value": CUBE})
        before = files()
        apply("edit.plan_prefab_apply", entity=child)
        saved = files()
        assert [i for i in range(4) if saved[i] != before[i]] == [2]
        bindings = json.loads(leaf.read_bytes())["payload"]["overrides"]
        assert [b["field_path"] for b in bindings] == [
            'levels["distance:40"].model', 'levels["model:builtin://cube"].max_distance']
        print(mode, bindings, flush=True)
        for duplicate in [[original[0], (CUBE, 24.0), original[2]],
                          [original[0], (BALL, 40.0), original[2]]]:
            edit(parent, "levels", levels(duplicate))
            conflict = call("edit.plan_prefab_apply", entity=parent)
            problem, = conflict["diagnostics"]
            assert not conflict["valid"] and VARIANT in problem["message"], conflict
            assert problem["code"] == "EDIT.APPLY_FAILED" and problem["severity"] == "error"
            assert problem["subject"] == parent
            assert conflict["preview"][0]["changes"]
            assert files() == saved
            print(mode, problem["code"], VARIANT, flush=True)
        edit(parent, "levels", levels(original[::-1]))
        apply("edit.plan_prefab_apply", entity=parent)
        assert [i for i in range(4) if files()[i] != saved[i]] == [1]
        call("world.load", path=str(scene))
        apply("edit.plan_prefab_revert", entity=child)
        world = call("world.snapshot")["data"]
        row = next(r for r in world["entities"] if r["id"] == child)
        lod = next(c for c in row["components"] if c["component"] == 516)
        actual = dict(lod["fields"])["levels"]
        assert actual == levels([(CUBE, 40.0), (BALL, 24.0), (CUBE, 3.25)]), actual
        print(mode, "reloaded", actual, flush=True)

        # 实例层级次序独立于变体定义。先按唯一模型还原距离，再按精确距离还原重复模型中的一档。
        unchanged = files()
        for local, field, expected in [
                ([(BALL, 5.0), (CUBE, 3.25), (CUBE, 40.0)], "max_distance", 24.0),
                ([(PLANE, 3.25), (CUBE, 40.0), (BALL, 24.0)], "model", CUBE)]:
            edit(child, "levels", levels(local))
            path = f"levels[0].{field}"
            plan = call("edit.plan_prefab_field_revert", entity=child, component=516, field=path)
            assert plan["valid"], plan
            change, = plan["preview"]
            assert change["field"] == path and change["after"]["value"] == expected, change
            if field == "max_distance":
                # 更改基底，变体仍可解析。确认必须拒绝旧计划且保持实例与历史不变。
                snapshot = call("world.snapshot")
                history = call("engine.history")
                external = json.loads(unchanged[1])
                parts = external["payload"]["world"]["entities"][0]["components"]
                group = next(c for c in parts if c["component"] == 516)
                dict(group["fields"])["levels"]["value"][1]["value"]["max_distance"]["value"] = 18.0
                asset.write_text(json.dumps(external), encoding="utf-8")
                try:
                    call("edit.apply", plan_id=plan["plan_id"], base_revision=plan["base_revision"])
                except AssertionError as error:
                    assert "重新预览" in str(error), error
                else:
                    raise AssertionError("旧字段计划不应提交")
                assert call("world.snapshot") == snapshot and call("engine.history") == history
                assert json.loads(asset.read_bytes()) == external
                refresh = call("edit.plan_prefab_field_revert", entity=child, component=516, field=path)
                assert refresh["preview"][0]["after"]["value"] == 18.0, refresh
                asset.write_bytes(unchanged[1])
                plan = call("edit.plan_prefab_field_revert", entity=child, component=516, field=path)
                assert plan["preview"] == [change]
                print(mode, "blocked stale preview, refreshed 18 m", flush=True)
            receipt = {"plan_id": plan["plan_id"], "base_revision": plan["base_revision"],
                       "idempotency_key": "lod-" + field}
            applied = call("edit.apply", **receipt)
            assert call("edit.apply", **receipt) == applied
            world = call("world.snapshot")["data"]
            row = next(r for r in world["entities"] if r["id"] == child)
            lod = next(c for c in row["components"] if c["component"] == 516)
            local[0] = (BALL, 24.0) if field == "max_distance" else (CUBE, 3.25)
            assert dict(lod["fields"])["levels"] == levels(local)
            assert files() == unchanged
            print(mode, "revert", change, flush=True)

    before = files()
    report = run(out, mode + "-check", [CLI, "check", project])
    assert "problems=0" in report and files() == before, report
    return before


def replay(out, mode, source, fixed=None):
    # 副本只留下相机和运行时新生成的根。对照组直接使用固定模型，两个距离仍由同一脚本控制。
    project = out / (mode + "-play")
    shutil.copytree(source, project)
    scene = project / SCENE
    data = json.loads(scene.read_bytes())
    camera = next(e for e in data["payload"]["entities"] if e["id"] == "1")
    data["payload"]["entities"] = [camera]
    for c in camera["components"]:
        if c["component"] in (257, 261):
            fields = dict(c["fields"])
            fields["position"]["value"] = [0, 0, 2.5]
            fields["rotation"]["value"] = [0, 0, 0, 1]
    camera["components"].append({"component": 769, "fields": [["paths", {
        "kind": "list", "value": [{"kind": "string", "value": "Scripts/harbor.lua"}]}]]})
    scene.write_text(json.dumps(data), encoding="utf-8")
    asset = project / BASE
    base = json.loads(asset.read_bytes())
    entities = base["payload"]["world"]["entities"]
    del entities[1:]
    parts = entities[0]["components"]
    if fixed:
        parts[:] = [c for c in parts if c["component"] != 516]
        mesh = next(c for c in parts if c["component"] == 513)
        dict(mesh["fields"])["model"]["value"] = fixed
        leaf = project / VARIANT
        definition = json.loads(leaf.read_bytes())
        definition["payload"]["overrides"] = []
        leaf.write_text(json.dumps(definition), encoding="utf-8")
    asset.write_text(json.dumps(base), encoding="utf-8")
    (project / "Scripts/harbor.lua").write_text(f'''
function start(ctx)
    local id = spawn_prefab(ctx, "{VARIANT}", 0, 0, 0)
    log(ctx, "LodSpawn " .. tostring(id))
end
function fixed_update(ctx)
    if time(ctx) > 0.06 then set_pos(ctx, 0, 0, 5) end
end
''', encoding="utf-8")
    package = out / (mode + "-package")
    run(out, mode + "-pack", [CLI, "pack", project, package])
    assert (package / VARIANT).read_bytes() == (project / VARIANT).read_bytes()
    frames = out / (mode + "-frames")
    inputs = out / "input.txt"
    inputs.write_text("frames 8\n", encoding="utf-8")
    home = out / (mode + "-home")
    home.mkdir()
    run(out, mode + "-run", [CLI.with_name("xgc-player.exe"), package, "8", "--replay",
                             inputs, frames, "--capture", "2,8"],
        LOCALAPPDATA=str(home), APPDATA=str(home), XDG_DATA_HOME=str(home))
    log = (out / (mode + "-run.log")).read_text(encoding="utf-8")
    spawned, = [line.split()[-1] for line in log.splitlines() if "LodSpawn " in line]
    assert spawned.isdecimal(), log
    print(mode, "spawned", spawned, flush=True)
    return tuple((frames / f"frame-{step}.png").read_bytes() for step in (2, 8))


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
    near, far = replay(out, "serve", out / "serve")
    assert (near, far) == replay(out, "mcp", out / "mcp")
    cube = replay(out, "cube", out / "serve", CUBE)
    ball = replay(out, "sphere", out / "serve", BALL)
    assert near == cube[0] != ball[0] and far == ball[1] != cube[1]
    print("LOD matches the cube at 2.5 m and the sphere at 5 m")
