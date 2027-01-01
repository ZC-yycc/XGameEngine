"""相同的空场景哈希不能证明实际选关正确。"""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from unittest.mock import patch

from verify_order import PORT, VALLEY
from verify_projects import FIRST, END, replay_scenes, trace_hashes


class SceneOrder(unittest.TestCase):
    def test_rejects_wrong_scene_even_with_an_identical_world(self):
        digest = "cbf29ce484222325"
        header = "step\tgeneration\tscene\tentities\tworld_hash\tpcm_samples\tpcm_nonzero\tpcm_hash"
        rows = [f'{i}\t0\t"{VALLEY}"\t0\t{digest}\t800\t0\t14d5bceae7b5b1a5' for i in range(1, 61)]
        with TemporaryDirectory() as directory:
            trace = Path(directory) / "trace.txt"

            def read(lines):
                trace.write_text("\n".join([header, *lines]), encoding="utf-8")
                return trace_hashes(trace, VALLEY, digest)

            self.assertEqual(read(rows), [digest] * 60)
            for wrong in (rows[29].replace(VALLEY, PORT), rows[28], rows[29].replace("\t0\t", "\t1\t", 1)):
                with self.subTest(line=wrong), self.assertRaises(AssertionError):
                    read([*rows[:29], wrong, *rows[30:]])
            with self.assertRaises(AssertionError):
                read(rows[:-1])

    def test_same_final_hash_does_not_hide_wrong_scene_or_intermediate_state(self):
        # 包中第二关只在中途出错，原生回放与最终摘要保持正确。
        def play(_, name, path, frames, *args):
            self.assertEqual((name, frames), ("xgc-player", "60"))
            scene = args[1] if args[0] == "--scene" else FIRST
            digest = "1" * 16 if scene == FIRST else "2" * 16
            rows = ["step\tgeneration\tscene\tentities\tworld_hash"]
            for step in range(1, 61):
                change = step == 30 and path == package and scene == END
                actual = FIRST if change and defect == "scene" else scene
                state = "3" * 16 if change and defect == "hash" else digest
                rows.append(f'{step}\t0\t"{actual}"\t1\t{state}')
            args[-1].mkdir()
            (args[-1] / "trace.txt").write_text("\n".join(rows), encoding="utf-8")
            return f"frames=60 entities=1 scripts=0 hash={digest}"

        with patch("verify_projects.run_binary", play), TemporaryDirectory() as directory:
            source = Path(directory) / "source"

            def check():
                return replay_scenes(Path("bin"), source, package, FIRST, (FIRST, END),
                                     "frames=60 entities=1 scripts=0")

            defect = None
            package = Path(directory) / "control"
            self.assertEqual(check(), {FIRST: "1" * 16, END: "2" * 16})
            for defect in ("scene", "hash"):
                package = Path(directory) / defect
                with self.subTest(defect=defect), self.assertRaisesRegex(AssertionError, "30"):
                    check()


if __name__ == "__main__":
    unittest.main()
