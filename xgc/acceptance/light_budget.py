"""S1 增加一盏点光的同机配对。关闭新增点光后画面必须与八槽原图完全相同。"""

import argparse
import json
import os
from pathlib import Path
import re
import statistics
import tempfile

import city
from program_image import checked_image, digest
from series import frame_hash, require, sha

COUNTS = (50_000, 200_000)
SIDES = ("before", "after")


def protocol():
    for kind in ("cpu", "gpu", "memory"):
        for i in range(5):
            for count in COUNTS[::1 if i % 2 == 0 else -1]:
                for side in SIDES[::1 if i % 2 == 0 else -1]:
                    yield kind, count, side, f"{kind}-{i+1}-{count}-{side}"


def capture(out, paths):
    out.mkdir(parents=True, exist_ok=False)
    programs = dict(zip(SIDES, (p.resolve() for p in paths)))
    binaries = {key: digest(path) for key, path in programs.items()}
    require(len(set(binaries.values())) == 2, "需要改动前、后两份程序")
    runs = {}
    for kind, count, side, name in protocol():
        print(name, flush=True)
        path = out / (name + ".log")
        exe = programs[side]
        with tempfile.TemporaryDirectory(prefix="xgc-lights-") as tmp:
            env = dict(os.environ, XGC_S1_ASSET_ROOT=tmp, XGC_S1_INSTANCES=str(count))
            for var in ("XGC_S1_GPU_TIMESTAMPS", "XGC_S1_RGBA8_OUT"):
                env.pop(var, None)
            with checked_image(exe, binaries[side], out / (name + ".check.json")):
                city.sample(path, exe, kind, count, env)
            images = {}
            if kind != "memory":
                labels = ["lit", "no-shadow", "no-points"]
                if side == "after":
                    labels.append("no-ninth")
                for label in labels:
                    data = (Path(tmp) / ("frame." + label)).read_bytes()
                    ref = out / f"{side}-{count}.{label}"
                    if not ref.exists():
                        ref.write_bytes(data)
                    require(ref.read_bytes() == data, f"{name} 重复帧改变")
                    images[label] = sha(data)
            runs[name] = dict(log=digest(path), images=images)
    (out / "runs.json").write_text(json.dumps(dict(binaries=binaries, runs=runs), indent=2), encoding="utf8")


def images(root, count, side, evidence):
    def read(label):
        data = (root / f"{side}-{count}.{label}").read_bytes()
        require(len(data) == 1920 * 1080 * 4, "尺寸不符")
        return data

    lit = read("lit")
    require(frame_hash(lit) == evidence["frame_rgba8_hash"], "主画面不符")
    hashes = {"lit": sha(lit)}
    for label in ("shadow", "points", "ninth"):
        if label == "ninth" and side == "before":
            continue
        off = read("no-" + label)
        if label == "ninth":
            require(off == (root / f"before-{count}.lit").read_bytes(), "关灯后与基线不同")
            require(frame_hash(off) == evidence["without_ninth_rgba8_hash"], "关灯摘要不符")
        pairs = zip(memoryview(lit).cast("I"), memoryview(off).cast("I"))
        changed = sum(a != b for a, b in pairs)
        require(changed == evidence[label + "_changed_pixels"] > 0, f"{label} 像素计数不符")
        hashes["no-" + label] = sha(off)
    return hashes


def verify(root):
    info = json.loads((root / "runs.json").read_bytes())
    require(list(info["runs"]) == [p[-1] for p in protocol()], "进程缺失或乱序")
    prior = json.loads((city.HERE / "s1/evidence/s1-visibility-20261226.json").read_bytes())
    adapter, last = None, 0
    summary = dict(binaries=info["binaries"], runs={}, comparison={}, metrics={})
    for kind, count, side, name in protocol():
        log = root / (name + ".log")
        record = info["runs"][name]
        require(digest(log) == record["log"], f"{name} 日志被改写")
        text = log.read_text(encoding="utf8")
        lines = "\n".join(json.loads(text)["benchmark_log"]) if kind == "memory" else text
        row = json.loads(city.single(lines, r"(?m)^S1_RESULT (.+)$"))
        pid, stamp = re.findall(r"S1_FIXTURE assets-(\d+)-(\d+)\b", lines)[0]
        require(int(stamp) > last, "采集顺序或重复样本异常")
        last = int(stamp)
        adapter = adapter or row["adapter_info"]
        key = "after1" if count == 200000 else "after50g"
        ref = prior["runs"][key]
        if side == "after" and key not in summary["runs"]:
            item = {k: row[k] for k in ("workload", "evidence", "submitted_instances", "draw_calls")}
            expected = dict(ref["workload"], packed_points_from_source=8)
            require(item["workload"] == expected, "实例、材质或灯光变化超出约定")
            for field in ("draw_calls", "submitted_instances"):
                require(item[field] == ref[field], "绘制量改变")
            require(item["evidence"]["world_state_hash"] == ref["evidence"]["world_state_hash"],
                    "对照世界改变")
            summary["runs"][key] = item
        if side == "after":
            ref = summary["runs"][key]
        metrics = city.inspect(text, kind, count, ref, adapter, int(pid))
        group = summary["metrics"].setdefault(str(count), {})
        for metric, value in metrics.items():
            group.setdefault(metric, {"before": [], "after": []})[side].append(value)
        if kind != "memory":
            comparison = summary["comparison"].setdefault(str(count), {})
            if side not in comparison:
                comparison[side] = images(root, count, side, ref["evidence"])
            require(record["images"] == comparison[side], "重复读回不符")
        else:
            require(not record["images"], "不能在显存采样中对照像素")
    summary["adapter"] = adapter
    for n, group in summary["metrics"].items():
        summary["comparison"][n]["sha256"] = summary["comparison"][n]["after"]["lit"]
        for metric, values in group.items():
            ratio = statistics.median(values["after"]) / statistics.median(values["before"])
            print(n, metric, values, f"{(ratio-1)*100:+.2f}%")
    for n, group in summary["metrics"].items():
        for metric, values in group.items():
            for samples in values.values():
                city.check_budget(int(n), metric, samples)
            require(statistics.median(values["after"]) <= statistics.median(values["before"]) * 1.1,
                    f"{n} {metric} 回归超过 10%")
    return summary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--capture", nargs=2, type=Path)
    args = parser.parse_args()
    if args.capture:
        capture(args.folder, args.capture)
    result = verify(args.folder)
    if args.capture:
        (args.folder / "summary.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf8")
    else:
        require(result == json.loads((args.folder / "summary.json").read_bytes()), "汇总不符")
