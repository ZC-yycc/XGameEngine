"""从 LanternHarbor 原生项目构建并签发基包或灯塔脚本候选包。"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from isolation import TRACE_SHA256, files, require, seal
from publish_rollback_drill import candidate_script


HERE = Path(__file__).resolve().parent
XGC = HERE.parents[1]
FIXTURE = HERE.parent / "real-project"
PROJECT = FIXTURE / "LanternHarbor-xgc"
SCRIPT = "Scripts/lighthouse.lua"


def build_bins(root, names):
    # 按 Cargo 返回的程序路径取实物，避免假定 Cargo 的输出目录。
    command = ["cargo", "build", "--locked", "--message-format=json-render-diagnostics"]
    for package in names:
        command.extend(["-p", package])
    result = subprocess.run(command, cwd=root, stdout=subprocess.PIPE, check=True, encoding="utf8")
    bins = {}
    for item in map(json.loads, result.stdout.splitlines()):
        if item["reason"] == "compiler-artifact" and item.get("executable"):
            name = item["target"]["name"]
            if name in names.values():
                require(name not in bins, f"出现多个 {name} 程序")
                bins[name] = Path(item["executable"])
    require(set(bins) == set(names.values()), f"缺少构建产物：{names}")
    return bins


def prepare_project(destination):
    # 跨构建机统一文本换行。音频和模型保持原文，项目锁不进入构建副本。
    shutil.copytree(PROJECT, destination, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    for path in destination.rglob("*"):
        if path.suffix in (".lua", ".ron", ".xgc", ".meta", ".json", ".mat") and path.is_file():
            path.write_bytes(path.read_bytes().replace(b"\r\n", b"\n"))
    return candidate_script((destination / SCRIPT).read_text(encoding="utf8")).encode("utf8")


def run(work, *args):
    result = subprocess.run(args, cwd=work, capture_output=True, encoding="utf8",
                            stdin=subprocess.DEVNULL, timeout=180)
    require(result.returncode == 0, f"{args[1]} 退出 {result.returncode}\n{result.stderr[-1200:]}")
    return result.stdout.strip()


def sign_delivery(work, native, dest, bins):
    cli = bins["xgc"]
    # 发布锁只属于构建目录。不要直接在传输目录组包，上传时隐藏文件会被剔除。
    package = work / "release"
    check = run(work, cli, "check", native)
    require("project=LanternHarbor scenes=2 entities=43" in check and "problems=0" in check,
            "项目体检未覆盖预期场景和实体")
    run(work, cli, "pack", native, package)
    signature = dest / "release.sig"
    with TemporaryDirectory(dir=work) as private:
        key = Path(private) / "test.pk8"
        identity = run(work, cli, "publisher-keygen", key)
        require(run(work, cli, "sign-package", package, key, signature) == identity, "签发身份不一致")
    public = identity.removeprefix("publisher=")
    run(work, cli, "verify-package", package, "--publisher", public, signature)
    shutil.copytree(package, dest / "package")
    run(work, cli, "verify-package", dest / "package", "--publisher", public, signature)
    trace = FIXTURE / "inputs/voyage-895.trace"
    require(hashlib.sha256(trace.read_bytes().replace(b"\r\n", b"\n")).hexdigest() == TRACE_SHA256,
            "冻结轨迹与隔离脚本预期不一致")
    shutil.copyfile(bins["xgc-player"], dest / "xgc-player.exe")
    shutil.copyfile(cli, dest / "xgc.exe")
    voyage = FIXTURE / "inputs/voyage-895.input"
    (dest / voyage.name).write_bytes(voyage.read_bytes().replace(b"\r\n", b"\n"))
    return public


def produce(role, work, dest, revision, bins):
    require(not work.is_relative_to(dest) and not dest.is_relative_to(work), "输出与工作目录重叠")
    require(not work.is_relative_to(PROJECT) and not dest.is_relative_to(PROJECT), "不得在项目内构建交付副本")
    require(role in ("base", "current"), "交付角色未知")
    work.mkdir(parents=True)
    dest.mkdir(parents=True)
    source = work / "project"
    script = prepare_project(source)
    before = files(source)
    source_digest = hashlib.sha256(json.dumps(before, sort_keys=True).encode()).hexdigest()
    if role == "current":
        (source / SCRIPT).write_bytes(script)
        before[SCRIPT] = hashlib.sha256(script).hexdigest()
        for name in ("isolation.py", "switch_drill.py"):
            shutil.copyfile(HERE / name, dest / name)
    public = sign_delivery(work, source, dest, bins)
    require(before == files(source), "构建改写了项目内容")
    return seal(dest, source_digest, revision, public)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("role", choices=("base", "current"))
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--dest", type=Path, required=True)
    args = parser.parse_args()
    names = {"xgc-cli": "xgc", "xgc-player": "xgc-player"}
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=XGC, encoding="utf8").strip()
    digest = produce(args.role, args.work.resolve(), args.dest.resolve(), revision, build_bins(XGC, names))
    print(f"{args.role} revision={revision} sha256={digest}")
    if os.getenv("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf8") as output:
            output.write(f"sha256={digest}\n")


if __name__ == "__main__":
    main()
