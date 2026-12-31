"""核对港口场景中一次拖动的落盘结果，不依赖窗口和输入实现。"""
import copy
import math

EXPECTED = {
    "move": ("position", [-3.0, 0.55, 3.3]),
    "rotate": ("rotation", [math.sqrt(0.5), 0, 0, math.sqrt(0.5)]),
    "scale": ("scale", [0.27, 1.1, 0.18]),
}


def target(doc):
    payload = doc["payload"]
    matches = [e for e in payload["entities"] if e["id"] == "5"]
    if len(matches) != 1:
        raise RuntimeError("必须有且仅有一个实体 5")
    entity = matches[0]
    parts = {c["component"]: dict(c["fields"]) for c in entity["components"]}
    if parts[259]["value"]["value"] != "DockPostB":
        raise RuntimeError("选中对象不符")
    if parts[257] != parts[261]:
        raise RuntimeError("根节点的局部与世界变换不一致")
    return payload, entity, parts


def validate(before, after, mode):
    field, expected = EXPECTED[mode]
    # 只在基准副本上构造允许的变化。保留两份输入，便于同一收据重复核查。
    allowed = copy.deepcopy(before)
    world, entity, components = target(allowed)
    saved_world, saved_entity, saved = target(after)
    start = components[257][field]["value"]
    end = saved[257][field]["value"]
    if (start == end or not isinstance(end, list) or len(end) != len(expected)
            or not all(type(x) in (int, float) and abs(x - y) < 1e-5 for x, y in zip(end, expected))):
        raise RuntimeError(f"{field} {start} → {end}")

    # 一次拖动是一条编辑事务。两处修订号各自从原值推进一次。
    for source, result in ((world, saved_world), (entity, saved_entity)):
        source["revision"] += 1
        if type(result["revision"]) is not int or result["revision"] != source["revision"]:
            raise RuntimeError("一次拖动必须且只能提交一次")
    for kind in (257, 261):
        components[kind][field]["value"] = end
    if allowed != after:
        raise RuntimeError("存盘时存在预期外的字段或实体变化")
    return dict(field=field, before=start, after=end)
