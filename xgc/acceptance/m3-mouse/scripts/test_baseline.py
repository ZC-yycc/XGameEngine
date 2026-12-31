"""用冻结版测试名摘要核对全表，逐条删除和替换都应被识别。"""
import csv
import unittest
from pathlib import Path

from list_baseline import TOTAL, check_samples, classify, task_names

TABLE = Path(__file__).resolve().parents[1] / "evidence/ui02.tsv"


class BaselineSamples(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with TABLE.open(encoding="utf8", newline="") as source:
            cls.rows = list(csv.DictReader(source, delimiter="\t"))
        cls.names = [row["原测试"] for row in cls.rows]
        # 先与独立冻结摘要核对，再按模块和用例重新计算任务编号。
        cls.cases = classify(cls.names, cls.rows)

    def test_frozen_inventory_and_assignment(self):
        self.assertEqual(len(self.rows), TOTAL)
        self.assertEqual(set(self.names), set(self.cases))
        self.assertEqual(len(task_names(self.cases, "UI24")), 5)
        for task, _ in set(self.cases.values()):
            self.assertEqual(task_names(self.cases, task, self.rows), [])

    def test_every_missing_case_names_both_task_and_operation(self):
        for i, item in enumerate(self.rows):
            with self.subTest(name=item["原测试"]):
                with self.assertRaisesRegex(ValueError, "遗漏") as raised:
                    check_samples(self.cases, self.rows[:i] + self.rows[i + 1:])
                self.assertIn(item["原测试"], str(raised.exception))
                self.assertIn(item["任务编号"], str(raised.exception))

    def test_names_cannot_be_replaced_in_both_inputs(self):
        changed = {**self.rows[0], "原测试": "app::another_case"}
        with self.assertRaisesRegex(ValueError, "原测试名或数量"):
            classify([changed["原测试"], *self.names[1:]], [changed, *self.rows[1:]])

    def test_same_task_substitution_does_not_cover_the_original(self):
        for task in sorted({r["任务编号"] for r in self.rows}):
            with self.subTest(task=task):
                i = next(i for i, row in enumerate(self.rows) if row["任务编号"] == task)
                other = "app::another_case"
                items = self.rows.copy()
                items[i] = {**items[i], "原测试": other}
                with self.assertRaisesRegex(ValueError, "遗漏") as raised:
                    check_samples({**self.cases, other: (task, "")}, items)
                self.assertIn(self.names[i], str(raised.exception))

    def test_pending_is_limited_to_one_known_task(self):
        names = task_names(self.cases, "UI24")
        reduced = [r for r in self.rows if r["原测试"] not in names[:2]]
        cases = classify(self.names, reduced, pending="UI24")
        self.assertEqual(task_names(cases, "UI24", reduced), names[:2])
        with self.assertRaisesRegex(ValueError, "遗漏"):
            classify(self.names, reduced, pending="UI19")
        with self.assertRaisesRegex(ValueError, "此编号没有原检查"):
            task_names(cases, "UI00", self.rows)

    def test_pending_still_checks_entries_in_the_requested_task(self):
        task = self.rows[0]["任务编号"]
        for change in ({"原测试": "app::another_case"}, {"任务编号": "UI00"}, {"读写对象": ""}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                classify(self.names, [{**self.rows[0], **change}, *self.rows[1:]], pending=task)

    def test_rejects_missing_requirement_or_extra_column(self):
        for key in self.rows[0]:
            for value in (None, "   "):
                with self.subTest(key=key, value=value), self.assertRaisesRegex(ValueError, "列不符或缺项"):
                    check_samples(self.cases, [{**self.rows[0], key: value}, *self.rows[1:]])
        with self.assertRaisesRegex(ValueError, "列不符或缺项"):
            check_samples(self.cases, [{**self.rows[0], None: ["多余列"]}, *self.rows[1:]])

    def test_rejects_duplicate_and_reassigned_case(self):
        with self.assertRaisesRegex(ValueError, "抽查重复"):
            check_samples(self.cases, [*self.rows, self.rows[0]])
        changed = {**self.rows[0], "任务编号": "UI00"}
        with self.assertRaisesRegex(ValueError, "与原操作抽查不一致"):
            check_samples(self.cases, [changed, *self.rows[1:]])


if __name__ == "__main__":
    unittest.main()
