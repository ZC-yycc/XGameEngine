"""用新目录和无缓冲复制采集 S5 首遍。采集结束后才计算资产指纹，避免预热。"""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import uuid

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2] / "tmp" / "xgc-s5"
ASSETS = "assets-2gib"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def environment(window):
    env = {k: v for k, v in os.environ.items() if not k.startswith("XGC_S5_")}
    env.update(XGC_S5_PROFILE="2gib", XGC_S5_GPU_TIMESTAMPS="1")
    if window:
        env["XGC_S5_WINDOW"] = "1"
    return env


def prepare(window, session):
    work = ROOT / session
    work.mkdir()
    target = work / ASSETS
    copy = subprocess.run([
        "robocopy.exe", ROOT / ASSETS, target, "*.glb", "camera.lua", "fixture-ready",
        "/J", "/R:0", "/W:0", "/NP", "/NFL", "/NDL",
    ], stdout=subprocess.PIPE)
    (work / "copy.log").write_bytes(copy.stdout)
    # 只接受全部文件均为新增，不能将跳过旧文件、额外文件或不匹配视作新样本。
    if copy.returncode != 1:
        raise RuntimeError(f"复制退出码 {copy.returncode}，请查 {work / 'copy.log'}")
    files = list(target.iterdir())
    if len(files) != 130 or sum(f.stat().st_size for f in files) != 2_148_041_944:
        raise ValueError("夹具不完整")
    env = environment(window)
    env["XGC_S5_SESSION"] = session
    return work, env


def capture(exe, window, session):
    work, env = prepare(window, session)
    log = work / "streaming.log"
    try:
        with log.open("xb") as output:
            subprocess.run([exe, "streaming", "--exact", "--ignored", "--nocapture",
                            "--test-threads=1"], env=env, stdout=output,
                           stderr=subprocess.STDOUT, check=True)
    except subprocess.CalledProcessError as failure:
        try:
            preserve_failed_read(work, log.read_text(encoding="utf8", errors="replace"), window)
        except (OSError, ValueError, AssertionError) as error:
            failure.add_note(f"未完成读取取证 {error}")
        raise
    return work, log.read_text(encoding="utf8")


def preserve_failed_read(work, log, window):
    """先留住缓存中的原样字节。无缓冲复制可能改变随后普通读取的结果。"""
    match = re.search(r"第 (\d+) 步渲染失败[^\n]*PNG 解码失败[^\n]*CRC error", log)
    if not match:
        return
    from verify import verify

    mode = "window" if window else "headless"
    # 出错时末批逐帧记录可能尚未落盘，用已验证的固定轨迹定位本步可见模型。
    reference, _, _ = verify(HERE / "rounds-release" / f"new-{mode}-r1.summary.json", None)
    step = int(match[1])
    if step >= len(reference) or reference[step][0] is None:
        raise ValueError(f"第 {step} 步没有可见分区")
    name = f"zone-{reference[step][0]:03}.glb"
    source = work / ASSETS
    write_payload(work / "post-failure.glb.gz", (source / name).read_bytes())
    direct = work / "direct"
    direct.mkdir()
    with (work / "direct-copy.log").open("xb") as output:
        result = subprocess.run(["robocopy.exe", source, direct, name, "/J", "/R:0", "/W:0",
                                 "/NP", "/NFL", "/NDL"], stdout=output, stderr=subprocess.STDOUT)
    if result.returncode != 1:
        raise ValueError(f"无缓冲复制 {name} 退出码 {result.returncode}")
    write_payload(work / "unbuffered.glb.gz", (direct / name).read_bytes())


def manifest(directory):
    rows = []
    for path in sorted(directory.iterdir()):
        info = path.stat()
        sha = digest(path)
        after = path.stat()
        if (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns) != (
                after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns):
            raise ValueError(f"校验期间夹具发生变化 {path}")
        rows.append([path.name, info.st_size, sha, f"{info.st_dev:x}:{info.st_ino:x}"])
    return rows


