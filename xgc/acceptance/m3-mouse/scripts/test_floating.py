"""仅核对 UI14 实窗验收的判据。合成坐标与摘要不计入硬件验收。"""
from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest

from floating_display import check_restart, check_windows, prepared, verify_prepared


class FloatingTests(unittest.TestCase):
    def setUp(self):
        self.windows = dict(
            main=dict(display="Desk", bounds=[0, 0, 1920, 1080], dpi=96,
                      origin=[80, 56], client=[1440, 900]),
            floating=dict(display="Left", bounds=[-2560, -180, 0, 1260], dpi=144,
                          origin=[-2120, 35], client=[780, 840]),
        )
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.folder = Path(directory.name)
        self.exe = self.folder / "probe"
        self.exe.write_bytes(b"probe")
        self.layout = self.folder / "XGC/Editor/layout.json"
        self.layout.parent.mkdir(parents=True)
        geometry = [dict(placement=dict(display=d)) for d in ("Desk", "Left")]
        self.layout.write_text(json.dumps(dict(format="xgc-ui/workspace/1", windows=geometry)), encoding="utf8")
        self.log = self.folder / "drag.log"
        self.log.write_text("drag", encoding="utf8")

    def test_reopen_checks_both_windows(self):
        check_restart(self.windows, deepcopy(self.windows))
        for role in self.windows:
            for field in ("origin", "client", "dpi", "display"):
                with self.subTest(role=role, field=field):
                    other = deepcopy(self.windows)
                    other[role][field] = self.windows["main" if role == "floating" else "floating"][field]
                    with self.assertRaises(RuntimeError):
                        check_restart(self.windows, other)

    def test_recovered_window_must_fit_remaining_display(self):
        main, floating = self.windows.values()
        check_windows(main, floating, False)
        with self.assertRaises(RuntimeError):
            check_windows(main, floating, True)
        floating.update(display="Desk", bounds=main["bounds"], dpi=96)
        for origin in ([-1, 0], [1141, 0], [0, 241]):
            floating.update(origin=origin)
            with self.assertRaises(RuntimeError):
                check_windows(main, floating, True)
        floating.update(origin=[1140, 240])
        check_windows(main, floating, True)

    def test_same_dpi_or_inconsistent_saved_screen_cannot_prepare(self):
        for change in (dict(dpi=96), dict(display="Elsewhere")):
            windows = deepcopy(self.windows)
            windows["floating"].update(change)
            with self.assertRaises(RuntimeError):
                prepared(self.exe, self.folder, "1440", windows)

    def test_disconnect_requires_original_executable_layout_log_and_width(self):
        with self.assertRaises(FileNotFoundError):
            verify_prepared(self.exe, self.folder, "1440")
        record = prepared(self.exe, self.folder, "1440", self.windows)
        (self.folder / "prepared.json").write_text(json.dumps(record), encoding="utf8")
        self.assertEqual(verify_prepared(self.exe, self.folder, "1440"), "Desk")
        with self.assertRaises(RuntimeError):
            verify_prepared(self.exe, self.folder, "1280")
        for path in (self.exe, self.layout, self.log):
            original = path.read_bytes()
            path.write_bytes(original + b" ")
            with self.assertRaises(RuntimeError):
                verify_prepared(self.exe, self.folder, "1440")
            path.write_bytes(original)


if __name__ == "__main__":
    unittest.main()
