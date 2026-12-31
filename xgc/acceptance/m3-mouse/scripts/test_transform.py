"""对原生场景做单点改动，验证拖动断言不依赖窗口、像素或输入路径。"""
import copy
import json
import unittest
from pathlib import Path

from transform_check import validate

SCENE = Path(__file__).resolve().parents[2] / "real-project/LanternHarbor-xgc/scenes/harbor.json"


def entity(doc, key):
    return next(e for e in doc["payload"]["entities"] if e["id"] == key)


def component(target, key):
    return dict(next(c for c in target["components"] if c["component"] == key)["fields"])


def dragged(before, key="5", field="position", values=(-3.0, 0.55, 3.3)):
    saved = copy.deepcopy(before)
    target = entity(saved, key)
    saved["payload"]["revision"] += 1
    target["revision"] += 1
    for kind in (257, 261):
        component(target, kind)[field]["value"] = list(values)
    return saved


class TransformTest(unittest.TestCase):
    def setUp(self):
        self.before = json.loads(SCENE.read_bytes())

    def test_one_commit_per_drag_keeps_both_documents_intact(self):
        for mode, field, expected in [
            ("move", "position", [-3.0, 0.55, 3.3]),
            ("rotate", "rotation", [0.70710677, 0.0, 0.0, 0.70710677]),
            ("scale", "scale", [0.27, 1.1, 0.18]),
        ]:
            with self.subTest(mode=mode):
                saved = dragged(self.before, field=field, values=expected)
                original = copy.deepcopy(saved)
                change = validate(self.before, saved, mode)
                self.assertEqual(change["field"], field)
                self.assertEqual(change["after"], expected)
                self.assertTrue(saved == original, "保存结果被校验器改写")
                self.assertTrue(self.before == json.loads(SCENE.read_bytes()), "基准被校验器改写")

    def test_missing_or_repeated_commit(self):
        for world, target in [(0, 0), (2, 2), (1, 2), (2, 1)]:
            saved = dragged(self.before)
            saved["payload"]["revision"] = self.before["payload"]["revision"] + world
            entity(saved, "5")["revision"] = entity(self.before, "5")["revision"] + target
            with self.subTest(world=world, target=target), self.assertRaises(RuntimeError):
                validate(self.before, saved, "move")

    def test_wrong_target_extra_write_or_missing_change(self):
        extra = dragged(self.before)
        component(entity(extra, "4"), 259)["value"]["value"] = "changed"
        local_only = dragged(self.before)
        component(entity(local_only, "5"), 261)["position"]["value"][0] = -4.05
        for label, doc in [
            ("邻居", dragged(self.before, key="4")),
            ("多写", extra),
            ("未改世界变换", local_only),
            ("未提交", copy.deepcopy(self.before)),
            ("错误轴值", dragged(self.before, values=(-3.0, 0.56, 3.3))),
        ]:
            with self.subTest(case=label), self.assertRaises(RuntimeError):
                validate(self.before, doc, "move")


if __name__ == "__main__":
    unittest.main()
