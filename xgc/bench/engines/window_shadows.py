"""四级实时阴影实窗，交替比较 Release 程序并逐相位核对空间及帧间误差。"""
import argparse
from contextlib import ExitStack, closing
import hashlib
import json
import os
from pathlib import Path

from PIL import Image, ImageChops

from mixed import SIZES, error
from parallel import check_workers, digest
from run import DEFAULT_EXTENT, EXTENTS, PROGRAMS, run
from stability import frame_stats

PHASES = range(4)
GRIDS = {9216: (128, 72), 16128: (168, 96), 20736: (192, 108), 24336: (208, 117),
         32768: (256, 128)}


def plan(count, frames=100):
    cols, rows = GRIDS[count]
    if cols * rows != count:
        raise ValueError("测试网格与实体数不匹配")
    return f"{count} 3 {cols} {rows} 24 {frames}\n"


def short_frames(meta):
    """从已核过的完整计划识别转向周期。其他布局仍要求 100 帧。"""
    count = meta["bodies"]
    if meta["plan"] == plan(count):
        return 100
    if (meta["plan"] == plan(count, 240) and meta.get("layout") == "turn"
            and meta.get("extent") == "1920x1080" and meta["surface_sha256"] and meta["identical"]):
        return 240
    raise ValueError("短测计划与转向周期不符")

def image(folder, count, size, phase, extent=DEFAULT_EXTENT):
    width, height = EXTENTS[extent]
    raw = (folder / f"{count}-{size}-{phase}.rgba").read_bytes()
    if len(raw) != width * height * 4:
        raise ValueError("回读尺寸错误")
    return Image.frombytes("RGBA", (width, height), raw).convert("RGB")


def residual(a, b):
    # 8 位减法会截断负数。分别保留正负部，两帧正部差和负部差的绝对值之和等于
    # |(当前帧 - 参考帧) - (前一帧 - 前一参考帧)|，不会把真实的相机运动都计为闪烁。
    return ImageChops.subtract(a, b), ImageChops.subtract(b, a)


def score(folder, reference, count, extent=DEFAULT_EXTENT):
    width, height = EXTENTS[extent]
    scores = {}
    for size in (512, 1024):
        previous = None
        for phase in PHASES:
            ref = image(reference, count, 4096, phase, extent)
            test = image(folder, count, size, phase, extent)
            off = image(folder, count, 0, phase, extent)
            if min(error(ref, off)[0], error(test, off)[0]) < width * height * 3:
                raise ValueError("缺少足够投影")
            values = error(test, ref)
            current = residual(test, ref)
            if previous is not None:
                values.append(sum(error(x, y)[0] for x, y in zip(current, previous, strict=True)))
            scores[f"{size}-{phase}"] = values
            previous = current
    return scores


def totals(scores, size):
    rows = [scores[f"{size}-{phase}"] for phase in PHASES]
    return [sum(row[i] for row in rows if i < len(row)) for i in range(3)]


def surface_digest(path):
    if not path.is_dir():
        return digest(path)
    # 相对文件名和准确原文字节共同确定这组材质输入。
    files = {p.relative_to(path).as_posix(): digest(p)
             for p in path.rglob("*") if p.is_file()}
    return hashlib.sha256(json.dumps(files, sort_keys=True).encode()).hexdigest()


