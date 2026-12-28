"""从同一份冻结项目分别构建旧引擎发布包和迁移后的 XGC 包，供无源码的验收机使用。"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from isolation import TRACE_SHA256, files, require, seal, sha


HERE = Path(__file__).resolve().parent
XGC = HERE.parents[1]
FIXTURE = HERE.parent / "real-project"


def build_bins(root, names):
    # 按 Cargo 返回的程序路径取实物，兼容自定输出目录。两套 workspace 各自编译。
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


def prepare(work):
    project = work / "source"
    shutil.copytree(FIXTURE / "LanternHarbor", project)
    # 冻结同一批源文件。只规整已知文本，模型与音频不能随 Git 换行设置改变。
    for file in project.rglob("*"):
        if file.is_file() and file.suffix in {".lua", ".ron", ".meta", ".mat"}:
            file.write_bytes(file.read_bytes().replace(b"\r\n", b"\n"))
    return project


def run(work, *args):
    result = subprocess.run(args, cwd=work, capture_output=True, encoding="utf8",
                            stdin=subprocess.DEVNULL, timeout=180)
    require(result.returncode == 0, f"{args[1]} 退出 {result.returncode}\n{result.stderr[-1200:]}")
    return result.stdout.strip()


def freeze(work, source, dest, bins):
    editor = bins["xgame-editor"]
    run(work, editor, "--check", source)
    run(work, editor, "--build", source)
    package = source / "Build/LanternHarbor"
    require(sha(package / "LanternHarbor.exe") == sha(bins["xgame-game"]),
            "旧包播放器与指定构建不一致")
    shutil.copytree(package, dest / "package")
    shutil.copyfile(editor, dest / "xgame-editor.exe")


def migrate(work, source, dest, bins):
    cli = bins["xgc"]
    native = work / "migrated"
    # 发布锁只属于构建目录。不要直接在传输目录组包，上传时隐藏文件会被剔除。
    package = work / "release"
    run(work, cli, "migrate", source, native, "--dry-run")
    require(not native.exists(), "干跑改写了目标目录")
    run(work, cli, "migrate", source, native)
    check = run(work, cli, "check", native)
    require("project=LanternHarbor scenes=2 entities=43" in check and "problems=0" in check,
            "迁移体检未覆盖预期场景和实体")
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
    trace = HERE / "evidence/drill/replays/v1/trace.txt"
    require(hashlib.sha256(trace.read_bytes().replace(b"\r\n", b"\n")).hexdigest() == TRACE_SHA256,
            "冻结轨迹与隔离脚本预期不一致")
    shutil.copyfile(bins["xgc-player"], dest / "xgc-player.exe")
    shutil.copyfile(cli, dest / "xgc.exe")
    for name in ("isolation.py", "frozen_player.py", "switch_drill.py"):
        shutil.copyfile(HERE / name, dest / name)
    voyage = FIXTURE / "inputs/voyage-895.input"
    (dest / voyage.name).write_bytes(voyage.read_bytes().replace(b"\r\n", b"\n"))
    return public


def produce(role, work, dest, revision, bins):
    require(not work.is_relative_to(dest) and not dest.is_relative_to(work), "输出与工作目录重叠")
    work.mkdir(parents=True)
    dest.mkdir(parents=True)
    source = prepare(work)
    before = files(source)
    source_digest = hashlib.sha256(json.dumps(before, sort_keys=True).encode()).hexdigest()
    if role == "frozen":
        # 旧端构建只在 Build 内产生输出。用另一个副本，避免改写迁移输入。
        copy = work / "build-input"
        shutil.copytree(source, copy)
        freeze(work, copy, dest, bins)
        require({k: v for k, v in files(copy).items() if not k.startswith("Build/")} == before,
                "旧端发布改写了项目内容")
        public = None
    else:
        public = migrate(work, source, dest, bins)
    require(before == files(source), "原项目发生变化")
    return seal(dest, source_digest, revision, public)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("role", choices=("frozen", "xgc"))
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--dest", type=Path, required=True)
    parser.add_argument("--frozen-root", type=Path, help="旧端必须另行检出冻结版本")
    args = parser.parse_args()
    if args.role == "frozen":
        if args.frozen_root is None:
            parser.error("旧端演练需要 --frozen-root 指向独立检出目录")
        root = args.frozen_root.resolve(strict=True)
        names = {"xgame-editor": "xgame-editor", "xgame-game": "xgame-game"}
    else:
        root = XGC
        names = {"xgc-cli": "xgc", "xgc-player": "xgc-player"}
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, encoding="utf8").strip()
    if args.role == "frozen":
        require(revision == "1734c51274954fe6c8e78453755a16d57de23fb8", "旧端与冻结版本不符")
        subprocess.run(["git", "diff", "--quiet", "HEAD", "--", "crates", "Cargo.toml", "Cargo.lock"],
                       cwd=root, check=True)
    digest = produce(args.role, args.work.resolve(), args.dest.resolve(), revision, build_bins(root, names))
    print(f"{args.role} revision={revision} sha256={digest}")
    if os.getenv("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf8") as output:
            output.write(f"sha256={digest}\n")


if __name__ == "__main__":
    main()
