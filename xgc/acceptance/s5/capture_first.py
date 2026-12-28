"""用新目录和无缓冲复制采集 S5 首遍。采集结束后才计算资产指纹，避免预热。"""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import uuid

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from program_image import checked_image, digest

ROOT = Path(os.environ["XGC_S5_ROOT"]) if "XGC_S5_ROOT" in os.environ else HERE.parents[2] / "tmp" / "xgc-s5"
if not ROOT.is_absolute():
    raise ValueError("XGC_S5_ROOT 必须为绝对路径")
ASSETS = "assets-2gib"


def environment(window):
    env = {k: v for k, v in os.environ.items() if not k.startswith("XGC_S5_")}
    # 新进程不会从 Cargo 推断接收机路径。源夹具、独立副本和 Rust 会话共用采集器的根目录。
    env.update(XGC_S5_ROOT=str(ROOT), XGC_S5_PROFILE="2gib", XGC_S5_GPU_TIMESTAMPS="1")
    if window:
        env["XGC_S5_WINDOW"] = "1"
    return env


def check_fixture_size(directory):
    # 联合采集开跑前和每份副本启动前都只查元数据，避免预读污染首次遍历。
    files = list(directory.iterdir())
    expected = {"camera.lua", "fixture-ready", *(f"zone-{n:03}.glb" for n in range(128))}
    if {f.name for f in files} != expected or sum(f.stat().st_size for f in files) != 2_148_041_944:
        raise ValueError(f"夹具不完整 {directory}")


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
    check_fixture_size(target)
    env = environment(window)
    env["XGC_S5_SESSION"] = session
    return work, env


def fresh_image(exe, work):
    # 首次启动对照要求不同的文件名。新副本同样必须通过普通和无缓冲校验。
    image = work / f"{work.name}.exe"
    with exe.open("rb") as src, image.open("xb") as dst:
        shutil.copyfileobj(src, dst)
    return image


def capture(exe, window, session, expected, *, fresh=False):
    work, env = prepare(window, session)
    if fresh:
        exe = fresh_image(exe, work)
    log = work / "streaming.log"
    try:
        with checked_image(exe, expected, work / "image-check.json"), log.open("xb") as output:
            subprocess.run([exe, "streaming", "--exact", "--ignored", "--nocapture",
                            "--test-threads=1"], env=env, stdout=output,
                           stderr=subprocess.STDOUT, check=True)
    except subprocess.CalledProcessError as failure:
        try:
            preserve_failed_read(work, log.read_text(encoding="utf8", errors="replace"))
        except (OSError, ValueError, AssertionError) as error:
            failure.add_note(f"未完成读取取证 {error}")
        raise
    return work, log.read_text(encoding="utf8")


def preserve_failed_read(work, log, *, inventory=False):
    """先留住普通复读的结果。无缓冲复制可能改变随后读取的内容。"""
    # 预取的模型可能不在报错帧内，甚至该次遍历没有任何可见帧报错。
    # 只认本轮解码器点名的分区，不把日志中的任意路径交给复制程序。
    matches = re.findall(r"^S5 decode_failed model=(zone-([0-9]{3})\.glb) worker=", log, re.M)
    names = dict.fromkeys(name for name, zone in matches if int(zone) < 128)
    source = work / ASSETS
    observed = {}
    if names:
        cached = work / "post-failure"
        cached.mkdir()
        for name in names:
            observed[name] = inspect_file(source / name, cached / f"{name}.gz")
    if inventory:
        # 显存组还需整份清单。直接复用已留样的原文摘要，不能再读一次覆盖第一次的结果。
        files = manifest(source, observed) if observed else manifest(source)
        (work / "inputs.json").write_text(json.dumps(files, indent=2), encoding="utf8")
    if not names:
        return
    direct = work / "direct"
    direct.mkdir()
    with (work / "direct-copy.log").open("xb") as output:
        for name in names:
            result = subprocess.run(["robocopy.exe", source, direct, name, "/J", "/R:0", "/W:0",
                                     "/NP", "/NFL", "/NDL"], stdout=output, stderr=subprocess.STDOUT)
            if result.returncode != 1:
                raise ValueError(f"无缓冲复制 {name} 退出码 {result.returncode}")
            write_payload(direct / f"{name}.gz", (direct / name).read_bytes())
    # 分区 67 的普通复读在 /J 前后不同。留住最后一次观察，不以它回填原清单或重试。
    after = work / "after-direct"
    after.mkdir()
    for name in names:
        inspect_file(source / name, after / f"{name}.gz")


def inspect_file(path, snapshot=None):
    info = path.stat()
    sha = digest(path) if snapshot is None else write_payload(snapshot, path.read_bytes())
    after = path.stat()
    if (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns) != (
            after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns):
        raise ValueError(f"校验期间夹具发生变化 {path}")
    return [path.name, info.st_size, sha, f"{info.st_dev:x}:{info.st_ino:x}"]


def manifest(directory, observed=None):
    return [observed[p.name] if observed and p.name in observed else inspect_file(p)
            for p in sorted(directory.iterdir())]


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
    originals = manifest(ROOT / ASSETS)
    source = fingerprint(originals, identities)
    for work, log, output, exe_sha in captures:
        files = manifest(work / ASSETS)
        assert fingerprint(files, identities) == source
        run, = work.glob("2gib-*")
        trace = dict(inputs=files, source_ids=[r[3] for r in originals])
        archive_round(run, log, output / work.name, exe_sha, source, trace=trace)


def write_payload(path, raw):
    path.write_bytes(gzip.compress(raw, mtime=0))
    return hashlib.sha256(raw).hexdigest()


def archive_round(run, log, dest, exe_sha, source, *, trace, polled=False):
    assert "test result: ok. 1 passed; 0 failed; 0 ignored;" in log
    assert "S5 decode_failed" not in log
    reported = Path(re.search(r"S5 run_dir=(.+)", log)[1])
    assert reported.samefile(run) and reported.name == run.name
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
    # Rust 可能输出含 Windows 长路径前缀的目录。先对照文件身份，再按日志里的原写法脱敏。
    relative = f"{dest.name}\\{run.name}"
    trace["benchmark_log"] = log.replace(str(reported), relative).splitlines()
    kind = "memory" if polled else "trace"
    raw = (json.dumps(trace, ensure_ascii=False, indent=2) + "\n").encode()
    receipt[f"{kind}_sha256"] = write_payload(dest / f"{kind}.json.gz", raw)
    (dest / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n",
                                       encoding="utf8", newline="\n")
    print(dest.name, source, flush=True)


def capture_series(binaries, hashes, output, mode, *, fresh=False):
    paired = "base" in binaries
    if set(binaries) != set(hashes) or len(set(hashes.values())) != len(binaries):
        raise ValueError("两端程序内容相同或清单不符")
    output.mkdir()
    if paired:
        for side in binaries:
            (output / side).mkdir()
    prefix = f"session-first-{mode}-{uuid.uuid4().hex}"
    runs = []
    for i in range(1, 6):
        order = ("head",)
        if paired:
            order = ("base", "head") if i % 2 else ("head", "base")
        for side in order:
            name = f"{prefix}-{i}-{side}"
            print(name, flush=True)
            work, log = capture(binaries[side], mode == "window", name, hashes[side], fresh=fresh)
            runs.append((work, log, output / side if paired else output, hashes[side]))
    archive(runs)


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
    capture_series(binaries, hashes, args.output, args.mode)
    raise SystemExit(0 if verify_series(args.output, args.mode, bool(args.base)) else 1)
