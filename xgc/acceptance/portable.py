"""构建或使用六场景中档离线包。接收机只生成数据、采集和复核，不需要检出仓库或安装 Rust。"""

import argparse
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import zipfile

HERE = Path(__file__).resolve().parent
# 不复制历史计时结果。只携带画面、资产和预热轨迹验收依赖的参考。
SUPPORT = (
    "portable.py", "matrix.py", "program_image.py", "series.py", "measure-memory.ps1",
    "wddm.py", "systems.py", "editor.py", "crowd.py", "city.py", "cold.py", "paired_images.py",
    "s1/startup.py", "s1/window.py", "s1/evidence/s1-visibility-20261226.json",
    "s1/evidence/shared-load-20261226/inputs.json", "s3/evidence/shared-load-20261226/inputs.json",
    "s5/capture_first.py", "s5/first.py", "s5/streaming.py", "s5/memory.py",
    "s5/verify.py", "s5/verify-gpu.py",
    *(f"s5/rounds-release/new-{mode}-r1.{suffix}"
      for mode in ("headless", "window") for suffix in ("summary.json", "frames.tsv.gz")),
)


def write_kit(archive, paths, commit, compiler):
    from program_image import digest

    sources = {f"acceptance/{name}": HERE / name for name in SUPPORT}
    sources.update({f"bin/{role}.exe": path for role, path in paths.items()})
    files = {name: digest(path) for name, path in sources.items()}
    # 接收端只带操作步骤，避免在两份说明里各维护一套命令。
    manual = (HERE / "README.md").read_text(encoding="utf8").split("#### 接收机操作\n", 1)[1]
    manual = ("# XGC M5\n" + manual.split("\n### ", 1)[0]).encode("utf8")
    files["README.md"] = hashlib.sha256(manual).hexdigest()
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED) as target:
        target.writestr("README.md", manual)
        for name, path in sources.items():
            target.write(path, name)
        target.writestr("kit.json", json.dumps(dict(commit=commit, compiler=compiler, files=files),
                                               sort_keys=True, indent=2))
    # 传输前从压缩包重读，防止并行构建改写先前登记过的程序。
    with zipfile.ZipFile(archive) as kit:
        for name, expected in files.items():
            with kit.open(name) as data:
                if hashlib.file_digest(data, "sha256").hexdigest() != expected:
                    raise ValueError(f"封装期间文件改变 {name}")
    return digest(archive)


def build(archive):
    import matrix

    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=HERE, encoding="utf8").strip()
    compiler = subprocess.check_output(["rustc", "-Vv"], cwd=HERE, encoding="utf8").strip()
    paths = matrix.build(matrix.PROGRAMS)
    sha = write_kit(archive, paths, commit, compiler)
    print(f"{archive.name} commit={commit} sha256={sha}")
    if os.getenv("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf8") as output:
            output.write(f"sha256={sha}\n")


def inventory(kit):
    # 外层 ZIP 的 SHA-256 由构建任务单独传递，包内清单用来发现解压或搬迁后的变化。
    raw = (kit / "kit.json").read_bytes()
    meta = json.loads(raw)
    files = meta["files"]
    if not re.fullmatch("[a-f0-9]{40}", meta["commit"]) or not meta["compiler"]:
        raise ValueError("缺少构建标识")
    found = set()
    for path in kit.rglob("*"):
        info = path.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError(f"离线包不接受链接 {path}")
        if stat.S_ISDIR(info.st_mode) or path == kit / "kit.json":
            continue
        name = path.relative_to(kit).as_posix()
        if not stat.S_ISREG(info.st_mode) or name not in files:
            raise ValueError(f"离线包中有额外文件 {name}")
        with path.open("rb") as data:
            if hashlib.file_digest(data, "sha256").hexdigest() != files[name]:
                raise ValueError(f"离线包文件改变 {name}")
        found.add(name)
    if found != set(files):
        raise ValueError("离线包不完整")

    import matrix
    paths = {key: kit / "bin" / f"{key}.exe" for key in matrix.PROGRAMS}
    if found != {"README.md", *(f"acceptance/{name}" for name in SUPPORT), *(f"bin/{k}.exe" for k in paths)}:
        raise ValueError("交付文件集合与六场景要求不符")
    pins = {key: files[f"bin/{key}.exe"] for key in paths}
    if len(set(pins.values())) != len(paths):
        raise ValueError("多个程序内容重复")
    return paths, pins, dict(kit=hashlib.sha256(raw).hexdigest(), commit=meta["commit"],
                             compiler=meta["compiler"])


def configure(kit, work):
    if kit.is_relative_to(work) or work.is_relative_to(kit):
        raise ValueError("工作目录与离线包重叠")
    # 在导入各场景前统一指定路径。父进程残留的采样数、窗口开关和会话名都不能进入本轮。
    for name in list(os.environ):
        if re.match(r"^XGC_S[1-6]_", name):
            del os.environ[name]
    os.environ["XGC_S5_ROOT"] = str(work / "tmp/xgc-s5")


