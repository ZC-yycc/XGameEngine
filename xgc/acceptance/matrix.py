"""XG-Bench 中档。一次构建串行采集六场景，离线从原始记录复核整个批次。"""

import argparse
from contextlib import ExitStack
import hashlib
import io
import json
from pathlib import Path
import re
import stat
import sys
import time
import uuid
import zipfile

import city
import crowd
import editor
from program_image import checked_image, digest
from series import build, require
import systems

# S5 的单场景脚本也可直接运行，复用同一份逐帧验证。
sys.path.insert(0, str(Path(__file__).resolve().parent / "s5"))
import streaming
import capture_first

# S2/S4 在一个计时循环中交错。S5 的独立副本最后复制，避免影响其他场景的磁盘缓存。
GROUPS = {"s1": city.PROGRAMS, "s2-s4": tuple(systems.CASES), "s3": crowd.PROGRAMS,
          "s6": editor.PROGRAMS, "s5": ("streaming",)}
PROGRAMS = tuple(dict.fromkeys(name for names in GROUPS.values() for name in names))


def evidence_mode(path):
    info = path.lstat()
    require(not stat.S_ISLNK(info.st_mode) and not (
        getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    ), f"证据不能是链接 {path}")
    return info.st_mode


def evidence_paths(folder):
    # 只遍历实际目录，不能按清单里的路径打开文件。先判定再下探，避免越过 Windows 联接。
    files = {}
    pending = [folder]
    while pending:
        path = pending.pop()
        mode = evidence_mode(path)
        if stat.S_ISDIR(mode):
            # 空轮次没有文件名可记，不能在生成快照时悄悄消失。
            children = list(path.iterdir())
            require(children, f"证据目录为空 {path}")
            pending.extend(children)
        else:
            require(path != folder and stat.S_ISREG(mode), f"证据不是普通文件 {path}")
            files[path.relative_to(folder).as_posix()] = path
    return dict(sorted(files.items()))


def inventory(folder):
    return {name: digest(path) for name, path in evidence_paths(folder).items()}


def review_snapshot(folder, expected, review):
    # 同一文件两次打开可能得到不同内容。复算只用通过本批摘要核对的原文。
    # 沿用静态城的只读 ZIP 入口，每组只保留一份未压缩证据，不装入 S5 的资产副本。
    paths = evidence_paths(folder)
    require(paths.keys() == expected.keys(), f"{folder.name} 文件清单与采集时不同")
    with io.BytesIO() as image:
        image.name = folder.as_posix()
        with zipfile.ZipFile(image, "w") as archive:
            for name, path in paths.items():
                raw = path.read_bytes()
                observed = hashlib.sha256(raw).hexdigest()
                require(observed == expected[name],
                        f"{path} 文件清单摘要不符，预期 {expected[name]}，实读 {observed}")
                archive.writestr(name, raw)
        with zipfile.ZipFile(image) as archive:
            return review(zipfile.Path(archive))


# 归档复算与本次采集分开登记。缺少编辑器采集时，整批必须在构建和创建目录前失败。
COLLECTORS = {"s1": city, "s3": crowd}


def editor_collector():
    require("s6" in COLLECTORS, "S6 编辑器采集尚未恢复，不能启动整批验收")
    return COLLECTORS["s6"]


def capture(root, *, supplied=None):
    editor_collector()
    require(__debug__, "验收必须启用 Python 断言")
    root.mkdir(parents=True, exist_ok=False)
    capture_first.check_fixture_size(capture_first.ROOT / capture_first.ASSETS)
    batch = uuid.uuid4().hex
    if supplied is None:
        paths = build(PROGRAMS)
        binaries = {key: digest(path) for key, path in paths.items()}
    else:
        # 异机构建时，必须用发送端给出的摘要锁定程序。不能把接收后第一次读数当基准。
        paths, binaries = supplied
        require(set(paths) == set(binaries) == set(PROGRAMS), "离线程序清单不完整")
    groups = []
    with ExitStack() as locks:
        # 同一目录可能有其他构建。单进程校验之外，持有本批全部程序直到最后一轮结束。
        for key, path in paths.items():
            locks.enter_context(checked_image(path, binaries[key], root / f"{key}-check.json"))
        for name, keys in GROUPS.items():
            print(batch, name, flush=True)
            folder = root / name
            programs = {key: paths[key] for key in keys}
            group = dict(name=name, start_ns=time.time_ns())
            if name == "s5":
                streaming.capture(programs["streaming"], folder, batch=batch)
            elif name == "s2-s4":
                group["processes"] = systems.capture(folder, programs)
            else:
                COLLECTORS[name].capture(folder, programs)
            group.update(end_ns=time.time_ns(), files=inventory(folder))
            groups.append(group)
    # 进程失败、退出时程序改变或清单写入中断均不能形成一份可复核的完整批次。
    with (root / "matrix.json").open("x", encoding="utf8") as output:
        json.dump(dict(batch=batch, binaries=binaries, groups=groups), output, indent=2)


