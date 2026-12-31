"""在 XGame 副本核对模型字段还原。故障注入只针对新建的副本。"""

import argparse
import json
import shutil
from pathlib import Path

from lod import BALL, CUBE, PLANE, levels
from verify import ASSET, ROOT, SCENE, digests, session

BOX = "guid://43b41a2008432f77ca7fbca93854f890"
PLAN = "edit.plan_prefab_field_revert"
PREVIEW = {"unknown": "builtin://missing", "missing": "Resources/absent.glb",
           "broken": "Resources/Box.glb", "dependency": "Resources/Fox.gltf"}


def check(out, origin, mode, fault):
    project = out / fault / mode
    shutil.copytree(origin, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    asset = project / ASSET
    scene = project / SCENE
    box = project / "Resources/Box.glb"
    source = json.loads(asset.read_bytes())
    row = source["payload"]["world"]["entities"][0]

    def write_model(model):
        row["components"][-1]["fields"] = [["levels", levels([(model, 8.0), (BALL, 24.0)])]]
        asset.write_text(json.dumps(source, ensure_ascii=False), encoding="utf-8")

    row["components"].append({"component": 516})
    write_model(CUBE)
    with session(project, mode) as (call, _):
        def apply(plan):
            assert plan["valid"], plan
            return call("edit.apply", plan_id=plan["plan_id"], base_revision=plan["base_revision"])

        call("world.load", path=str(scene))
        create = call("edit.plan_prefab_instantiate", prefab=ASSET)
        apply(create)
        child = create["root"]
        local = levels([(BALL, 24.0), (PLANE, 8.0)])
        apply(call("edit.plan", commands=[{"SetField": dict(
            entity=child, component=516, field="levels", value=local)}]))
        request = dict(entity=child, component=516, field="levels[1].model")
        state = call("world.snapshot"), call("engine.history")
        write_model(PREVIEW.get(fault, BOX))
        if fault == "broken":
            box.write_bytes(b"broken")
        if fault == "dependency":
            (project / "Resources/Fox.bin").rename(project / "offline.bin")

        # 可用模型确认后，替换文件但不改变预制体、场景版本或 GUID 字符串。
        if fault not in PREVIEW:
            plan = call(PLAN, **request)
            assert plan["preview"][0]["after"]["value"] == BOX
            if fault == "duplicate":
                shutil.copyfile(box, project / "Resources/Other.glb")
                shutil.copyfile(str(box) + ".meta", project / "Resources/Other.glb.meta")
            elif fault == "lost":
                box.rename(project / "offline.glb")
            elif fault == "replaced":
                data = bytearray(box.read_bytes())
                data[28 + int.from_bytes(data[12:16], "little")] ^= 1
                box.write_bytes(data)
        files = digests(project)
        try:
            if fault in PREVIEW:
                call(PLAN, **request)
            else:
                apply(plan)
        except AssertionError as error:
            reason = "无法还原来源模型" if fault in PREVIEW else "重新预览"
            assert reason in str(error), error
        else:
            raise AssertionError((mode, fault, "无效来源被接受"))
        assert (call("world.snapshot"), call("engine.history")) == state
        assert digests(project) == files

        if fault == "duplicate":
            (project / "Resources/Other.glb.meta").rename(project / "duplicate.txt")
        if fault == "dependency":
            (project / "offline.bin").rename(project / "Resources/Fox.bin")
        shutil.copyfile(origin / "Resources/Box.glb", box)
        write_model(BOX)
        repaired = digests(project)
        apply(call(PLAN, **request))
        target = next(e for e in call("world.snapshot")["data"]["entities"] if e["id"] == child)
        group = next(c for c in target["components"] if c["component"] == 516)
        assert dict(group["fields"])["levels"] == levels([(BALL, 24.0), (BOX, 8.0)])
        assert digests(project) == repaired
        print(mode, fault, "blocked, repaired and restored", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--project", type=Path, default=ROOT / "projects/XGame")
    args = parser.parse_args()
    directory = args.output.resolve()
    base = args.project.resolve()
    if directory.is_relative_to(base):
        parser.error("请在示例工程外选择新的输出目录")
    directory.mkdir(parents=True, exist_ok=False)
    for protocol in ["serve", "mcp"]:
        for problem in [*PREVIEW, "duplicate", "lost", "replaced"]:
            check(directory, base, protocol, problem)
