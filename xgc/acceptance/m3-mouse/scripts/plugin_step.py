"""核对原生组件场景中的一次浮动幅度步进。窗口和无头编辑共用相同判据。"""
import copy
import json
import struct
from pathlib import Path


def f32(value):
    return struct.unpack("<f", struct.pack("<f", value))[0]


def one(items, label):
    items = list(items)
    if len(items) != 1:
        raise RuntimeError(f"{label} 缺失或重复")
    return items[0]


def verify_step(original, saved):
    # 反射以 f64 传递准确的单精度存储值。相邻单精度值不能通过近似比较。
    expected = copy.deepcopy(original)
    world = expected["payload"]
    entity = one((e for e in world["entities"] if e["id"] == "9"), "实体 9")
    component = one((c for c in entity["components"] if c["component"] == 0x80000002), "浮动组件")
    amplitude = one((v for k, v in component["fields"] if k == "amplitude"), "幅度")
    if amplitude != {"kind": "f64", "value": f32(0.60)}:
        raise RuntimeError("原场景浮动幅度不符")
    amplitude["value"] = f32(0.65)
    world["revision"] += 1
    entity["revision"] = world["revision"]
    # 同时检查 JSON 类型，防止 true 与修订号 1 被当作同一值。
    if json.dumps(saved, sort_keys=True) != json.dumps(expected, sort_keys=True):
        raise RuntimeError("预期只修改一次实体 9 的浮动幅度及对应修订号")


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    args = parser.parse_args()
    verify_step(*(json.loads((args.folder / name).read_bytes()) for name in ("before.json", "after.json")))
    print("幅度 0.60 → 0.65，只有预期字段和修订号变化")
