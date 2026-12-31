"""使用当前 XGame 的原生场景，验证精度、目标、修订和原始收据。"""
import copy
import json
import unittest
from pathlib import Path

from plugin_step import verify_step

SCENE = Path(__file__).resolve().parents[4] / "projects/XGame/scenes/components.json"


def target(doc):
    entity, = [e for e in doc["payload"]["entities"] if e["id"] == "9"]
    component, = [c for c in entity["components"] if c["component"] == 0x80000002]
    return entity, dict(component["fields"])


class PluginStep(unittest.TestCase):
    def setUp(self):
        self.before = json.loads(SCENE.read_bytes())
        self.saved = copy.deepcopy(self.before)
        entity, fields = target(self.saved)
        fields["amplitude"]["value"] = 0.6499999761581421
        self.saved["payload"]["revision"] += 1
        entity["revision"] = self.saved["payload"]["revision"]

    def test_repeatable_without_mutating_inputs(self):
        original = copy.deepcopy((self.before, self.saved))
        for _ in range(2):
            verify_step(self.before, self.saved)
            self.assertEqual((self.before, self.saved), original)

    def test_rejects_adjacent_float_and_changes_to_other_fields(self):
        for name, value in [("amplitude", 0.6500000357627869), ("amplitude", 0.65), ("hz", 0.6)]:
            with self.subTest(field=name, value=value):
                altered = copy.deepcopy(self.saved)
                target(altered)[1][name]["value"] = value
                self.reject(self.before, altered)

    def test_rejects_extra_or_inconsistent_transactions(self):
        for world, member in [(2, 2), (1, 0), (0, 1), (1, True), (1.0, 1)]:
            with self.subTest(world=world, member=member):
                altered = copy.deepcopy(self.saved)
                altered["payload"]["revision"] = world
                target(altered)[0]["revision"] = member
                self.reject(self.before, altered)

    def test_rejects_ambiguous_or_unexpected_source(self):
        altered = copy.deepcopy(self.before)
        target(altered)[1]["amplitude"]["value"] = 0.6000000834465027
        self.reject(altered, self.saved)
        for doc in (self.before, self.saved):
            doc["payload"]["entities"].append(copy.deepcopy(target(doc)[0]))
        self.reject(self.before, self.saved)

    def reject(self, before, saved):
        original = copy.deepcopy((before, saved))
        with self.assertRaises(RuntimeError):
            verify_step(before, saved)
        self.assertEqual((before, saved), original)


if __name__ == "__main__":
    unittest.main()
