"""S3 的反例直接改动采集记录。修改宿主日志后同步更新摘要，以覆盖数值检查。"""

import gzip
import json
from pathlib import Path
import re
import shutil
import tempfile
import unittest

import crowd
from series import sha


class CrowdReceipts(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "batch"
        shutil.copytree(crowd.EVIDENCE, self.root)
        self.log = (self.root / "timing-1.log").read_text(encoding="utf8")

    def replace(self, name, log):
        (self.root / name).write_text(log, encoding="utf8")
        path = self.root / "receipt.json"
        receipt = json.loads(path.read_bytes())
        receipt["runs"][name]["log_sha256"] = sha(log.encode())
        path.write_text(json.dumps(receipt), encoding="utf8")

    def test_old_percentiles_cannot_prove_same_frame_costs(self):
        old = crowd.HERE / "s3/evidence/translation-20261226/after-1.log"
        with self.assertRaisesRegex(ValueError, "纳秒样本"):
            crowd.timings(old.read_text(encoding="utf8"))

    def test_cannot_skip_one_layer_one_pass_or_one_joint(self):
        for marker in ("joints_per_character=200", "sampled_joints_per_frame=100000",
                       "animation_instances=2000", "main_skin_draws=500", "warm_state_hash=",
                       "gpu_clear_pass samples=", "image_check=balance", "1 passed",
                       "frames=8 host=", "device_type: DiscreteGpu"):
            self.assertIn(marker, self.log)
            with self.subTest(marker=marker), self.assertRaises(ValueError):
                crowd.inspect(self.log.replace(marker, "changed"))

    def test_permutation_preserves_percentiles_but_breaks_frame(self):
        data = crowd.timings(self.log)
        for key, message in ((crowd.HOST, "逐帧求和"), (crowd.WAIT, "逐帧求和"),
                             (crowd.POSE, "逐帧求和"), ("gpu_skin_pass", "通道之和")):
            values = data[key]
            changed = self.log.replace(str(values), str(values[1:] + values[:1]))
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, message):
                crowd.timings(changed)

    def test_gpu_span_is_separate_from_pass_sum(self):
        raw = re.search(r"gpu_offsets_ns=(.+)", self.log)[1]
        starts = json.loads(raw)
        starts[0][-1] += 20_000_000
        with self.assertRaisesRegex(ValueError, "时间跨度"):
            crowd.timings(self.log.replace(raw, json.dumps(starts)))

    def test_extremes_and_percentiles_recomputed(self):
        for key in ("min", "max", "p50", "p95", "p99"):
            changed = re.sub(key + r"_ms=[\d.]+", key + "_ms=123.000", self.log, count=1)
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "原始样本"):
                crowd.timings(changed)

    def test_clock_cost_can_exceed_animation_budget_by_one_nanosecond(self):
        # 姿态单项仍达标，动画合计仅超 1 ns，打印出的毫秒值仍是 2.000。
        for i in range(1, 4):
            name = f"timing-{i}.log"
            log = (self.root / name).read_text(encoding="utf8")
            for key, ns in ((crowd.CLOCK, 10_000), (crowd.POSE, 1_990_001), (crowd.ANIMATION, 2_000_001)):
                fields = " ".join(f"{p}_ms={ns / 1e6:.3f}" for p in ("p50", "p95", "p99", "min", "max"))
                line = f"S3 {key} samples=120 {fields} raw_ns={[ns] * 120}"
                log = re.sub(rf"S3 {key} samples=.+", line, log)
            self.replace(name, log)
        with self.assertRaisesRegex(ValueError, crowd.ANIMATION + " p99 超预算"):
            crowd.verify(self.root)

    def test_reject_one_frozen_character(self):
        warm = gzip.decompress((self.root / "warm.rgba8.gz").read_bytes())
        control = bytearray(gzip.decompress((self.root / "lean.rgba8.gz").read_bytes()))
        # 只还原左上角第一格，其他 499 个角色仍在运动。
        for y in range(72, 122):
            offset = (y * 1920 + 375) * 4
            control[offset:offset+200] = warm[offset:offset+200]
        with self.assertRaisesRegex(ValueError, "无有效像素变化"):
            crowd.changed_pixels(warm, control, "lean")

    def test_pixel_corruption(self):
        path = self.root / "lift.rgba8.gz"
        pixels = bytearray(gzip.decompress(path.read_bytes()))
        pixels[200] ^= 1
        path.write_bytes(gzip.compress(pixels))
        with self.assertRaisesRegex(ValueError, "画面不符"):
            crowd.verify(self.root)

    def test_cannot_repeat_one_host_process(self):
        self.replace("timing-2.log", self.log)
        with self.assertRaisesRegex(ValueError, "进程重复"):
            crowd.verify(self.root)

    def test_packaged_files_bound_to_batch(self):
        path = self.root / "load/inputs.json"
        files = json.loads(path.read_bytes())
        files["pack/500/cook.json"]["sha256"] = "f" * 64
        path.write_text(json.dumps(files), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "发布文件摘要"):
            crowd.verify(self.root)

    def test_native_and_packed_runs_must_alternate(self):
        path = self.root / "load/native-500-2.log"
        changed = re.sub(r'"finished_ns":\d+', '"finished_ns":1', path.read_text(encoding="utf8"))
        path.write_text(changed, encoding="utf8")
        with self.assertRaisesRegex(ValueError, "交替顺序"):
            crowd.loads(self.root / "load")

    def test_single_memory_process_over_budget_fails(self):
        name = "memory-3.json"
        row = json.loads((self.root / name).read_bytes())
        row["peak_working_set_bytes"] = crowd.BUDGET - row["peak_sampled_bytes"] + 1
        self.replace(name, json.dumps(row))
        with self.assertRaisesRegex(ValueError, "峰值工作集"):
            crowd.verify(self.root)


if __name__ == "__main__":
    unittest.main()
