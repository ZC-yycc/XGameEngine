"""两份产物独立部署，旧端出航 → XGC 发布 → 还原旧端。接收端只需 Windows 与 Python。"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import stat
import subprocess
import sys


# 只固定原始回执摘要，不把参考轨迹或旧项目源码发给回放进程。
TRACE_SHA256 = "7e0f94097acbe9750bc9560c54e09c72da5e34d7ef1f842f14ad4d7cdd933b39"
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


def files(root):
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
                result[path.relative_to(root).as_posix()] = sha(path)
    return result


def job():
    return {k: os.getenv("GITHUB_" + k.upper()) for k in ("sha", "run_id", "job")}


def seal(root, source, revision, public=None):
    payload = files(root)
    require(not any(part.startswith(".") or part.endswith(".lock") for p in payload for part in Path(p).parts),
            "交付物不能包含构建锁或隐藏文件")
    require(not any(Path(p).suffix.lower() in {".pk8", ".key", ".pdb"} for p in payload),
            "交付物不能含私钥或调试符号")
    write_json(root / HEADER, dict(files=payload, source=source, revision=revision, publisher=public,
                                  producer=job()))
    return sha(root / HEADER)


def verify(root, expected):
    actual = files(root)
    require(actual.pop(HEADER, None) == expected, f"{root.name} 清单与独立记录的摘要不一致")
    header = json.loads((root / HEADER).read_bytes())
    require(actual == header["files"], f"{root.name} 的目录、程序或资产变化")
    return header


def run_frozen(live, voyage, output):
    # 仅在对照传输摘要之后导入随包提供的回放器。
    from frozen_player import replay
    return replay(live / "xgame-editor.exe", live / "package", voyage, output)


def run_xgc(live, voyage, output, public):
    output.mkdir()
    original = replay_xgc(live, live / "package", voyage, output, public)
    # 在独立接收目录模拟旧包已移走这一刻。发布锁不能混入受交付清单约束的 live。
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


def replay_xgc(live, package, voyage, output, public):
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
    return dict(summary=summary, trace_sha256=TRACE_SHA256)


def exercise(kit, out, frozen_sha256, xgc_sha256):
    kit, out = kit.resolve(strict=True), out.resolve()
    require(not out.is_relative_to(kit) and not kit.is_relative_to(out), "证据目录与交付目录重叠")
    frozen, new = kit / "frozen", kit / "xgc"
    require({p.name for p in kit.iterdir()} == {"frozen", "xgc"}, "交付根目录含额外文件")
    old = verify(frozen, frozen_sha256)
    candidate = verify(new, xgc_sha256)
    require(old["source"] == candidate["source"], "两端未使用同一份旧项目")
    require({"package/LanternHarbor.exe", "package/project.ron", "xgame-editor.exe"} <= old["files"].keys(),
            "缺少冻结的旧端程序或项目")
    require({"xgc-player.exe", "xgc.exe", "package/cook.json", "release.sig", "voyage-895.input"} <= candidate["files"].keys()
            and candidate["publisher"], "缺少 XGC 发布物或发布者")
    require("package/project.ron" not in candidate["files"] and "package/cook.json" not in old["files"],
            "新旧运行时输入混用")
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
    shutil.copytree(frozen, live)
    shutil.copytree(new, next_dir)
    verify(live, frozen_sha256)
    verify(next_dir, xgc_sha256)
    voyage = new / "voyage-895.input"
    before = run_frozen(live, voyage, out / "before")
    verify(live, frozen_sha256)
    live.rename(held)
    try:
        next_dir.rename(live)
        verify(live, xgc_sha256)
        current = run_xgc(live, voyage, out / "published", candidate["publisher"])
        verify(live, xgc_sha256)
    finally:
        # 发布失败也实际恢复并启动旧包。失败现场和回滚证据保留，但绝不落成功回执。
        if live.exists():
            live.rename(retired)
        held.rename(live)
        verify(live, frozen_sha256)
        after = run_frozen(live, voyage, out / "after")
        require(after == before, "旧端回滚前后的终态不一致")
        verify(live, frozen_sha256)
    verify(retired, xgc_sha256)
    verify(frozen, frozen_sha256)
    verify(new, xgc_sha256)
    result = dict(frozen_sha256=frozen_sha256, xgc_sha256=xgc_sha256, source=old["source"],
                  frozen_revision=old["revision"], xgc_revision=candidate["revision"],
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
    parser.add_argument("--frozen-sha256", required=True)
    parser.add_argument("--xgc-sha256", required=True)
    args = parser.parse_args()
    here = Path(__file__).resolve().parent
    require(here == (args.kit / "xgc").resolve(), "请直接运行交付包中的验收脚本")
    # -I 隔离当前目录及用户模块。只在核验通过后导入经过清单登记的旧端回放器。
    sys.path.insert(0, str(here))
    print(json.dumps(exercise(**vars(args)), ensure_ascii=False, sort_keys=True))


if __name__ == "__main__":
    main()
