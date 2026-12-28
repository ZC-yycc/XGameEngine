"""用两份临时港口项目独立完成挂载、重开、还原、体检、打包与整包运行。"""

import json
import shutil
import subprocess
import tempfile
from pathlib import Path

from verify import CLI, XGC, run, session

FIXTURE = XGC / "acceptance/real-project/LanternHarbor-xgc"
BASE = "Prefabs/Crate.prefab.json"
GUID = "guid://108cf2d47eb160dd8aed5928c254bdae"
VARIANT = "Prefabs/Double.prefab.json"
SCENE = "scenes/harbor.json"


def verify(out, mode):
    project = out / mode
    shutil.copytree(FIXTURE, project)
    scene = project / SCENE
    variant = project / VARIANT
    variant.write_text(json.dumps({
        "format_version": 9, "kind": "prefab",
        "payload": {"form": "variant", "base": GUID, "structure": [], "overrides": []}
    }), encoding="utf-8")
    (project / (VARIANT + ".meta")).write_text(
        '(guid:"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",kind:Prefab)', encoding="utf-8")
    original = (project / BASE).read_bytes()
    with session(project, mode) as (call, _):
        def apply(method, **params):
            plan = call(method, **params)
            assert plan["valid"], plan
            call("edit.apply", plan_id=plan["plan_id"], base_revision=plan["base_revision"])
            return plan.get("root")

        call("world.load", path=str(scene))
        outer = apply("edit.plan_prefab_instantiate", prefab=VARIANT)
        call("world.save", path=str(scene))
        saved = scene.read_bytes()
        inner = apply("edit.plan_prefab_instantiate", prefab=BASE, position=[8, 4, 2])
        assert (outer, inner) == ("46", "48"), (outer, inner)
        parent = {"component": 260, "fields": [["entity", {"kind": "entity", "value": int(outer)}]]}
        apply("edit.plan", commands=[{"AddComponent": {"entity": inner, "component": parent}}])
        originals = (variant.read_bytes(), (project / "project.xgc").read_bytes())
        plan = call("edit.plan_prefab_apply", entity=outer)
        preview, = plan["preview"]
        assert plan["valid"] and preview["variant"] and preview["asset"] == VARIANT
        assert preview["writes_manifest"] and preview["scene_writes"] == []
        assert (preview["added_source"], preview["last_added_source"]) == ("50", "51")
        members = [(row["source_id"], row["parent"]) for row in preview["changes"]
                   if row["kind"] == "add_member"]
        assert members == [("50", "44"), ("51", "50")], members
        assert originals == (variant.read_bytes(), (project / "project.xgc").read_bytes())
        args = dict(plan_id=plan["plan_id"], base_revision=plan["base_revision"],
                    idempotency_key="mount-crate")
        result = call("edit.apply", **args)
        assert result["prefab"]["members"] == 4 and call("edit.apply", **args) == result
        assert (project / BASE).read_bytes() == original and scene.read_bytes() == saved
        call("world.save", path=str(scene))
        # 再装入磁盘场景，以嵌套子节点为起点还原，不能靠预览期间的内存状态认回成员。
        call("world.load", path=str(scene))
        before = call("world.snapshot")["data"]["entities"]
        apply("edit.plan_prefab_revert", entity="49")
        after = call("world.snapshot")["data"]["entities"]
        assert [e["id"] for e in before] == [e["id"] for e in after]
        assert call("world.validate")["valid"]

    structure = json.loads(variant.read_bytes())["payload"]["structure"]
    assert structure == [{"op": "mount", "nested": {
        "guid": GUID, "parent": "44", "members": [["44", "50"], ["45", "51"]]
    }}], structure
    assert "next_entity_id: 52," in (project / "project.xgc").read_text(encoding="utf-8")
    check = run(out, mode + "-check", [CLI, "check", project])
    assert "problems=0" in check and "check: OK" in check, check
    package = out / (mode + "-package")
    run(out, mode + "-pack", [CLI, "pack", project, package])
    for name in (BASE, BASE + ".meta", VARIANT, VARIANT + ".meta"):
        assert (project / name).read_bytes() == (package / name).read_bytes(), name
    replay = run(out, mode + "-run", [CLI, "run-cooked", package, "60"])
    print(mode, structure, check.strip(), replay.strip(), sep="\n")
    valid = tuple((project / name).read_bytes() for name in (VARIANT, SCENE, "project.xgc"))
    # 同样的内层根可以挂到不同位置。缺少一行、重复内层或复用外层 ID 都不能靠遍历顺序补齐。
    for members in ([["44", "50"]], [["44", "50"], ["44", "51"]], [["44", "50"], ["45", "50"]]):
        invalid = json.loads(valid[0])
        invalid["payload"]["structure"][0]["nested"]["members"] = members
        variant.write_text(json.dumps(invalid), encoding="utf-8")
        checked = subprocess.run([CLI, "check", project], encoding="utf-8",
                                 capture_output=True, timeout=30)
        assert checked.returncode == 2 and "重复" in checked.stdout, checked
    return valid


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("请启用 Python 断言后运行")
    with tempfile.TemporaryDirectory() as temp:
        path = Path(temp)
        assert verify(path, "serve") == verify(path, "mcp")
        print("JSON-RPC 与 MCP 写出的变体、场景和清单逐字节一致。")