def check_cascades(layout, steps, count, frames):
    """严格计入独立预热、采样和 16 帧回读的投射工作。所有有效层都必须画齐三个模型。"""
    if layout not in ("coast", "terraces", "interleaved", "turn") or len(steps) != 24 + frames + 16:
        raise ValueError("场景布局或投射帧数异常")
    for i, (draws, culled) in enumerate(steps):
        lit = i - (24 + frames) not in range(4, 8)
        if not lit:
            if draws or culled:
                raise ValueError("关闭方向光投影后仍有投射工作")
        elif layout in ("turn", "terraces", "interleaved"):
            # 连续平台与转向场景都可能过滤远级。横移交错场景仍需保留完整远级。
            partial = 3 if layout == "interleaved" else 4
            if draws != 12 or not 0 <= culled <= partial * (count + 1 - 3):
                raise ValueError("四级投影缺少模型或横移交错场景缺少远级投射体")
            if layout == "terraces":
                # 连续平台前三层的小组工作量不应超过八项组。大段和全量仅用于重放历史数据。
                limit = 3 * (count + 1)
                if culled not in (0, limit - 9 * 1024) and limit - culled > 84 * 8:
                    raise ValueError("近中远投射体分组数量不符")
        elif draws not in (3, 6, 9, 12) or culled != (4 - draws//3) * (count+1):
            raise ValueError("级联绘制与实际剔除量不符")


def check_camera(skipped, count, frames):
    if (len(skipped) != 24 + frames + 16
            or any(type(k) is not int or not 0 <= k <= count for k in skipped)):
        raise ValueError("转向时主视角的剔除数或帧数不正确")


def filter_pair(meta):
    """仅明确标记的同材质双程序允许阴影过滤变化。"""
    return (meta.get("comparison") == "shadow_filter" and not meta["identical"]
            and meta["surface_all"] and meta["surface_sha256"] and len(meta["binaries"]) == 2
            and meta["rounds"] == 5 and meta.get("layout") in ("terraces", "interleaved", "coast"))


def measure(folder, programs, count, identical, rounds, surface, long_run=False, surface_all=False,
            shadow_filter=False, extent=DEFAULT_EXTENT, *, shadow_size=None, cycle=False):
    for _ in _trials(folder, programs, count, identical, rounds, surface, long_run, surface_all,
                     shadow_filter, extent, shadow_size=shadow_size, cycle=cycle):
        pass


def paired_lighting(folder, before, after, count, surface, extent=DEFAULT_EXTENT):
    """调光照时不同版本有不同的无阴影参考。两边各自保持完整的逐像素门槛，进程交错。"""
    if before.stem == after.stem or digest(before) == digest(after) or not surface:
        raise ValueError("需两份不同程序和同一份材质")
    if os.environ.get("XGC_GRID_LAYOUT") not in ("interleaved", "turn"):
        raise ValueError("需使用交错或转向海岸")
    folder.mkdir(parents=True)
    material = surface_digest(surface)
    device = None
    with ExitStack() as stack, (folder/"order.jsonl").open("x", encoding="utf8", newline="\n") as out:
        trials = [stack.enter_context(closing(_trials(
            folder/p.stem, [p], count, True, 5, surface, extent=extent))) for p in (before, after)]
        for r in range(1, 6):
            for i in ((0, 1) if r % 2 else (1, 0)):
                step, name, adapter, shader = next(trials[i])
                if (step != r or name != (before, after)[i].stem or device not in (None, adapter)
                        or shader != material):
                    raise ValueError("照明对照程序、轮次、设备或材质不符")
                device = adapter
                print(json.dumps(dict(round=step, side=name, device=adapter, surface_sha256=shader),
                                 separators=(",", ":")), file=out, flush=True)
        # 推进至两个生成器的末尾，确保各自的最终断言也被执行。
        for trial in trials:
            if next(trial, None) is not None:
                raise ValueError("多出的对照轮次")


def _trials(folder, programs, count, identical, rounds, surface, long_run=False, surface_all=False,
            shadow_filter=False, extent=DEFAULT_EXTENT, *, shadow_size=None, cycle=False):
    if extent not in EXTENTS:
        raise ValueError("未知的客户区尺寸")
    if shadow_filter:
        if (identical or not surface_all or len(programs) != 2 or rounds != 5
                or os.environ.get("XGC_GRID_LAYOUT") not in ("terraces", "interleaved", "coast")):
            raise ValueError("阴影过滤对照限同材质、指定布局、两版五轮")
    if surface_all and (surface is None or not (identical or shadow_filter) or len(programs) < 2):
        raise ValueError("同材质对照需要指定作者输入、至少两份程序并检查画面一致")
    if long_run:
        if len(programs) != 1 or rounds != 1:
            raise ValueError("长测只接受单个程序、单次进程")
    elif rounds < 5:
        raise ValueError("至少交替五轮")
    key = f"{count}-3"
    layout = os.environ.get("XGC_GRID_LAYOUT")
    if cycle and (long_run or layout != "turn" or not surface or not identical or extent != "1920x1080"):
        raise ValueError("完整相机周期仅用于 1080p 转向海岸同画面短测")
    frames = 6000 if long_run else (240 if cycle else 100)
    cases = plan(count, frames)
    shader = surface_digest(surface) if surface else None
    paths = {p.stem: p.resolve(strict=True) for p in programs}
    hashes = {name: digest(path) for name, path in paths.items()}
    if len(set(hashes.values())) != len(programs):
        raise ValueError("每份程序须有不同文件名和内容")
    base, final = programs[0].stem, programs[-1].stem
    folder.mkdir(parents=True)
    images, scores, platform_work = {}, {}, {}
    device = None
    with (folder / "samples.jsonl").open("x", encoding="utf-8", newline="\n") as out:
        def record(**row):
            print(json.dumps(row, separators=(",", ":")), file=out, flush=True)

        record(binaries=hashes, plan=cases, identical=identical, rounds=rounds, extent=extent,
               surface_sha256=shader, threads=8, bodies=count, receivers=1, models=3,
               materials=8, cascades=4, resolution=shadow_size or 1024, surface_all=surface_all,
               **({"comparison": "shadow_filter"} if shadow_filter else {}),
               **({"layout": layout} if layout else {}))
        for r in range(1, rounds + 1):
            for name in (paths if r % 2 else reversed(paths)):
                batch = folder / f"{r}-{name}"
                PROGRAMS["xgc"] = paths[name]
                author = surface if surface_all or name == final else None
                if author and surface_digest(author) != shader:
                    raise ValueError("表面源码发生变化")
                options = {} if shadow_size is None else {"shadow_size": shadow_size}
                report = run(batch, "xgc", cases, 300 if long_run else 180, 8, surface=author,
                             extent=extent, **options)
                if author:
                    if surface_digest(author) != shader:
                        raise ValueError("表面源码发生变化")
                    report["compile_us"] = int((batch / f"{key}.compile").read_text())
                    if (maps := batch / f"{key}.maps").is_file():
                        size, ready = map(int, maps.read_text().split())
                        if size <= 0 or ready < report["compile_us"]:
                            raise ValueError("贴图逻辑字节数或 GPU 等待计时异常")
                        report.update(map_bytes=size, ready_us=ready)
                if digest(paths[name]) != hashes[name] or device not in (None, report["device"]):
                    raise ValueError(batch)
                device = report["device"]
                sample = report.pop("cases")[key]
                if layout:
                    actual, steps = json.loads((batch / f"{key}.cascades").read_text())
                    if actual != layout:
                        raise ValueError("未运行指定场景")
                    check_cascades(layout, steps, count, frames)
                    if layout == "terraces" and platform_work.setdefault(name, steps) != steps:
                        raise ValueError("连续平台同一程序跨轮的投射工作量变化")
                    report["shadow_work"] = steps
                    if layout == "turn":
                        skipped = json.loads((batch / f"{key}.camera").read_text())
                        check_camera(skipped, count, frames)
                        report["camera_culled"] = skipped
                if sample["draws"] != 3:
                    raise ValueError("主绘制次数不符")
                shots = {f"{size}-{f}": digest(batch / f"{count}-{size}-{f}.rgba")
                         for size in SIZES for f in PHASES}
                if shadow_size is not None:
                    report["sample_size"] = int((batch / f"{key}.size").read_text())
                    report["sample_rgba"] = digest(batch / f"{key}.sample")
                    if (report["sample_size"] != shadow_size or
                            report["sample_rgba"] != shots.get(f"{shadow_size}-0", report["sample_rgba"])):
                        raise ValueError("计时阴影图尺寸或相位零回读不符")
                if len(set(shots.values())) != len(shots) or images.setdefault(name, shots) != shots:
                    raise ValueError("相位、阴影级别或画面确定性异常")
                if any(shots[f"0-{f}"] != images[base][f"0-{f}"] for f in PHASES):
                    raise ValueError("无阴影画面发生变化")
                if name not in scores:
                    scores[name] = score(batch, folder / f"1-{base}", count, extent)
                    record(side=name, rgba_sha256=shots, errors=scores[name],
                           **({"own_errors": score(batch, batch, count, extent)} if shadow_filter else {}))
                data = (batch / f"{key}.csv").read_text().splitlines()
                dt, update = zip(*(map(int, l.split(",")) for l in data[1:]))
                workers = json.loads((batch / f"{key}.workers").read_text())
                if len(dt) != frames:
                    raise ValueError("实际采样帧数与计划不符")
                check_workers(key, workers, 8, frames)
                record(round=r, side=name, frame_us=dt, update_us=update, workers=workers,
                       setup_us=int(data[0].split(",")[0]), draws=sample["draws"],
                       **report, **frame_stats(dt))
                yield r, name, device, shader
    if identical:
        if any(value != images[base] for value in images.values()):
            raise ValueError("等价改动后 RGBA 输出改变")
        return
    # 顺序为基线、若干性能版、画质版及其后续性能改动。只允许一次整体画质变化。
    changed = False
    for name in paths:
        changed |= images[name] != images[base]
        if changed and images[name] != images[final]:
            raise ValueError(f"{name} 性能改动影响画面")
    for size in (512, 1024):
        before, after = totals(scores[base], size), totals(scores[final], size)
        print(size, before, after)
        if base != final and not all(b < a for a, b in zip(before, after, strict=True)):
            raise ValueError("空间误差或帧间误差未改善")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("programs", type=Path, nargs="+")
    parser.add_argument("--count", type=int, choices=GRIDS, default=9216)
    parser.add_argument("--identical", action="store_true", help="纯性能或等价材质改动要求全部像素一致")
    length = parser.add_mutually_exclusive_group()
    length.add_argument("--rounds", type=int, default=5)
    length.add_argument("--cycle", action="store_true", help="独立计时覆盖 240 帧完整转向周期")
    length.add_argument("--long", action="store_true", help="单进程独立测满 6,000 帧")
    parser.add_argument("--surface", type=Path, help="末项程序加载指定的可信 WGSL 或项目材质样例目录")
    parser.add_argument("--surface-all", action="store_true", help="所有对照程序读取相同的作者材质")
    parser.add_argument("--shadow-size", type=int, choices=(1024, 2048, 4096), help="指定海岸计时档并核对实测尺寸与相位零颜色")
    parser.add_argument("--shadow-filter", action="store_true", help="同材质过滤改动，固定首版参考并另记各版自身误差")
    parser.add_argument("--extent", default=DEFAULT_EXTENT, choices=EXTENTS)
    parser.add_argument("--lighting-pair", action="store_true", help="两版交替，各自用独立的受光参考图")
    opts = parser.parse_args()
    if opts.lighting_pair:
        if (len(opts.programs) != 2 or not opts.surface or opts.identical or opts.long or opts.cycle
                or opts.rounds != 5 or opts.surface_all or opts.shadow_filter or opts.shadow_size):
            parser.error("--lighting-pair 只接受两份程序、同一材质和五对短测")
        paired_lighting(opts.folder, *opts.programs, opts.count, opts.surface, opts.extent)
    else:
        measure(opts.folder, opts.programs, opts.count, opts.identical,
                1 if opts.long else opts.rounds, opts.surface, opts.long, opts.surface_all, opts.shadow_filter,
                opts.extent, shadow_size=opts.shadow_size, cycle=opts.cycle)
