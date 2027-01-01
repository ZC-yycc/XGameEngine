"""交替运行两个独立构建的海岸工程，核验项目表面源反复切换到可见帧的时间。"""
import argparse
import json
import math
from pathlib import Path
from statistics import median
import subprocess
import tempfile

from parallel import digest
import surface_updates

SIDES = (256, 1024)
MODES = ("sync", "async")
REPEATS = 10


def order(names, pairs):
    for side in SIDES:
        for mode in MODES:
            for i in range(pairs):
                for name in (names[::-1] if i % 2 else names):
                    yield side, mode, i+1, name


def capture(out, programs, pairs):
    files = {p.stem: p.resolve(strict=True) for p in programs}
    hashes = {k: digest(p) for k, p in files.items()}
    if len(set(hashes.values())) != len(programs) or len(programs) not in (1, 2) or pairs < 1:
        raise ValueError("程序必须独立，轮数必须为正")
    with tempfile.TemporaryDirectory(dir=out.parent) as tmp, out.open("x", encoding="utf8", newline="\n") as log:
        print(json.dumps(dict(files=hashes, pairs=pairs, repeats=REPEATS)), file=log, flush=True)
        for side in SIDES:
            subprocess.run([programs[0], "prepare", Path(tmp)/str(side), str(side)], check=True)
        for side, mode, i, name in order(list(hashes), pairs):
            root = Path(tmp)/str(side)
            work = Path(tmp)/f"{side}-{mode}-{i}-{name}"
            if hashes[name] != digest(files[name]):
                raise ValueError("程序内容发生变化")
            result = subprocess.run([files[name], mode, root, str(side), work, str(REPEATS)],
                                    check=True, stdout=subprocess.PIPE, timeout=120)
            rows = list(map(json.loads, result.stdout.splitlines()))
            print(json.dumps(dict(side=side, mode=mode, pair=i, program=name, rows=rows),
                             separators=(",", ":")), file=log, flush=True)


def check_frames(rows, side, mode, cached, images, devices):
    steps = [("preload", 0), ("same", 0)]
    for op in ("uv", "map", "shader"):
        steps.extend((op, i) for i in range(REPEATS))
        if op != "uv":
            steps.append(("bad_"+op, 0))
    installs = 1
    for (op, step), row in zip(steps, rows, strict=True):
        devices.add((row["gpu"], row["backend"]))
        installs += op == "shader"
        if ((op, step, side, installs) != (row["op"], row["step"], row["side"], row["installs"])
                or not 0 <= row["host_us"] <= row["ready_us"] <= row["visible_us"]
                or row["resident"] != (4*side*side-1)*8):
            raise ValueError("更新顺序、材质容量、安装计数或时序不符")
        if mode == "sync" and (row["waiting_frames"] or row["waiting_max_us"]):
            raise ValueError("同步流程不应存在后台等待帧")
        # 每个动作的奇数次保存都恢复原图，坏文件也不能改变画面。
        changed = op in ("uv", "map", "shader") and step % 2 == 0
        key = (side, op if changed else "base")
        if images.setdefault(key, row["hash"]) != row["hash"] or (changed and row["hash"] == images[side, "base"]):
            raise ValueError("首个可见帧与对应的同步结果不一致")
        stats = row["stats"]
        layers = 6 if op == "preload" else int(op == "map")
        if (stats["decoded_layers"], stats["uploaded_bytes"]) != (layers, layers*side*side*4):
            raise ValueError("贴图发生额外上传或缺失")
        if not cached and (stats.get("variant_hit") or stats.get("variant_compiled")):
            raise ValueError("基线程序包含候选的编译记录")
        if cached:
            hit = op == "shader" and step != 0
            build = op == "preload" or (op == "shader" and step == 0)
            if (stats["variant_hit"], stats["variant_compiled"]) != (hit, build):
                raise ValueError("编译或回访命中状态错误")
            if hit and (stats["validate_us"] or stats["pipeline_us"]):
                raise ValueError("已复用的项目管线仍在编译")


def verify(path, baseline=None):
    head, *runs = map(json.loads, path.read_text(encoding="utf8").splitlines())
    files = head["files"]
    names = list(files)
    if (head["pairs"] < 1 or head["repeats"] != REPEATS or len(set(files.values())) != len(names)
            or any(len(bytes.fromhex(sha)) != 32 for sha in files.values())
            or len(names) not in (1, 2)):
        raise ValueError("程序或采集计划不符")
    baseline = baseline or names[0]
    if baseline not in names:
        raise ValueError("没有指定的基线程序")
    images, devices, batches = {}, set(), {}
    for case, run in zip(order(names, head["pairs"]), runs, strict=True):
        side, mode, i, name = case
        if case != (run["side"], run["mode"], run["pair"], run["program"]):
            raise ValueError("采集轮次或程序顺序不符")
        rows = run["rows"]
        check_frames(rows, side, mode, name != baseline, images, devices)
        batches.setdefault((side, mode, name), []).append(rows)
    if len(devices) != 1:
        raise ValueError("对照设备不一致")
    return head, batches, images, devices


