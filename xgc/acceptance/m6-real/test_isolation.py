"""验证基包和候选包各自的签名、脚本差异与回滚后的逐帧轨迹。"""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import unittest
from unittest.mock import patch

import isolation as drill


class Isolation(unittest.TestCase):
    def setUp(self):
        # 模拟本机离线运行时不继承托管测试任务的身份。
        env = patch.dict("os.environ", {"GITHUB_JOB": ""})
        env.start()
        self.addCleanup(env.stop)
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.kit = self.root / "kit"
        self.out = self.root / "trial"
        self.old = self.kit / "base"
        self.new = self.kit / "current"
        self.source = "a" * 64
        for root in (self.old, self.new):
            (root / "package/Scripts").mkdir(parents=True)
            for name in ("xgc-player.exe", "xgc.exe", "release.sig", "voyage-895.input"):
                (root / name).write_bytes(name.encode())
            for name in ("package/cook.json", "package/Scripts/lighthouse.lua"):
                (root / name).write_bytes(root.name.encode())
        for name in ("isolation.py", "switch_drill.py"):
            (self.new / name).write_bytes(name.encode())
        self.base = drill.seal(self.old, self.source, "e" * 40, "c" * 64)
        self.current = self.seal_candidate()
        self.old_state = {"trace_sha256": "c" * 64}

    def seal_candidate(self):
        (self.new / drill.HEADER).unlink(missing_ok=True)
        return drill.seal(self.new, self.source, "e" * 40, "d" * 64)

    def test_same_content_or_spurious_differences_cannot_prove_a_switch(self):
        for name in ("package/cook.json", "package/Scripts/lighthouse.lua", "voyage-895.input"):
            with self.subTest(name=name):
                path = self.new / name
                data = path.read_bytes()
                path.write_bytes(b"changed" if name.endswith(".input") else (self.old / name).read_bytes())
                self.current = self.seal_candidate()
                with self.assertRaisesRegex(ValueError, "航程|灯塔"):
                    self.run_kit()
                self.assertFalse(self.out.exists())
                path.write_bytes(data)
        (self.new / "package/unexpected").touch()
        self.current = self.seal_candidate()
        with self.assertRaisesRegex(ValueError, "灯塔"):
            self.run_kit()
        self.assertFalse(self.out.exists())

    def test_native_scene_ids_are_the_actual_world_paths(self):
        fixture = Path(__file__).resolve().parents[1] / "real-project/LanternHarbor-xgc"
        project = (fixture / "project.xgc").read_text(encoding="utf8")
        for scene in ("scenes/harbor.json", "scenes/lighthouse.json"):
            self.assertIn(f'scene: "{scene}"', project)
            self.assertTrue((fixture / scene).is_file())
        lua = (fixture / "Scripts/harbor.lua").read_text(encoding="utf8")
        self.assertIn('load_scene(ctx, "scenes/lighthouse.json")', lua)

    def run_kit(self):
        return drill.exercise(self.kit, self.out, self.base, self.current)

    @staticmethod
    def baseline(live, voyage, output, public):
        (output / "play").mkdir(parents=True)
        scene = output / "play/trace.txt"
        scene.write_bytes(b"base")
        return {"trace_sha256": drill.sha(scene)}

    def interrupted(self):
        # 基包已腾出正式路径，模拟退回基包时目录仍被占用。下次恢复须从实物判断进度。
        rename = Path.rename

        def occupied(path, target):
            if path == self.out / "held":
                raise OSError("基包被占用")
            return rename(path, target)

        with patch.object(Path, "rename", occupied), patch.object(drill, "run_base", self.baseline), \
                patch.object(drill, "run_candidate", return_value={}):
            with self.assertRaisesRegex(OSError, "被占用"):
                self.run_kit()
        self.assertFalse((self.out / "live").exists())
        return {"trace_sha256": drill.sha(self.out / "before/play/trace.txt")}

    def resume(self):
        return drill.recover(self.kit, self.out, self.base, self.current)

    def test_transient_windows_denial_at_each_move_does_not_repeat_playback(self):
        rename = Path.rename
        calls = []

        def busy_once(path, target):
            move = (path.name, target.name)
            first = move not in calls
            calls.append(move)
            if first:
                error = PermissionError("目录短暂占用")
                error.winerror = 5 if path.name == "live" else 32
                raise error
            return rename(path, target)

        with patch.object(Path, "rename", busy_once), patch("time.sleep") as wait, \
                patch.object(drill, "run_base", return_value=self.old_state) as base, \
                patch.object(drill, "run_candidate", return_value={}) as candidate:
            self.run_kit()
        self.assertEqual(calls, [("live", "held")] * 2 + [("next", "live")] * 2
                         + [("live", "retired")] * 2 + [("held", "live")] * 2)
        self.assertEqual((wait.call_count, base.call_count, candidate.call_count), (4, 2, 1))
        self.assertEqual(drill.files(self.out / "live"), drill.files(self.old))
        self.assertEqual(drill.files(self.out / "retired"), drill.files(self.new))

    @unittest.skipUnless(os.name == "nt", "依赖 Windows 文件共享语义")
    def test_retire_waits_for_an_open_player_file_on_windows(self):
        # 真实文件句柄占用。第一次改名失败后再放开，不靠线程调度碰运气。
        handles = []

        def open_player(live, *args):
            player = (live / "xgc-player.exe").open("rb")
            self.addCleanup(player.close)
            handles.append(player)
            return {}

        sleep = time.sleep

        def release_player(delay):
            if handles and not handles[-1].closed:
                handles[-1].close()
            else:
                sleep(delay)

        with patch.object(drill, "run_base", self.baseline), patch.object(drill, "run_candidate", open_player), \
                patch("time.sleep", release_player):
            self.run_kit()
        self.assertTrue(handles[0].closed)
        self.assertEqual(drill.files(self.out / "live"), drill.files(self.old))
        self.assertEqual(drill.files(self.out / "retired"), drill.files(self.new))

    def test_retire_denial_is_bounded_and_the_original_trial_can_resume(self):
        rename = Path.rename

        def deny(path, target):
            if target.name == "retired":
                error = PermissionError("持续拒绝访问")
                error.winerror = 5
                raise error
            return rename(path, target)

        with patch.object(drill, "run_base", self.baseline), patch.object(drill, "run_candidate", return_value={}):
            with patch.object(Path, "rename", deny), patch("time.sleep") as wait:
                with self.assertRaisesRegex(PermissionError, "持续拒绝访问"):
                    self.run_kit()
            self.assertEqual(wait.call_count, 5)
            self.assertFalse((self.out / "result.json").exists())
            self.assertEqual(drill.files(self.out / "held"), drill.files(self.old))
            self.assertEqual(drill.files(self.out / "live"), drill.files(self.new))
            self.assertTrue(self.resume()["recovered_only"])
        self.assertEqual(drill.files(self.out / "live"), drill.files(self.old))
        self.assertEqual(drill.files(self.out / "retired"), drill.files(self.new))

    def test_recovery_does_not_move_a_replaced_directory_after_waiting(self):
        self.interrupted()
        held = self.out / "held"
        rename = Path.rename
        error = PermissionError("目录短暂占用")
        error.winerror = 5

        def replace(_):
            rename(held, self.out / "original")
            shutil.copytree(self.old, held)

        with patch.object(Path, "rename", side_effect=error) as move, patch("time.sleep", replace):
            with self.assertRaisesRegex(ValueError, "身份"):
                self.resume()
        self.assertEqual(move.call_count, 1)
        self.assertFalse((self.out / "live").exists())
        self.assertTrue(held.is_dir() and (self.out / "original").is_dir())

    def test_resume_requires_the_original_trial_packages_and_record(self):
        self.interrupted()
        held, retired = self.out / "held", self.out / "retired"
        with patch.object(drill, "run_base") as launch:
            with self.assertRaises(ValueError):
                drill.recover(self.kit, self.out, "b" * 64, self.current)
            # 即使换来清单相同的目录，也不能移动它。
            held.rename(self.out / "saved")
            shutil.copytree(self.old, held)
            with self.assertRaises(ValueError):
                self.resume()
            held.rename(self.out / "other")
            (self.out / "saved").rename(held)
            (held / "package/cook.json").write_bytes(b"changed")
            with self.assertRaises(ValueError):
                self.resume()
            (held / "package/cook.json").write_bytes(b"base")
            (self.out / "switch.json").unlink()
            with self.assertRaises(ValueError):
                self.resume()
            launch.assert_not_called()
        self.assertTrue(held.is_dir() and retired.is_dir())
        self.assertFalse((self.out / "live").exists())
        self.assertFalse((self.out / "result.json").exists())

    def test_recovery_does_not_replace_a_target_created_while_waiting(self):
        self.interrupted()
        live = self.out / "live"
        error = PermissionError("目录短暂占用")
        error.winerror = 32
        with patch.object(Path, "rename", side_effect=error) as move, \
                patch("time.sleep", side_effect=lambda _: live.mkdir()):
            with self.assertRaisesRegex(ValueError, "目标已存在"):
                self.resume()
        self.assertEqual(move.call_count, 1)
        self.assertEqual(list(live.iterdir()), [])
        self.assertEqual(drill.files(self.out / "held"), drill.files(self.old))
        self.assertFalse((self.out / "result.json").exists())

    def test_resume_preserves_conflicts_and_failed_replay_does_not_pass(self):
        before = self.interrupted()
        live = self.out / "live"
        live.mkdir()
        (live / "mine").write_bytes(b"untouched")
        with patch.object(drill, "run_base") as launch:
            with self.assertRaises(ValueError):
                self.resume()
            launch.assert_not_called()
        self.assertEqual((live / "mine").read_bytes(), b"untouched")
        live.rename(self.out / "unrelated")
        with patch.object(drill, "run_base", return_value=self.old_state):
            with self.assertRaisesRegex(ValueError, "终态"):
                self.resume()
        self.assertTrue((live / "package/cook.json").is_file())
        self.assertFalse(list(self.out.rglob("result.json")))
        def replay(live, voyage, output, public):
            output.mkdir()
            return before

        with patch.object(drill, "run_base", side_effect=replay):
            receipt = self.resume()
        self.assertTrue(receipt["recovered_only"])
        self.assertFalse(receipt["cross_machine_gate_closed"])
        self.assertFalse((self.out / "result.json").exists())

    def test_completed_trial_and_replaced_baseline_are_never_resumed(self):
        self.interrupted()
        scene = self.out / "before/play/trace.txt"
        scene.write_bytes(b"changed")
        with patch.object(drill, "run_base") as launch:
            with self.assertRaises(ValueError):
                self.resume()
            scene.write_bytes(b"base")
            (self.out / "result.json").write_bytes(b"preserved")
            with self.assertRaises(ValueError):
                self.resume()
            launch.assert_not_called()
        self.assertEqual((self.out / "result.json").read_bytes(), b"preserved")
        self.assertTrue((self.out / "held").is_dir())

    def test_exact_release_and_rollback_with_distinct_live_packages(self):
        def base(live, voyage, output, public):
            self.assertEqual(live, self.out / "live")
            self.assertTrue((live / "package/cook.json").exists())
            self.assertEqual((live / "package/cook.json").read_bytes(), b"base")
            self.assertEqual(public, "c" * 64)
            return self.old_state

        def current(live, *args):
            self.assertEqual(live, self.out / "live")
            self.assertEqual((live / "package/cook.json").read_bytes(), b"current")
            self.assertEqual(args[-1], "d" * 64)
            self.assertTrue((self.out / "held/package/cook.json").exists())
            return {"trace_sha256": "b" * 64}

        with patch.object(drill, "run_base", side_effect=base) as called, \
                patch.object(drill, "run_candidate", side_effect=current) as played:
            self.run_kit()
        self.assertEqual(called.call_count, 2)
        self.assertEqual(played.call_count, 1)
        receipt = json.loads((self.out / "result.json").read_bytes())
        self.assertEqual(receipt["before"], receipt["after"])
        self.assertFalse(receipt["cross_machine_gate_closed"])

    def test_bad_pin_extra_file_and_tampering_are_blocked_before_launch(self):
        with patch.object(drill, "run_base") as launch:
            good = self.current
            self.current = "0" * 64
            with self.assertRaises(ValueError):
                self.run_kit()
            self.current = good
            extra = self.new / "unknown"
            extra.write_bytes(b"unexpected")
            with self.assertRaises(ValueError):
                self.run_kit()
            extra.unlink()
            (self.old / "xgc-player.exe").write_bytes(b"changed")
            with self.assertRaises(ValueError):
                self.run_kit()
            launch.assert_not_called()
        self.assertFalse((self.out / "result.json").exists())

    def test_transient_difference_reports_the_first_read_without_retrying(self):
        original = drill.sha
        for relative in ["xgc.exe", "package/cook.json"]:
            with self.subTest(relative=relative):
                path = self.new / relative
                expected = original(path)
                reads = []

                def once(file):
                    if file == path:
                        reads.append(file)
                        if len(reads) == 1:
                            return "0" * 64
                    return original(file)

                with patch.object(drill, "sha", side_effect=once):
                    with self.assertRaises(ValueError) as failure:
                        drill.verify(self.new, self.current)
                self.assertEqual(reads, [path])
                for text in [str(self.new), relative, expected, "0" * 64]:
                    self.assertIn(text, str(failure.exception))
                drill.verify(self.new, self.current)

    def test_only_the_authenticated_header_bytes_are_parsed(self):
        header = self.new / "delivery.json"
        original = Path.read_bytes
        damaged = b"invalid"
        digest = hashlib.sha256(damaged).hexdigest()
        reads = []

        def read_once(path):
            if path == header:
                reads.append(path)
                if len(reads) == 1:
                    return damaged
            return original(path)

        with patch.object(Path, "read_bytes", read_once):
            with self.assertRaises(ValueError) as failure:
                drill.verify(self.new, self.current)
        self.assertEqual(reads, [header])
        for text in [str(self.new), "delivery.json", self.current, digest]:
            self.assertIn(text, str(failure.exception))
        drill.verify(self.new, self.current)

    def test_failed_candidate_still_restores_and_replays_base_package(self):
        with patch.object(drill, "run_base", return_value=self.old_state) as old, \
                patch.object(drill, "run_candidate", side_effect=ValueError("候选失败")):
            with self.assertRaisesRegex(ValueError, "候选失败"):
                self.run_kit()
        self.assertEqual(old.call_count, 2)
        self.assertTrue((self.out / "live/package/cook.json").is_file())
        self.assertFalse((self.out / "result.json").exists())

    def test_modified_candidate_is_preserved_but_cannot_block_the_base_copy(self):
        def damaged(live, *args):
            (live / "package/cook.json").write_bytes(b"broken")
            return {}

        with patch.object(drill, "run_base", return_value=self.old_state) as old, \
                patch.object(drill, "run_candidate", side_effect=damaged):
            with self.assertRaisesRegex(ValueError, "变化"):
                self.run_kit()
        self.assertEqual(old.call_count, 2)
        drill.verify(self.out / "live", self.base)
        self.assertEqual((self.out / "retired/package/cook.json").read_bytes(), b"broken")
        self.assertFalse((self.out / "result.json").exists())

    def test_no_success_receipt_if_rollback_state_changed(self):
        with patch.object(drill, "run_base", side_effect=[self.old_state, {"trace_sha256": "e"*64}]), \
                patch.object(drill, "run_candidate", return_value={}):
            with self.assertRaisesRegex(ValueError, "终态"):
                self.run_kit()
        self.assertFalse((self.out / "result.json").exists())

    def test_mutated_held_package_is_never_launched(self):
        def mutate(*args):
            (self.out / "held/package/cook.json").write_bytes(b"changed")
            return {}
        with patch.object(drill, "run_base", return_value=self.old_state) as old, \
                patch.object(drill, "run_candidate", side_effect=mutate):
            with self.assertRaisesRegex(ValueError, "变化"):
                self.run_kit()
        self.assertEqual(old.call_count, 1)
        self.assertFalse((self.out / "result.json").exists())

    def test_same_summary_with_different_pcm_is_rejected(self):
        def corrupt(cmd, **kwargs):
            self.assertEqual(cmd[-3:], ["--publisher", "d" * 64, self.new / "release.sig"])
            trace = Path(__file__).parent / "../real-project/inputs/voyage-895.trace"
            raw = trace.read_bytes().replace(b"\r\n", b"\n")
            play = kwargs["cwd"] / "play"
            play.mkdir()
            (play / "trace.txt").write_bytes(raw[:-2] + b"0\n")
            summary = b"xgc-player: frames=895 entities=19 scripts=2 hash=ae1dbd92756eec12\n"
            return subprocess.CompletedProcess(cmd, 0, summary, b"[lua] Lighthouse: beacon lit! voyage complete [v2]\n")
        with patch.object(drill.subprocess, "run", side_effect=corrupt):
            with self.assertRaisesRegex(ValueError, "PCM"):
                drill.run_candidate(self.new, self.new / "voyage-895.input", self.out, "d"*64)

    def test_candidate_must_reach_its_own_completion_log(self):
        def unmodified(cmd, **kwargs):
            play = kwargs["cwd"] / "play"
            play.mkdir()
            shutil.copyfile(Path(__file__).parent / "../real-project/inputs/voyage-895.trace", play / "trace.txt")
            summary = b"xgc-player: frames=895 entities=19 scripts=2 hash=ae1dbd92756eec12\n"
            return subprocess.CompletedProcess(cmd, 0, summary, b"[lua] Lighthouse: beacon lit! voyage complete\n")

        with patch.object(drill.subprocess, "run", side_effect=unmodified):
            with self.assertRaisesRegex(ValueError, "日志"):
                drill.run_candidate(self.new, self.new / "voyage-895.input", self.out, "d" * 64)

    def test_receiver_requires_signed_restore_and_replays_the_recovered_copy(self):
        trace = Path(__file__).parent / "../real-project/inputs/voyage-895.trace"
        expected = trace.read_bytes().replace(b"\r\n", b"\n")
        public = "d" * 64
        restored = self.out / "recovery/package"
        issued = []

        def execute(cmd, **kwargs):
            self.assertEqual(cmd[-3:], ["--publisher", public, self.new / "release.sig"])
            if cmd[0] == self.new / "xgc.exe":
                self.assertEqual(cmd[1:3], ["recover-package", restored])
                issued.append("recover")
                if not restored.exists():
                    previous = restored.parent / ".xgc-pack-previous-package"
                    (previous / ".xgc-pack-transaction").rmdir()
                    previous.rename(restored)
                return subprocess.CompletedProcess(cmd, 0, b"", b"")
            issued.append(cmd[1])
            play = kwargs["cwd"] / "play"
            play.mkdir()
            (play / "trace.txt").write_bytes(expected)
            summary = b"xgc-player: frames=895 entities=19 scripts=2 hash=ae1dbd92756eec12\n"
            return subprocess.CompletedProcess(cmd, 0, summary, b"[lua] Lighthouse: beacon lit! voyage complete [v2]\n")

        with patch.object(drill.subprocess, "run", side_effect=execute):
            receipt = drill.run_candidate(self.new, self.new / "voyage-895.input", self.out, public)
        self.assertEqual(issued, [self.new / "package", "recover", "recover", restored])
        self.assertEqual(receipt["recovered"]["trace_sha256"], receipt["trace_sha256"])

    def test_recovery_cli_must_be_in_the_sealed_delivery(self):
        (self.new / drill.HEADER).unlink()
        (self.new / "xgc.exe").unlink()
        self.current = drill.seal(self.new, self.source, "e"*40, "d"*64)
        with patch.object(drill, "run_base", return_value=self.old_state) as launch, \
                patch.object(drill, "run_candidate", return_value={}):
            with self.assertRaisesRegex(ValueError, "缺少 XGC"):
                self.run_kit()
            launch.assert_not_called()

    def test_rejects_deliveries_from_different_project_bytes(self):
        (self.new / drill.HEADER).unlink()
        self.current = drill.seal(self.new, "b"*64, "e"*40, "d"*64)
        with self.assertRaisesRegex(ValueError, "同一份原生项目"):
            self.run_kit()
        self.assertFalse(self.out.exists())

    def test_release_lock_cannot_be_included_in_delivery(self):
        (self.new / drill.HEADER).unlink()
        (self.new / ".xgc-pack.lock").touch()
        with self.assertRaisesRegex(ValueError, "锁"):
            drill.seal(self.new, self.source, "e" * 40, "d" * 64)
        self.assertFalse((self.new / drill.HEADER).exists())

    def test_preserves_existing_trial_and_rejects_destination_inside_kit(self):
        self.out.mkdir()
        slot = self.out / "receipt"
        slot.write_text("preserve", encoding="utf8")
        with self.assertRaises(FileExistsError):
            self.run_kit()
        self.assertEqual(slot.read_text(encoding="utf8"), "preserve")
        self.out = self.kit / "nested"
        with self.assertRaises(ValueError):
            self.run_kit()
        self.assertFalse(self.out.exists())

    def test_hosted_receipt_rejects_missing_or_reused_job_identity(self):
        with patch.dict("os.environ", {"GITHUB_WORKSPACE": str(self.root), "GITHUB_JOB": "receiver"}), \
                patch.object(drill, "run_base") as launch:
            with self.assertRaisesRegex(ValueError, "来源"):
                self.run_kit()
            launch.assert_not_called()


if __name__ == "__main__":
    unittest.main()
