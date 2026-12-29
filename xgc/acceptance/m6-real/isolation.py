"""独立部署 XGC 基包与候选包。接收端仅需 Windows、Python 和两份交付摘要。"""

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import stat
import subprocess
import time
from uuid import uuid4


# 只固定原始回执摘要，不把参考轨迹或项目源码发给回放进程。
TRACE_SHA256 = "02bfbb8a8f3ac343843c4729a2a71adcabf91cf575717119ff04fd0b76cd80c2"
HEADER = "delivery.json"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def write_json(path, receipt):
    with path.open("x", encoding="utf8", newline="\n") as output:
        json.dump(receipt, output, sort_keys=True, ensure_ascii=False, indent=2)
        output.write("\n")


def regular(path):
    meta = path.lstat()
    if stat.S_ISLNK(meta.st_mode) or getattr(meta, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
        raise ValueError(f"交付物中不允许链接：{path}")
    return meta.st_mode


def file_paths(root):
    """逐项检查后才下探，避免递归时先跟随指向包外的 Windows 联接。"""
    require(stat.S_ISDIR(regular(root)), f"包根不是目录：{root}")
    result = {}
    pending = [root]
    while pending:
        for path in pending.pop().iterdir():
            mode = regular(path)
            if stat.S_ISDIR(mode):
                pending.append(path)
            else:
                require(stat.S_ISREG(mode), f"不是普通文件：{path}")
                result[path.relative_to(root).as_posix()] = path
    return result


def files(root):
    return {name: sha(path) for name, path in file_paths(root).items()}


def job():
    return {k: os.getenv("GITHUB_" + k.upper()) for k in ("sha", "run_id", "job")}


def seal(root, source, revision, public):
    payload = files(root)
    require(not any(part.startswith(".") or part.endswith(".lock") for p in payload for part in Path(p).parts),
            "交付物不能包含构建锁或隐藏文件")
    require(not any(Path(p).suffix.lower() in {".pk8", ".key", ".pdb"} for p in payload),
            "交付物不能含私钥或调试符号")
    write_json(root / HEADER, dict(files=payload, source=source, revision=revision, publisher=public,
                                  producer=job()))
    return sha(root / HEADER)


def verify(root, expected):
    def compare(name, wanted, observed):
        # 后续读取可能恢复正常，不能为了生成诊断重读并覆盖首个不同的摘要。
        if observed is None or wanted != observed:
            raise ValueError(f"{root} 交付内容变化，文件 {name}，"
                             f"预期 SHA-256 {wanted or '未登记'}，实读 SHA-256 {observed or '缺失'}")

    paths = file_paths(root)
    manifest = paths.pop(HEADER, None)
    require(manifest is not None, f"{root} 缺少 {HEADER}")
    raw = manifest.read_bytes()
    compare(HEADER, expected, hashlib.sha256(raw).hexdigest())
    header = json.loads(raw)
    payload = header["files"]
    for name in sorted(payload.keys() | paths.keys()):
        compare(name, payload.get(name), sha(paths[name]) if name in paths else None)
    return header


def run_base(live, voyage, output, public):
    output.mkdir()
    return replay_xgc(live, live / "package", voyage, output, public, candidate=False)


def run_candidate(live, voyage, output, public):
    output.mkdir()
    original = replay_xgc(live, live / "package", voyage, output, public)
    # 在独立接收目录模拟基包已移走这一刻。发布锁不能混入受交付清单约束的 live。
    receiver = output / "recovery"
    receiver.mkdir()
    restored = receiver / "package"
    previous = receiver / ".xgc-pack-previous-package"
    marker = ".xgc-pack-transaction"
    expected = files(live / "package")
    shutil.copytree(live / "package", previous)
    (previous / marker).mkdir()
    for attempt in (1, 2):
        cmd = [live / "xgc.exe", "recover-package", restored, "--publisher", public, live / "release.sig"]
        proc = subprocess.run(cmd, cwd=receiver, capture_output=True, timeout=120, stdin=subprocess.DEVNULL)
        (receiver / f"recover-{attempt}.txt").write_bytes(proc.stdout + proc.stderr)
        require(proc.returncode == 0, f"第 {attempt} 次离线恢复失败，见 {receiver}")
        require(not previous.exists() and not (restored / marker).exists() and files(restored) == expected,
                "恢复后包内容或事务标记异常")
    recovered = replay_xgc(live, restored, voyage, receiver, public)
    require(recovered == original and files(restored) == expected, "恢复前后回放或包内容不一致")
    return dict(**original, recovered=recovered)


def replay_xgc(live, package, voyage, output, public, *, candidate=True):
    replay = output / "play"
    cmd = [live / "xgc-player.exe", package, "895", "--replay", voyage, replay,
           "--publisher", public, live / "release.sig"]
    proc = subprocess.run(cmd, cwd=output, capture_output=True, timeout=120, stdin=subprocess.DEVNULL)
    (output / "stdout.txt").write_bytes(proc.stdout)
    (output / "stderr.txt").write_bytes(proc.stderr)
    require(proc.returncode == 0, f"XGC 播放器退出 {proc.returncode}，见 {output}")
    summary = proc.stdout.decode("utf8").strip()
    require(summary == "xgc-player: frames=895 entities=19 scripts=2 hash=ae1dbd92756eec12",
            "XGC 终态不符合冻结回放")
    trace = replay / "trace.txt"
    require(sha(trace) == TRACE_SHA256, "XGC 世界与 PCM 轨迹偏离冻结回放")
    # 两版世界与 PCM 必须相同。额外核对完成日志，防止错误地把基包自身重跑两次。
    prefix = "[lua] Lighthouse: beacon lit! voyage complete"
    lines = [line for line in proc.stderr.decode("utf8").splitlines() if line.startswith(prefix)]
    require(lines == [prefix + (" [v2]" if candidate else "")], "灯塔通关日志与发布版本不一致")
    return dict(summary=summary, trace_sha256=TRACE_SHA256, completion=lines[0])


@contextmanager
def switch_record(out, *, create):
    # 记录在第一次改名前写完，之后不再改写。锁随进程退出释放，不靠 PID 或时间猜测。
    path = out / "switch.json"
    if not create:
        require(os.path.lexists(path) and stat.S_ISREG(regular(path)), "缺少原切换记录")
    with path.open("x+b" if create else "r+b") as stream:
        try:
            if os.name == "nt":
                import msvcrt
                msvcrt.locking(stream.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as error:
            raise ValueError("切换或恢复正在进行，不能并发接管") from error
        yield stream


def identity(path):
    if not os.path.lexists(path):
        return None
    require(stat.S_ISDIR(regular(path)), f"切换位置不是普通目录：{path}")
    info = path.lstat()
    require(info.st_ino != 0, f"无法确认目录身份：{path}")
    return [info.st_dev, info.st_ino]


def move_slot(source, target, trial_id, source_id):
    # Windows 上播放器文件仍有打开的句柄时，父目录改名也可能报拒绝访问。
    # 始终持有切换锁。等待期间现场可能改变，只能继续移动原目录，不能覆盖新目标。
    delays = (0.05, 0.1, 0.2, 0.4, 0.8)
    for attempt in range(len(delays) + 1):
        require(trial_id and identity(source.parent) == trial_id and source_id and identity(source) == source_id,
                f"切换目录身份不符：{source}")
        require(not os.path.lexists(target), f"切换目标已存在，保留现场：{target}")
        try:
            source.rename(target)
            return
        except OSError as error:
            if getattr(error, "winerror", None) not in (5, 32) or attempt == len(delays):
                raise
            time.sleep(delays[attempt])


def restore(out, record, voyage, evidence):
    # 只以两个独占副本的目录身份判断改名进度。候选即使在运行中被写坏也要保留现场。
    live, held, pending, retired = [out / name for name in ("live", "held", "next", "retired")]
    old, new = record["old_id"], record["new_id"]
    require(old and new and old != new and identity(out) == record["trial_id"], "切换目录身份不符")
    active, saved, ready, done = map(identity, (live, held, pending, retired))
    require((active, saved, ready, done) in (
        (old, None, new, None), (None, old, new, None),
        (new, old, None, None),
        (None, old, None, new), (old, None, None, new),
    ), "切换目录归属冲突，保留全部现场")
    pin = record["base_sha256"]
    verify(held if saved else live, pin)
    if active == new:
        move_slot(live, retired, record["trial_id"], new)
    if saved:
        move_slot(held, live, record["trial_id"], old)
    header = verify(live, pin)
    after = run_base(live, voyage, evidence, header["publisher"])
    require(after == record["before"], "基包回滚前后的终态不一致")
    verify(live, pin)
    return after


def roots(kit, out):
    kit, out = kit.resolve(strict=True), out.resolve()
    require(not out.is_relative_to(kit) and not kit.is_relative_to(out), "证据目录与交付目录重叠")
    return kit, out


def recover(kit, out, base_sha256, current_sha256):
    require(identity(out), "找不到原切换目录")
    kit, out = roots(kit, out)
    with switch_record(out, create=False) as stream:
        require(not os.path.lexists(out / "result.json"), "已有演练回执，请保留原现场")
        record = json.load(stream)
        require(record["base_sha256"] == base_sha256 and record["current_sha256"] == current_sha256,
                "恢复必须使用原切换的两份交付摘要")
        before = out / "before"
        trace = before / "play/trace.txt"
        require(identity(before) and identity(before / "play") and stat.S_ISREG(regular(trace))
                and sha(trace) == record["before"]["trace_sha256"], "切换前轨迹与记录不一致")
        # 回放脚本和输入来自核验过的交付目录。基包必须来自现场，不从 kit 重新复制。
        verify(kit / "current", current_sha256)
        evidence = out / f"recovery-{uuid4().hex}"
        after = restore(out, record, kit / "current/voyage-895.input", evidence)
        result = dict(recovered_only=True, cross_machine_gate_closed=False, evidence=evidence.name,
                      base_sha256=base_sha256, current_sha256=current_sha256, before=record["before"], after=after)
        write_json(evidence / "result.json", result)
        return result


def exercise(kit, out, base_sha256, current_sha256):
    kit, out = roots(kit, out)
    base, new = kit / "base", kit / "current"
    require({p.name for p in kit.iterdir()} == {"base", "current"}, "交付根目录含额外文件")
    old = verify(base, base_sha256)
    candidate = verify(new, current_sha256)
    require(old["source"] == candidate["source"] and old["revision"] == candidate["revision"],
            "两端未使用同一份原生项目和提交")
    common = {"xgc-player.exe", "xgc.exe", "package/cook.json", "release.sig", "voyage-895.input"}
    for header in (old, candidate):
        require(common <= header["files"].keys() and header["publisher"], "缺少 XGC 发布物或发布者")
    require({"isolation.py", "switch_drill.py"} <= candidate["files"].keys(), "缺少隔离验收入口")
    initial, replacement = old["files"], candidate["files"]
    require(initial["voyage-895.input"] == replacement["voyage-895.input"], "两包航程输入不同")
    changed = {p for p in initial.keys() | replacement.keys()
               if p.startswith("package/") and initial.get(p) != replacement.get(p)}
    require(changed == {"package/cook.json", "package/Scripts/lighthouse.lua"},
            "候选包必须且只能修改灯塔脚本和清单")
    consumer = job()
    if consumer["job"]:
        require(not (Path(os.environ["GITHUB_WORKSPACE"]) / ".git").exists(),
                "验收任务不得检出代码")
        producers = [old["producer"], candidate["producer"]]
        require(len({p["job"] for p in [consumer, *producers]}) == 3 and
                all(p["run_id"] == consumer["run_id"] and p["sha"] == consumer["sha"]
                    and p["job"] for p in producers), "交付任务与隔离接收任务来源不一致")

    # 只操作本次独占的新目录。移走的版本始终保留，可在任意中断点核查实物。
    out.mkdir(parents=True)
    live, next_dir, held, retired = [out / p for p in ("live", "next", "held", "retired")]
    shutil.copytree(base, live)
    shutil.copytree(new, next_dir)
    verify(live, base_sha256)
    verify(next_dir, current_sha256)
    voyage = new / "voyage-895.input"
    before = run_base(live, voyage, out / "before", old["publisher"])
    verify(live, base_sha256)
    with switch_record(out, create=True) as stream:
        record = dict(base_sha256=base_sha256, current_sha256=current_sha256, before=before,
                      trial_id=identity(out), old_id=identity(live), new_id=identity(next_dir))
        stream.write(json.dumps(record, sort_keys=True).encode())
        stream.flush()
        move_slot(live, held, record["trial_id"], record["old_id"])
        try:
            move_slot(next_dir, live, record["trial_id"], record["new_id"])
            verify(live, current_sha256)
            current = run_candidate(live, voyage, out / "published", candidate["publisher"])
            verify(live, current_sha256)
        finally:
            after = restore(out, record, voyage, out / "after")
        verify(retired, current_sha256)
        verify(base, base_sha256)
        verify(new, current_sha256)
        result = dict(base_sha256=base_sha256, current_sha256=current_sha256, source=old["source"],
                      base_revision=old["revision"], current_revision=candidate["revision"],
                      producers=[old["producer"], candidate["producer"]], consumer=consumer,
                      system=platform.platform(), processor=platform.processor(), python=platform.python_version(),
                      before=before, published=current, after=after, second_machine_required=True,
                      cross_machine_gate_closed=False)
        write_json(out / "result.json", result)
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kit", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--base-sha256", required=True)
    parser.add_argument("--current-sha256", required=True)
    parser.add_argument("--recover", action="store_true", help="只恢复现有演练目录里的基包并复验")
    args = parser.parse_args()
    here = Path(__file__).resolve().parent
    require(here == (args.kit / "current").resolve(), "请直接运行交付包中的验收脚本")
    run = recover if args.recover else exercise
    print(json.dumps(run(args.kit, args.out, args.base_sha256, args.current_sha256),
                     ensure_ascii=False, sort_keys=True))


if __name__ == "__main__":
    main()