def probe(exe, cases):
    if not cases:
        output = subprocess.check_output([exe, "check"], encoding="utf8", timeout=60)
        if not re.fullmatch(r"check: [1-9]\d* 个组件，schema 语义 OK", output.strip()):
            raise ValueError("打包工具体检失败")
        return
    # libtest 筛不到任何测试时也能退出 0。必须逐一找到采集器实际要调用的测试。
    lines = subprocess.check_output([exe, "--ignored", "--list"], encoding="utf8", timeout=60).splitlines()
    for case in cases:
        if lines.count(f"{case}: test") != 1:
            raise ValueError(f"{exe.name} 缺少入口 {case}")


def check_cpu(work, paths):
    import systems

    # 在无显卡的接收机上也能真正执行物理和脚本，验证工作量、哈希与分配。
    # 这些单次进程不属于五轮实测，独立存放，不对其耗时判定预算。
    samples = {}
    for role in ("physics_yard", "script_city"):
        for case in systems.CASES[role]:
            log = work / f"{case}.log"
            cmd = [paths[role], case, "--exact", "--ignored", "--nocapture", "--test-threads=1"]
            with log.open("xb") as out:
                subprocess.run(cmd, cwd=work, env=dict(os.environ, XGC_S2_SAMPLES="24"),
                               stdout=out, stderr=subprocess.STDOUT, check=True)
            samples[case] = systems.check_case(log.read_text(encoding="utf8"), case)
    for yard in (True, False):
        systems.cpu(samples.__getitem__, yard)


def prepare_inputs(work, paths, pins):
    import cold
    import matrix
    from matrix import capture_first as source, systems
    from program_image import checked_image

    root = work / "tmp/xgc-s5"
    if source.ROOT != root:
        raise ValueError("采集器未绑定到离线工作目录")
    root.mkdir(parents=True)
    tests = {
        **systems.CASES, "editor": [matrix.editor.CASE], "crowd": [matrix.crowd.CASE],
        "window": ["static_city_window"], "render": ["static_city"], "streaming": ["streaming"],
        "player": [cold.test(None, case, count)[1]
                   for count in (200000, 500) for case in ("prepare", "cold")],
        "cli": [],
    }
    with ExitStack() as locks:
        for name, exe in paths.items():
            locks.enter_context(checked_image(exe, pins[name], work / f"{name}-check.json"))
            probe(exe, tests[name])
        check_cpu(work, paths)
        # 只生成源夹具。计时用的 15 份无缓冲副本仍须在各自进程启动前新建。
        env = dict(os.environ, XGC_S5_PROFILE="prepare-2gib")
        command = [paths["streaming"], "streaming", "--exact", "--ignored", "--nocapture", "--test-threads=1"]
        with (work / "prepare.log").open("xb") as out:
            subprocess.run(command, cwd=work, stdout=out, stderr=subprocess.STDOUT, env=env, check=True)
        systems.check_case((work / "prepare.log").read_text(encoding="utf8"), "streaming")
        source.check_fixture_size(root / source.ASSETS)
        return source.fingerprint(source.manifest(root / source.ASSETS), set())


def prepare(work, paths, pins, meta):
    from first import FIXTURE

    work.mkdir(parents=True)
    if prepare_inputs(work, paths, pins) != FIXTURE:
        raise ValueError("生成的 S5 夹具与固定参考不符")
    with (work / "ready.json").open("x", encoding="utf8") as output:
        json.dump(dict(**meta, binaries=pins, fixture=FIXTURE), output, indent=2)
    print(f"已准备 {len(paths)} 份程序和 S5 源夹具，未执行六场景计时。{meta['commit']} {FIXTURE}")


def capture(work, paths, pins, meta):
    import matrix
    from first import FIXTURE

    if json.loads((work / "ready.json").read_bytes()) != dict(**meta, binaries=pins, fixture=FIXTURE):
        raise ValueError("准备记录与本次离线包不同")
    output = work / "evidence"
    matrix.capture(output, supplied=(paths, pins))
    return matrix.verify(output, expected=pins)


def main():
    if not __debug__:
        raise RuntimeError("验收必须启用 Python 断言")
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_mutually_exclusive_group(required=True)
    actions.add_argument("--build", type=Path, metavar="ZIP")
    actions.add_argument("--prepare", type=Path, metavar="工作目录")
    actions.add_argument("--capture", type=Path, metavar="工作目录")
    actions.add_argument("--verify", type=Path, metavar="证据目录")
    args = parser.parse_args()
    sys.path.insert(0, str(HERE))
    if args.build:
        build(args.build)
        return
    work = (args.prepare or args.capture or args.verify).resolve()
    kit = HERE.parent
    configure(kit, work)
    paths, pins, meta = inventory(kit)
    if args.prepare:
        prepare(work, paths, pins, meta)
        return
    if args.capture:
        result = capture(work, paths, pins, meta)
    else:
        import matrix
        result = matrix.verify(work, expected=pins)
    print(json.dumps(dict(**result, **meta), ensure_ascii=False))


if __name__ == "__main__":
    main()