def fingerprint(rows, identities):
    assert len(rows) == 130 and sum(row[1] for row in rows) == 2_148_041_944
    result = hashlib.sha256()
    for name, size, sha, key in rows:
        if not re.fullmatch(r"(?:0|[1-9a-f][0-9a-f]*):[1-9a-f][0-9a-f]*", key) or key in identities:
            raise ValueError(f"夹具没有独立文件身份 {name}")
        identities.add(key)
        result.update(f"{name} {size} {sha}\n".encode())
    return result.hexdigest()


def archive(captures):
    identities = set()
    source = fingerprint(manifest(ROOT / ASSETS), identities)
    for work, log, output, exe_sha in captures:
        assert fingerprint(manifest(work / ASSETS), identities) == source
        run, = work.glob("2gib-*")
        archive_round(run, log, output / work.name, exe_sha, source)


def write_payload(path, raw):
    path.write_bytes(gzip.compress(raw, mtime=0))
    return hashlib.sha256(raw).hexdigest()


def archive_round(run, log, dest, exe_sha, source, *, memory=None):
    assert "test result: ok. 1 passed; 0 failed; 0 ignored;" in log
    assert Path(re.search(r"frames_tsv=(.+)", log)[1]).samefile(run / "frames.tsv")
    dest.mkdir()
    final = re.search(r"^(S5 first_use_zones=.+?) frames_tsv=", log, re.M)[1]
    receipt = dict(session=dest.name, run=run.name, exe_sha256=exe_sha,
                   fixture_sha256=source, copy="robocopy /J", sha256={},
                   profile=re.search(r"^S5 profile=.+", log, re.M)[0],
                   surface=next((s for s in log.splitlines() if s.startswith("XGC S5 ")), None),
                   final=final)
    startup = [line for line in log.splitlines() if line.startswith("S5 startup_ns=")]
    if startup:
        receipt["startup"], = startup
    tables = ["frames", "gpu"]
    if receipt["surface"]:
        tables.append("present")
    for name in tables:
        raw = (run / f"{name}.tsv").read_bytes()
        receipt["sha256"][name] = write_payload(dest / f"{name}.tsv.gz", raw)
    if memory is not None:
        # 使用原始绝对路径匹配帧表后再去掉机器名和目录，保留运行标识。
        relative = f"{dest.name}\\{run.name}"
        memory["benchmark_log"] = log.replace(str(run), relative).splitlines()
        raw = (json.dumps(memory, ensure_ascii=False, indent=2) + "\n").encode()
        receipt["memory_sha256"] = write_payload(dest / "memory.json.gz", raw)
    (dest / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n",
                                       encoding="utf8", newline="\n")
    print(dest.name, source, flush=True)


if __name__ == "__main__":
    from first import verify_series

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path, help="本工作区构建的 Release streaming 测试程序")
    parser.add_argument("output", type=Path, help="新建的证据目录")
    parser.add_argument("--mode", choices=["window", "headless"], required=True)
    parser.add_argument("--base", type=Path, help="与同一工作区另存的基线程序交替采样五对")
    args = parser.parse_args()
    if not __debug__:
        parser.error("验收必须启用 Python 断言")
    binaries = {"head": args.exe.resolve(strict=True)}
    if args.base:
        binaries["base"] = args.base.resolve(strict=True)
    hashes = {side: digest(exe) for side, exe in binaries.items()}
    if len(set(hashes.values())) != len(hashes):
        parser.error("两端程序内容相同")
    args.output.mkdir()
    if args.base:
        for side in binaries:
            (args.output / side).mkdir()
    prefix = f"session-first-{args.mode}-{uuid.uuid4().hex}"
    runs = []
    for i in range(1, 6):
        order = ("head",)
        if args.base:
            order = ("base", "head") if i % 2 else ("head", "base")
        for side in order:
            name = f"{prefix}-{i}-{side}"
            print(name, flush=True)
            exe = binaries[side]
            assert digest(exe) == hashes[side]
            work, log = capture(exe, args.mode == "window", name)
            assert digest(exe) == hashes[side]
            runs.append((work, log, args.output / side if args.base else args.output, hashes[side]))
    archive(runs)
    raise SystemExit(0 if verify_series(args.output, args.mode, bool(args.base)) else 1)
