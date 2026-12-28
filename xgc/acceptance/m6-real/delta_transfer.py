"""LanternHarbor 两次独立构建之间只传增量、测试签名和回执，不替代物理机回滚验收。"""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
from tempfile import TemporaryDirectory

from publish_rollback_drill import (
    V2_HUD_FROM, V2_HUD_TO, V2_LOG_FROM, V2_LOG_TO, manifest, sha256_file,
)

PROJECT = Path(__file__).resolve().parents[1] / "real-project/LanternHarbor-xgc"
SCRIPT = "Scripts/lighthouse.lua"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def write_json(path, data):
    with path.open("x", encoding="utf8", newline="\n") as stream:
        json.dump(data, stream, ensure_ascii=False, indent=2, sort_keys=True)
        stream.write("\n")


def prepare_project(destination):
    # Windows 两次检出的 core.autocrlf 可能不同。只在项目副本中规整已知文本，
    # 即使音频和模型的原文也含 CRLF，二进制内容仍须保持原样。
    shutil.copytree(PROJECT, destination, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    for path in destination.rglob("*"):
        if path.suffix in (".lua", ".ron", ".xgc", ".meta", ".json", ".mat") and path.is_file():
            path.write_bytes(path.read_bytes().replace(b"\r\n", b"\n"))
    text = (destination / SCRIPT).read_text(encoding="utf8")
    for old, new in [(V2_LOG_FROM, V2_LOG_TO), (V2_HUD_FROM, V2_HUD_TO)]:
        require(text.count(old) == 1 and new not in text, "灯塔脚本与冻结演练的修改锚点不符")
        text = text.replace(old, new)
    return text.encode("utf8")


def check_tree(root, files):
    expected = set(files)
    for path in list(expected):
        expected.update(parent.as_posix() for parent in Path(path).parents)
    expected.discard(".")
    found = set()
    for path in root.rglob("*"):
        attrs = getattr(path.lstat(), "st_file_attributes", 0)
        require(not path.is_symlink() and not attrs & stat.FILE_ATTRIBUTE_REPARSE_POINT, "验收产物不能含链接")
        found.add(path.relative_to(root).as_posix())
    require(found == expected, f"{root.name} 清单不一致，额外或缺失的路径为 {found ^ expected}")


def snapshot(package):
    cooked = json.loads((package / "cook.json").read_bytes())
    require(cooked["version"] == 4, "本次验收需要 v4 清单")
    check_tree(package, ["cook.json", *(f["path"] for f in cooked["files"])])
    files, digest = manifest(package)
    # 沿用发布回滚演练的原文摘要，额外比较 cook.json 本身的字节和完整文件集合。
    return cooked, dict(files=files, file_count=len(files), aggregate_sha256=digest,
                        package_bytes=sum(f["size"] for f in files), signature=cooked["signature"])


def check_transfer(transfer, base, target, script, *, received):
    delta = transfer / "delta"
    header = json.loads((delta / "delta.json").read_bytes())
    require(header == {"version": 1, "base": base["signature"], "target": target},
            "增量没有精确绑定基包和完整目标清单")
    before = {entry["path"]: entry for entry in base["files"]}
    after = {entry["path"]: entry for entry in target["files"]}
    require(target == dict(base, signature=target["signature"], files=target["files"])
            and before.keys() == after.keys() and {p for p in after if before[p] != after[p]} == {SCRIPT},
            "本次演练只允许灯塔脚本发生变化")
    blob = after[SCRIPT]["hash"]
    require(re.fullmatch("[0-9a-f]{64}", blob), "目标文件的内容摘要格式错误")
    files = ["release.sig", "delta/delta.json", f"delta/blobs/{blob}"]
    check_tree(transfer, files + (["receipt.json"] if received else []))
    require((delta / "blobs" / blob).read_bytes() == script, "增量内容与候选灯塔脚本不同")
    require((transfer / "release.sig").stat().st_size == 64, "签名长度异常")
    return dict(blob=blob, blob_count=1, blob_bytes=len(script), reused_files=len(after) - 1,
                delta_sha256=sha256_file(delta / "delta.json"),
                signature_sha256=sha256_file(transfer / "release.sig"))


def verify_run(run, package, public, signature):
    proof = ["--publisher", public, signature]
    run("verify-package", package, *proof)
    result = run("run-cooked", package, "60", *proof)
    match = re.fullmatch(r"run-cooked: frames=60 entities=(\d+) scripts=(\d+) hash=([0-9a-f]{16})", result)
    require(match and int(match[1]) > 0 and int(match[2]) > 0, "未拿到有效的 60 帧带脚本运行结果")
    return result


def produce(work, transfer, run, job, base, script):
    base_cooked, original = base
    transfer.mkdir(parents=True)
    package = work / "base"
    catalog = work / "export/cook.json"
    catalog.parent.mkdir()
    shutil.copyfile(package / "cook.json", catalog)
    package.rename(work / "frozen")
    source, delta, full = work / "project", work / "delta", work / "full"
    (source / SCRIPT).write_bytes(script)
    # 先仅凭清单生成增量，再独立全量组包。发布锁文件留在本机工作目录。
    run("pack", source, delta, "--delta-from", catalog)
    run("pack", source, full)
    target, snapshot_full = snapshot(full)
    shutil.copytree(delta, transfer / "delta")
    signature = transfer / "release.sig"
    with TemporaryDirectory(dir=work) as private:
        key = Path(private) / "test.pk8"
        identity = run("publisher-keygen", key)
        require(re.fullmatch(r"publisher=[0-9a-f]{64}", identity), "生成测试公钥失败")
        require(run("sign-package", full, key, signature) == identity, "签发公钥不符")
    # 私钥在验签前已离开工作目录。随包公钥只供此 CI 夹具，正式发布须独立固定公钥。
    public = identity.removeprefix("publisher=")
    played = verify_run(run, full, public, signature)
    summary = check_transfer(transfer, base_cooked, target, script, received=False)
    receipt = dict(producer=job, test_public_key=public, transfer=summary,
                   base=original, target=snapshot_full, playback=played)
    write_json(transfer / "receipt.json", receipt)
    return summary


def consume(work, transfer, run, job, base, script):
    base_cooked, original = base
    receipt = json.loads((transfer / "receipt.json").read_bytes())
    require(receipt["base"] == original, "接收端独立构建的基版与发送端不同")
    sender = receipt["producer"]
    if job["job"] and sender["job"]:
        require(job["run_id"] == sender["run_id"] and job["commit"] == sender["commit"]
                and job["job"] != sender["job"], "需要同一提交、同一轮 CI 中的两个不同任务")
    signature, public = transfer / "release.sig", receipt["test_public_key"]
    package, output = work / "base", work / "applied"
    run("apply-delta", package, transfer / "delta", output, "--publisher", public, signature)
    target, actual = snapshot(output)
    require(actual == receipt["target"], "增量还原包与发送端完整目标包的原文不同")
    require(snapshot(package) == base, "应用增量改变了基包")
    summary = check_transfer(transfer, base_cooked, target, script, received=True)
    require(summary == receipt["transfer"], "收到的增量与签名不符合发送端回执")
    played = verify_run(run, output, public, signature)
    require(played == receipt["playback"], "全量与还原包的运行结果不同")
    write_json(work / "result.json", dict(producer=sender, consumer=job, transfer=summary,
                                         base=original, target=actual, playback=played,
                                         receipt_sha256=sha256_file(transfer / "receipt.json")))
    return summary


def build_cli():
    # 两个任务独立构建，传输件里没有可执行文件。路径从 Cargo 返回值取，支持自定构建目录。
    result = subprocess.run(
        ["cargo", "build", "--locked", "-p", "xgc-cli", "--bin", "xgc",
         "--message-format=json-render-diagnostics"],
        stdout=subprocess.PIPE, check=True, encoding="utf8",
    )
    binaries = [item["executable"] for item in map(json.loads, result.stdout.splitlines())
                if item["reason"] == "compiler-artifact" and item["target"]["name"] == "xgc"
                and item.get("executable")]
    require(len(binaries) == 1, "没有唯一的 xgc 程序")
    return Path(binaries[0])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("produce", "consume"))
    parser.add_argument("--cli", type=Path, help="省略时在当前工作区编译 xgc")
    for name in ("work", "transfer"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    cli = (args.cli or build_cli()).resolve(strict=True)
    work, transfer = args.work.resolve(), args.transfer.resolve()
    require(not work.is_relative_to(transfer) and not transfer.is_relative_to(work)
            and not work.is_relative_to(PROJECT) and not transfer.is_relative_to(PROJECT),
            "工作目录、传输目录与源项目须彼此独立")
    work.mkdir(parents=True)
    job = dict(job=os.getenv("GITHUB_JOB"), run_id=os.getenv("GITHUB_RUN_ID"),
               commit=os.getenv("GITHUB_SHA"), cli_sha256=sha256_file(cli), steps=[])

    def run(command, *argv):
        result = subprocess.run([cli, command, *argv], cwd=work, capture_output=True,
                                encoding="utf8", timeout=120)
        job["steps"].append(dict(command=command, exit=result.returncode))
        require(result.returncode == 0, f"{command} 退出 {result.returncode}\n{result.stderr}")
        return result.stdout.strip()

    def build_base(source):
        script = prepare_project(source)
        run("pack", source, work / "base")
        return snapshot(work / "base"), script

    if args.action == "produce":
        base, script = build_base(work / "project")
        summary = produce(work, transfer, run, job, base, script)
    else:
        # 接收端独立构建基包后即清掉项目副本，增量应用和运行都不能回读该目录。
        with TemporaryDirectory(dir=work) as local:
            base, script = build_base(Path(local) / "project")
        summary = consume(work, transfer, run, job, base, script)
    print(json.dumps(summary, sort_keys=True))


if __name__ == "__main__":
    main()
