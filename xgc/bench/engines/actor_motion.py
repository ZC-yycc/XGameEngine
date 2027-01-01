"""同一设备 64 个动画体的四级阴影、形变历史和同步整帧计时。"""
import argparse
import json
import os
from pathlib import Path
from statistics import median
import subprocess

from parallel import digest
from transform_queue import order


def capture(root, programs, trace=False):
    files = {p.stem: p.resolve(strict=True) for p in programs}
    if len(files) != len(programs) or len(files) not in (1, 2):
        raise ValueError("需要一份基线或两份名字不同的程序")
    hashes = {k: digest(p) for k, p in files.items()}
    root.mkdir(parents=True)
    with (root/"samples.jsonl").open("x", encoding="utf8", newline="\n") as out:
        header = dict(binaries=hashes)
        if trace:
            header["trace"] = True
        print(json.dumps(header), file=out)
        for trial, side in order(list(files)):
            for kind in ("morph", "skin"):
                folder = root/f"{trial}-{side}-{kind}"
                env = dict(os.environ, XGC_ACTOR_OUT=str(folder), XGC_ACTOR_KIND=kind)
                env.pop("XGC_ACTOR_TRACE", None)
                if trace:
                    env["XGC_ACTOR_TRACE"] = "1"
                subprocess.run([files[side], "--ignored", "measure_actor_motion", "--test-threads=1"],
                               env=env, timeout=180, check=True)
                data = json.loads((folder/"frames.json").read_text(encoding="utf8"))
                if trace:
                    data["detail"] = json.loads((folder/"detail.json").read_text(encoding="utf8"))
                hdr, display = folder/"input.hdr", folder/"end.rgba"
                if (hdr.stat().st_size != 1280*720*8 or display.stat().st_size != 1280*720*4
                        or digest(files[side]) != hashes[side]):
                    raise ValueError("读回尺寸或测量程序改变")
                row = dict(side=side, trial=trial, kind=kind, hdr=digest(hdr), rgba=digest(display), **data)
                print(json.dumps(row, separators=(",", ":")), file=out, flush=True)


SPLIT = ("evaluate", "normalize", "encode_position", "write_position", "encode_normal", "write_normal")


def breakdown(row):
    for (update, submitted, _, _), (parts, main, shadow) in zip(row["rows"], row["detail"], strict=True):
        marks = dict(main)
        sun = dict(shadow)
        n = 0 if row["skin"] else 64
        clocks = [update, marks["list"], marks["visibility"], *(t for _, t in shadow),
                  marks["shadows"], marks["main"], submitted]
        costs = [parts[key] for key in SPLIT]
        budget = sun["casters"] - sun["targets"]
        if ([key for key, _ in shadow] != ["begin", "bounds", "fit", "targets", "casters",
                                           "pack", "upload", "encode", "submit"]
                or clocks != sorted(clocks) or len(marks) != len(main)
                or parts["count"] != n or parts["vertices"] != n*4096
                or min(costs) < 0 or sum(costs) > budget or (sum(costs) > 0) != bool(n)):
            raise ValueError("角色形变阶段时间或写入工作量异常")
        yield [sun["bounds"]-sun["begin"], budget, *costs, sun["submit"]-sun["encode"]]


def verify(path):
    head, *records = map(json.loads, path.read_text(encoding="utf8").splitlines())
    names = head["binaries"]
    if (len(names) not in (1, 2) or len(set(names.values())) != len(names)
            or any(len(bytes.fromhex(h)) != 32 for h in names.values())):
        raise ValueError("程序摘要错误")
    plan = [(side, r, kind) for r, side in order(list(names)) for kind in ("morph", "skin")]
    ref, output, results = {}, {}, {}
    for row, (side, r, kind) in zip(records, plan, strict=True):
        key = (kind, side)
        skin = kind == "skin"
        rows = row["rows"]
        if ((row["side"], row["trial"], row["kind"]) != (side, r, kind) or row["skin"] is not skin
                or row["device"] != records[0]["device"] or "Vulkan" not in row["device"]
                or row["work"] != [64, 4096, 24192] or len(rows) != 100
                or not all(0 < a <= b <= c and calls == 256 for a,b,c,calls in rows)):
            raise ValueError("程序顺序、场景、设备或时间边界不符")
        work = (row["hdr"], [v[-1] for v in rows])
        if (any(len(bytes.fromhex(row[k])) != 32 for k in ("hdr", "rgba"))
                or ref.setdefault(kind, work) != work or output.setdefault(key, row["rgba"]) != row["rgba"]):
            raise ValueError("HDR 输入、阴影量或同版历史改变")
        passes = row["passes"]
        main = "xgc-skin-pass" if skin else "xgc-instanced-pass"
        motion = passes.get("xgc-rigid-motion-pass", [])
        if (any(len(passes[k]) != 100 for k in ("xgc-taa-pass", main))
                or len(passes["xgc-shadow-pass"]) != 400 or len(motion) not in (0, 100)
                or (not skin and len(motion) != 100)
                or any(min(times) <= 0 for times in passes.values())):
            raise ValueError("主通道、运动、阴影或解析时间戳缺失")
        update, submitted, wall, _ = zip(*rows, strict=True)
        if ("detail" in row) != head.get("trace", False):
            raise ValueError("诊断与正式采样混用")
        stages = []
        if "detail" in row:
            stages = [median(col) for col in zip(*breakdown(row), strict=True)]
        results.setdefault(key, []).append([
            median(update),
            median(b-a for a, b in zip(update, submitted, strict=True)),
            median(c-b for b, c in zip(submitted, wall, strict=True)),
            median(wall), sorted(wall)[98], median(passes[main]),
            median(motion) if motion else 0, median(passes["xgc-taa-pass"]), *stages,
        ])
    return results


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("path", type=Path)
    p.add_argument("--programs", type=Path, nargs="+")
    p.add_argument("--trace", action="store_true", help="另存每帧 CPU 提交与形变写入分段")
    args = p.parse_args()
    if args.programs:
        capture(args.path, args.programs, args.trace)
        args.path = args.path/"samples.jsonl"
    for key, rows in verify(args.path).items():
        values = [round(median(x)/1e6, 5) for x in zip(*rows, strict=True)]
        print(*key, "更新、绘制提交、等待、同步整帧中位和 P99、主绘制、运动、TAA，ms", values[:8])
        if values[8:]:
            print(*key, "包围、投射准备、形变、归一、位置打包与写入、法线打包与写入、阴影提交，ms", values[8:])
