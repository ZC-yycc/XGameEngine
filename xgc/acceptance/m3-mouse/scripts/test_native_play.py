"""复核玩家轨迹、遗漏切场、生命周期与授权来源的负例。"""
import tempfile
import unittest
from pathlib import Path

from verify_native_play import BROKEN, COLUMN_NAMES, SCENE, lifecycle, trace_rows, trust_pair


FIXTURE_PAIR = ("6876efa26ba5ae2b87ef4b01801488e9b28422c134b40783c18dc005b4770207:"
                "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a")


class NativePlay(unittest.TestCase):
    def test_requires_an_actual_failed_transition_before_teardown(self):
        start = "native: behaviors.bobber entity=9 hook=Start ready"
        failed = f"scene: 切换场景 '{BROKEN}' 失败"
        stop = "native: behaviors.bobber entity=9 hook=Destroy done"
        events = [start, failed, stop, start, stop]
        lifecycle("\n".join(events), 2, True)
        for rows in ([start, stop, start, stop], [start, stop, failed, start, stop],
                     events[:-1], events + [start, stop], [row.replace("=9 ", "=8 ") for row in events]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                lifecycle("\n".join(rows), 2, True)

    def test_rejects_missing_duplicate_reordered_and_wrong_scene_rows(self):
        with tempfile.TemporaryDirectory() as folder:
            trace = Path(folder) / "trace.txt"
            rows = [f'{i}\t{int(i > 1)}\t"{SCENE}"\t4\t{i:016x}\t0\t0\t0000000000000000'
                    for i in range(1, 4)]

            def check(lines):
                trace.write_text("\n".join([COLUMN_NAMES, *lines]), encoding="utf-8")
                return trace_rows(trace, True)

            self.assertEqual(check(rows), [f"{i:016x}" for i in range(1, 4)])
            for invalid in [rows[:-1], rows + [rows[-1]], [rows[0], rows[0], rows[2]], rows[::-1],
                            [row.replace(SCENE, BROKEN) for row in rows],
                            [row.replace("2\t1\t", "2\t0\t") for row in rows],
                            [row.replace("0000000000000001", "abc") for row in rows]]:
                with self.subTest(rows=invalid), self.assertRaises(ValueError):
                    check(invalid)

    def test_only_the_external_grant_for_the_actual_pair_is_accepted(self):
        with tempfile.TemporaryDirectory() as folder:
            project = Path(folder) / "game"
            plugins = project / "Plugins"
            plugins.mkdir(parents=True)
            dll, metadata = plugins / "behaviors.dll", plugins / "behaviors.json"
            dll.write_bytes(b"unloadable test fixture")
            metadata.write_bytes(b"{}")
            # 固定输入的外部授权。这里只核对字节，不启动子进程。
            grant = Path(folder) / "build.txt"
            grant.write_text(FIXTURE_PAIR, encoding="ascii")
            self.assertEqual(trust_pair(project, grant), FIXTURE_PAIR)
            local = project / "untrusted.txt"
            local.write_bytes(grant.read_bytes())
            with self.assertRaises(ValueError):
                trust_pair(project, local)
            for path in (dll, metadata):
                old = path.read_bytes()
                path.write_bytes(old + b" ")
                with self.assertRaises(ValueError):
                    trust_pair(project, grant)
                path.write_bytes(old)


if __name__ == "__main__":
    unittest.main()
