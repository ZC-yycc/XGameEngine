"""实窗验收不得因观察进度而阻止游戏替换存档。"""
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch


@unittest.skipUnless(sys.platform == "win32", "仅验证 Windows 句柄共享")
class SaveObservation(unittest.TestCase):
    def test_reader_does_not_block_checkpoint_replacement(self):
        from windows import observe_save

        with TemporaryDirectory() as directory:
            slot = Path(directory) / "关卡.sav"
            staged = slot.with_suffix(".tmp")
            self.assertIsNone(observe_save(slot))
            slot.write_text("旧档", encoding="utf8")
            staged.write_text("新档", encoding="utf8")
            # 刻意保持等长，时间戳差异由测试指定，不依赖文件系统时钟粒度。
            os.utime(slot, (1000000000, 1000000000))
            with patch.object(Path, "open", side_effect=AssertionError("轮询时打开了旧档")):
                before = observe_save(slot)
                self.assertIsNotNone(before)
                self.assertEqual(observe_save(slot), before)
                staged.replace(slot)
                self.assertNotEqual(observe_save(slot), before)
            self.assertEqual(slot.read_text(encoding="utf8"), "新档")
            # 故障注入仍使用普通只读句柄，必须能够阻止同样的替换。
            staged.write_text("未保存", encoding="utf8")
            with slot.open("rb"), self.assertRaises(PermissionError):
                staged.replace(slot)
            self.assertEqual(slot.read_text(encoding="utf8"), "新档")


if __name__ == "__main__":
    unittest.main()