def capture_stress(folder, exe, fresh):
    folder.mkdir()
    program = digest(exe)
    with tempfile.TemporaryDirectory(dir=folder) as tmp:
        root = Path(tmp) / "base"
        subprocess.run([exe, "prepare", root, "256"], check=True)
        if fresh:
            rock = root/"Shaders/Rock.wgsl"
            source = rock.read_bytes()
            marker = b"let tint = s.material.albedo"
            if source.count(marker) != 1:
                raise ValueError("找不到海岸岩石材质的基色")
            rock.write_bytes(source.replace(marker, b"let tint = vec3<f32>(0.989,0.967,0.983) * s.material.albedo"))
            (folder/"source.sha256").write_text(digest(rock)+"\n", encoding="utf8")
        for mode in ("stress", "reference"):
            with (folder / f"{mode}.jsonl").open("xb") as log:
                subprocess.run([exe, mode, root, "256", Path(tmp)/mode, "100"],
                               check=True, stdout=log, timeout=300)
    if digest(exe) != program:
        raise ValueError("连续保存期间程序发生变化")
    (folder/"program.json").write_text(json.dumps({exe.stem: program})+"\n", encoding="utf8")
    surface_updates.report_stress(folder)


def verify_suite(directory):
    before, _, images, devices = verify(directory / "before.jsonl")
    (baseline,) = before["files"]
    batches = {}
    for file in ("normal.jsonl", "reverse.jsonl"):
        head, groups, frames, adapters = verify(directory / file, baseline)
        if (head["files"][baseline] != before["files"][baseline] or images != frames
                or devices != adapters or len(head["files"]) != 2):
            raise ValueError("基线、设备或画面与改动前不一致")
        if not batches:
            normal = head
        elif normal != head or list(normal["files"]) != list(reversed(head["files"])):
            raise ValueError("两批程序、顺序或轮数不匹配")
        for key, runs in groups.items():
            batches.setdefault(key, []).extend(runs)
    candidate = {k: v for k, v in head["files"].items() if k != baseline}
    stress = check_saves(directory / "saves", candidate, devices)
    fresh = check_saves(directory / "fresh", candidate, devices)
    if any(row["hash"] != images[256, "base"] for row in stress[:2]):
        raise ValueError("连续保存的初始画面不符")
    if any(a["hash"] == b["hash"] for a, b in zip(stress, fresh, strict=True)):
        raise ValueError("新一组保存应当使用不同的材质")
    return baseline, batches, stress


def check_saves(folder, candidate, devices):
    if candidate != json.loads((folder/"program.json").read_text(encoding="utf8")):
        raise ValueError("连续保存使用了不同程序")
    stress = surface_updates.verify_stress(folder)
    for mode in ("stress", "reference"):
        data = (folder/f"{mode}.jsonl").read_text(encoding="utf8")
        rows = list(map(json.loads, data.splitlines()))
        for row in rows:
            stats = row["stats"]
            build = row["op"] in ("preload", "shader")
            if (stats["variant_hit"] or stats["variant_compiled"] != build
                    or (row["gpu"], row["backend"]) not in devices
                    or not 0 <= row["host_us"] <= row["ready_us"] <= row["visible_us"]):
                raise ValueError("连续保存的编译、设备或计时不符")
    return stress


def report(groups, baseline):
    names = list(dict.fromkeys(k[2] for k in groups))
    for side in SIDES:
        for mode in MODES:
            paired = []
            for name in names:
                visits = [[r for r in run if r["op"] == "shader" and r["step"] > 0]
                          for run in groups[side, mode, name]]
                rows = [r for run in visits for r in run]
                paired.append([median(r["visible_us"] for r in run) for run in visits])
                values = sorted(r["visible_us"] for r in rows)
                print(side, mode, name, "回访数、首帧 P50/P95、宿主、校验、管线中位微秒", len(rows),
                      median(values), values[math.ceil(.95*len(rows))-1], median(r["host_us"] for r in rows),
                      median(r["stats"]["validate_us"] for r in rows), median(r["stats"]["pipeline_us"] for r in rows))
            if len(paired) == 2:
                a, b = paired if not baseline or names[0] == baseline else paired[::-1]
                ratios = [y/x-1 for x, y in zip(a, b, strict=True)]
                print("逐对首帧中位变化 %、缩短轮数", round(100*median(ratios), 2), sum(r < 0 for r in ratios))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--before", type=Path, help="单独采集修改前的四组数据")
    action.add_argument("--programs", nargs=2, type=Path)
    parser.add_argument("--pairs", type=int, default=5)
    parser.add_argument("--baseline", help="基线程序文件名，不含扩展名")
    action.add_argument("--stress", type=Path, help="单独复核本程序的连续保存，path 为新目录")
    action.add_argument("--suite", action="store_true", help="核对基线、双向交替两批及连续保存")
    parser.add_argument("--fresh", action="store_true", help="在工程副本中换一组基色系数，再连续保存")
    opts = parser.parse_args()
    if opts.fresh and not opts.stress:
        parser.error("--fresh 需要 --stress")
    if opts.stress:
        capture_stress(opts.path, opts.stress.resolve(strict=True), opts.fresh)
    elif opts.suite:
        baseline, groups, _ = verify_suite(opts.path)
        report(groups, baseline)
        for folder in ("saves", "fresh"):
            print(folder)
            surface_updates.report_stress(opts.path/folder)
    else:
        if opts.before:
            capture(opts.path, [opts.before], 1)
        elif opts.programs:
            capture(opts.path, opts.programs, opts.pairs)
        _, groups, _, _ = verify(opts.path, opts.baseline)
        report(groups, opts.baseline)
