"""对表冻结 7da5eba 与当前版本的 11 组 showcase 完整快照。"""

import argparse
import json
from collections import Counter
from pathlib import Path


FRAMES = (0, 1, 2, 5, 10, 30, 60, 100, 150, 200, 300)
MATERIAL_FIELDS = ("metallic", "metallic_override", "roughness_override")


def audit(directory):
    expected = Counter({(514, field): 10 for field in MATERIAL_FIELDS})
    results = []
    for frame in FRAMES:
        old_name = f"showcase-frozen-7da5eba-step{frame}.json" if frame else "showcase-frozen-7da5eba.json"
        new_name = f"showcase-current-step{frame}.json" if frame else "showcase.json"
        before = json.loads((directory / old_name).read_text(encoding="utf-8-sig"))["payload"]
        after = json.loads((directory / new_name).read_text(encoding="utf-8-sig"))["payload"]
        old = {entity["id"]: entity for entity in before["entities"]}
        new = {entity["id"]: entity for entity in after["entities"]}
        assert old.keys() == new.keys(), frame
        assert {k: v for k, v in before.items() if k != "entities"} == {
            k: v for k, v in after.items() if k != "entities"
        }, frame
        changed, added = Counter(), Counter()
        absent = object()
        for entity_id, entity in old.items():
            candidate = new[entity_id]
            assert {k: v for k, v in entity.items() if k != "components"} == {
                k: v for k, v in candidate.items() if k != "components"
            }, (frame, entity_id)
            old_components = {c["component"]: dict(c["fields"]) for c in entity["components"]}
            new_components = {c["component"]: dict(c["fields"]) for c in candidate["components"]}
            assert old_components.keys() == new_components.keys(), (frame, entity_id)
            for component_id, old_fields in old_components.items():
                new_fields = new_components[component_id]
                for name in old_fields.keys() | new_fields.keys():
                    if old_fields.get(name, absent) != new_fields.get(name, absent):
                        changed[(component_id, name)] += 1
                        if name not in old_fields:
                            added[(component_id, name)] += 1
        assert changed == added == expected, (frame, changed, added)
        results.append({
            "frame": frame,
            "added_render_material_fields": {name: added[(514, name)] for name in MATERIAL_FIELDS},
            "existing_fields_changed": sum(changed.values()) - sum(added.values()),
            "entity_set_and_all_revisions_equal": True,
        })
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("snapshots", type=Path, help="存放冻结及当前迁出物与逐帧完整快照的目录")
    args = parser.parse_args()
    print(json.dumps(audit(args.snapshots), indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