def check_systems(group, binaries):
    expected = list(systems.schedule())
    runs = group["processes"]
    require(len(runs) == len(expected) == len(group["files"]), "S2/S4 进程或文件数不符")
    previous = group["start_ns"]
    for row, (target, _, name, _) in zip(runs, expected):
        start, end = row["start_ns"], row["end_ns"]
        require(type(start) is int and type(end) is int and previous <= start < end <= group["end_ns"],
                f"{name} 进程乱序或重叠")
        require(row["log"] == name and row["log_sha256"] == group["files"][name]
                and row["exe_sha256"] == binaries[target], f"{name} 程序或日志与本轮不符")
        previous = end


def check_group(group, result, manifest):
    name = group["name"]
    if name == "s2-s4":
        check_systems(group, manifest["binaries"])
        return
    keys = set(GROUPS[name]) - {"cli"}
    require(result["binaries"] == {k: manifest["binaries"][k] for k in keys}, f"{name} 程序与本批不符")
    times = result["observed_ns"]
    require(times and all(type(t) is int and group["start_ns"] <= t <= group["end_ns"] for t in times),
            f"{name} 进程时刻不在本组采集区间内")
    if name == "s5":
        require(result["batch"] == manifest["batch"], "S5 采集批号不符")
        require(not result["failures"], f"S5 超预算 {result['failures']}")


def verify(root, *, expected=None):
    require(__debug__, "验收必须启用 Python 断言")
    manifest_path = root / "matrix.json"
    require(stat.S_ISREG(evidence_mode(manifest_path)), "批次清单不是普通文件")
    manifest = json.loads(manifest_path.read_bytes())
    require(re.fullmatch("[a-f0-9]{32}", manifest["batch"]), "采集批号无效")
    binaries = manifest["binaries"]
    if expected is not None:
        require(binaries == expected, "采集程序与离线交付物不符")
    require(set(binaries) == set(PROGRAMS) and len(set(binaries.values())) == len(PROGRAMS)
            and all(re.fullmatch("[a-f0-9]{64}", h) for h in binaries.values()), "程序清单不完整或重复")
    groups = manifest["groups"]
    require([g["name"] for g in groups] == list(GROUPS), "场景缺失、重复或乱序")
    require({p.name for p in root.iterdir()} == {*GROUPS, "matrix.json"}, "批次目录内容不符")
    adapters = set()
    previous = 0
    reviews = {"s1": city.verify, "s2-s4": systems.verify, "s3": crowd.verify,
               "s6": editor.verify, "s5": streaming.report}
    for group in groups:
        name = group["name"]
        start, end = group["start_ns"], group["end_ns"]
        require(type(start) is int and type(end) is int and previous <= start < end, f"{name} 采集区间异常")
        previous = end
        # 清单只证明文件未变。必须重新走场景预算和画面检查，不读取任何汇总通过标志。
        result = review_snapshot(root / name, group["files"], reviews[name])
        check_group(group, result, manifest)
        adapters.add(result["adapter"])
        require(len(adapters) == 1, f"{name} 显卡、驱动或后端不同")
        if name in ("s2-s4", "s3", "s6"):
            print(json.dumps(result, ensure_ascii=False))
        print(f"{name} 复核通过")
    return dict(batch=manifest["batch"], adapter=adapters.pop(), scenes=6)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="中档联合批次目录")
    parser.add_argument("--capture", action="store_true", help="在新目录采集后复核")
    args = parser.parse_args()
    directory = args.directory.resolve()
    if args.capture:
        capture(directory)
    print(json.dumps(verify(directory), ensure_ascii=False))
