"""相同的空场景哈希不能证明实际选关正确。"""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from verify_order import PORT, VALLEY, trace_hashes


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


if __name__ == "__main__":
    unittest.main()
