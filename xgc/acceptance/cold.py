"""S1 静态城与 S3 人群同一原生项目的生成、整包发布、播放器冷启动与离线复核。"""

import argparse
import hashlib
import json
import math
import os
import re
import statistics
import subprocess
from pathlib import Path

from s1 import window

HERE = Path(__file__).resolve().parent
CROWD_ORDER = ((500, False), (500, True))
ORDER = ((50000, False), (50000, True), (200000, False), (200000, True))
BUDGET = 300.0


def run(log, command, **env):
    with log.open("xb") as out:
        subprocess.run(command, stdout=out, stderr=subprocess.STDOUT,
                       env=dict(os.environ, **env), check=True)


def record(log, marker):
    text = log.read_text(encoding="utf8")
    if "test result: ok. 1 passed; 0 failed" not in text or text.count(marker) != 1:
        raise ValueError(f"缺少唯一成功记录 {log}")
    return json.loads(text.split(marker)[1].splitlines()[0])


def test(exe, case, count):
    suite = "crowd_load" if count == 500 else "static_city_load"
    return [exe, f"{suite}::{case}", "--exact", "--ignored",
            "--nocapture", "--test-threads=1"]


def prepare(out, exe, cli, counts):
    out.mkdir(parents=True, exist_ok=False)
    for count in counts:
        log = out / f"prepare-{count}.log"
        if count == 500:
            run(log, test(exe, "prepare", count), XGC_S3_PROJECT=str(out.resolve() / "native-500"))
        else:
            run(log, test(exe, "prepare", count), XGC_S1_INSTANCES=str(count),
                XGC_S1_ASSET_ROOT=str(out.resolve()))
        project = source(out, count)
        native = Path(project["root"])
        package = out.resolve() / f"pack-{count}"
        run(out / f"pack-{count}.log", [cli, "pack", native, package])
        print(count, native, package, flush=True)


def source(fixtures, count):
    marker = "S3_PROJECT " if count == 500 else "S1_PROJECT "
    return record(fixtures / f"prepare-{count}.log", marker)


def inputs(fixtures, counts):
    # 大文件只在计量结束后取摘要，不给播放器做预读。
    files = {}
    for count in counts:
        project = source(fixtures, count)
        native = Path(project["root"])
        package = fixtures / f"pack-{count}"
        if count == 500:
            scene = "crowd"
        else:
            if (project["instances"] != count or project["materials"] != [count // 8] * 8
                    or project["points"] != 8 or project["packed_points"] != project["points"]):
                raise ValueError("夹具实例、材质或光源数量异常")
            scene = "city"
        for root, names in ((native, [f"Scenes/{scene}.json", "project.xgc"]),
                            (package, [f"Worlds/Scenes/{scene}.xgcb", "cook.json"])):
            if count == 500:
                names.extend(sorted(p.relative_to(root).as_posix() for p in root.rglob("*")
                                    if p.is_file() and p.suffix in {".gltf", ".bin"}))
            for name in names:
                path = root / name
                with path.open("rb") as src:
                    digest = hashlib.file_digest(src, "sha256").hexdigest()
                prefix = ("pack/" if root == package else "native/") if count == 500 else ""
                files[f"{prefix}{count}/{name}"] = {"bytes": path.stat().st_size, "sha256": digest}
    return files


def sample(log, exe, fixtures, count, cooked):
    project = source(fixtures, count)
    root = fixtures.resolve() / f"pack-{count}" if cooked else Path(project["root"])
    env = ({"XGC_S3_PROJECT": str(root)} if count == 500 else
           {"XGC_S1_INSTANCES": str(count), "XGC_S1_PROJECT": str(root)})
    run(log, test(exe, "cold", count), **env)
    row = record(log, "S3_COLD " if count == 500 else "S1_COLD ")
    if row["world"] != project["world"] or row["rgba8"] != project["rgba8"]:
        raise ValueError("与生成时的源世界或画面不符")
    return row


def capture(out, exe, fixtures, rounds, order=ORDER):
    out.mkdir(parents=True, exist_ok=False)
    # 不用补跑替换失败进程。每个计划内样本只执行一次，整组保留后再报错。
    failures = {}
    for i in range(rounds):
        for count, cooked in order[::(-1 if i % 2 else 1)]:
            log = out / filename(i, count, cooked)
            try:
                row = sample(log, exe, fixtures, count, cooked)
                print(log.name, row["ms"], flush=True)
            except subprocess.CalledProcessError as error:
                failures[log.name] = f"进程退出码 {error.returncode}"
            except (ValueError, KeyError) as error:
                failures[log.name] = str(error)
    counts = sorted(set(count for count, _ in order))
    if counts == [500]:
        source_row = source(fixtures, 500)
        del source_row["root"]
        (out / "source.json").write_text(json.dumps(source_row, indent=2) + "\n", encoding="utf8")
    (out / "inputs.json").write_text(json.dumps(inputs(fixtures, counts), indent=2) + "\n", encoding="utf8")
    if failures:
        (out / "failures.json").write_text(
            json.dumps(failures, ensure_ascii=False, indent=2) + "\n", encoding="utf8")
        raise ValueError(f"冷加载采集失败 {failures}")


def filename(i, count, cooked):
    return f"{'pack' if cooked else 'native'}-{count}-{i+1}.log"


def verify_crowd_inputs(out, source_row):
    if (source_row["instances"], source_row["animations"], source_row["joints"]) != (500, 2000, 200):
        raise ValueError("人群骨骼或动画规模异常")
    files = json.loads((out / "inputs.json").read_text(encoding="utf8"))
    expected = {"native/500/Scenes/crowd.json", "native/500/project.xgc",
                "pack/500/Worlds/Scenes/crowd.xgcb", "pack/500/cook.json"}
    expected.update(f"{kind}/500/Models/crowd.{ext}"
                    for kind in ("pack", "native") for ext in ("bin", "gltf"))
    if set(files) != expected or any(item["bytes"] <= 0 or len(item["sha256"]) != 64
                                    for item in files.values()):
        raise ValueError("项目文件或摘要不完整")
    for ext in (".bin", ".gltf"):
        if files["native/500/Models/crowd" + ext] != files["pack/500/Models/crowd" + ext]:
            raise ValueError("打包改变角色资产")
    if source_row["asset_bytes"] != sum(files["native/500/Models/crowd" + ext]["bytes"]
                                         for ext in (".gltf", ".bin")):
        raise ValueError("网格与动画规模不符")
    return files


def verify_city_inputs(files):
    # 新旧发布清单的内容随打包实现而变化，原生项目与 XGCB 世界应始终是同一份夹具。
    source = HERE / "s1/evidence/shared-load-20261226/inputs.json"
    reference = json.loads(source.read_bytes())
    if set(files) != set(reference):
        raise ValueError("静态城输入清单不完整")
    for key, expected in reference.items():
        entry = files[key]
        if (entry["bytes"] <= 0 or not re.fullmatch("[a-f0-9]{64}", entry["sha256"])
                or (not key.endswith("/cook.json") and entry != expected)):
            raise ValueError(f"静态城输入与基线不符 {key}")
    return files


def verify(out, rounds, order=ORDER, *, city_inputs=None, reference=window.CURRENT):
    if (out / "failures.json").exists():
        raise ValueError(f"{out} 含失败样本，请查看 failures.json")
    if order == ORDER:
        # 新文件名与同名再次启动共用一份输入清单，存放在同一轮的 pairs.json 里。
        files = verify_city_inputs(city_inputs if city_inputs is not None else
                                   json.loads((out / "inputs.json").read_bytes()))
        baseline = json.loads(reference.read_bytes())
    else:
        source_row = json.loads((out / "source.json").read_text(encoding="utf8"))
        files = verify_crowd_inputs(out, source_row)
    failures = []
    adapter = None
    rows = {}
    seen = set()
    for count, cooked in order:
        if count == 500:
            world, image = source_row["world"], source_row["rgba8"]
        else:
            ref = baseline["runs"]["after1" if count == 200000 else "after50g"]
            world, image = ref["evidence"]["world_state_hash"], ref["evidence"]["frame_rgba8_hash"]
            submitted = ref["submitted_instances"]
        frames = []
        loads = []
        for i in range(rounds):
            path = out / filename(i, count, cooked)
            row = record(path, "S3_COLD " if count == 500 else "S1_COLD ")
            adapter = adapter or row["adapter"]
            if count == 500:
                shape = (row["main"], row["joints"], row["animations"],
                         row["msaa"], row["skin_meshes"]) == (500, 200, 2000, 1, 1)
            else:
                shape = row["main"] == submitted["main"] and row["shadow"] == submitted["directional_total"]
            if (row["adapter"] != adapter or "Gpu" not in adapter or not shape
                    or row["instances"] != count or row["cooked"] is not cooked
                    or row["world"] != world or row["rgba8"] != image):
                raise ValueError(f"{path} 的世界、画面或提交量不一致")
            ms = row["ms"]
            # 同一次读盘的所有分段都相同，不能据此证明又开过一个独立进程。
            key = tuple(sorted(ms.items()))
            if key in seen:
                raise ValueError(f"{path} 重复使用首帧计时")
            seen.add(key)
            rows[path.name] = row
            load = ms["read_decode"] + ms["restore_host"] + ms["drop_document"]
            frame = load + ms["step"] + ms["configure"] + ms["render"] + ms["queue"]
            if (any(not math.isfinite(v) or v < 0 for v in ms.values())
                    or min(ms[key] for key in ("read_decode", "restore_host", "step", "render")) <= 0
                    or not math.isclose(load, ms["load"]) or not math.isclose(frame, ms["to_first_frame"])
                    or not math.isclose(frame + ms["device"], ms["with_device"])
                    or not 0 < load <= frame <= ms["to_readback"]):
                raise ValueError(f"{path} 计时不闭合")
            frames.append(frame)
            loads.append(load)
            if frame > BUDGET:
                failures.append(path.name)
        print(f"{count} {'pack' if cooked else 'native'} n={rounds}"
              f" load_median={statistics.median(loads):.3f} ms"
              f" first_frame_median={statistics.median(frames):.3f} ms"
              f" first_frame_max={max(frames):.3f} ms"
              f" passed={sum(frame <= BUDGET for frame in frames)}/{rounds}")
    if failures:
        raise SystemExit(f"读盘到首帧超过 {BUDGET} ms 的记录有 {len(failures)} 份")
    return rows, files


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--player-test", type=Path)
    parser.add_argument("--crowd", action="store_true", help="使用 S3 的 500 个蒙皮角色")
    parser.add_argument("--rounds", type=int, default=5)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--dec26", action="store_true", help="复核 12 月 26 日八槽基准留存的 S1 记录")
    group.add_argument("--prepare", type=Path, help="xgc CLI 路径，生成原生项目和包")
    group.add_argument("--capture", type=Path, help="已生成的夹具目录")
    args = parser.parse_args()
    if args.rounds < 1 or ((args.prepare or args.capture) and not args.player_test):
        parser.error("轮数须为正，生成和实测须指定 --player-test")
    order = CROWD_ORDER if args.crowd else ORDER
    if args.prepare:
        prepare(args.directory, args.player_test.resolve(), args.prepare.resolve(), sorted(set(count for count, _ in order)))
    else:
        if args.capture:
            capture(args.directory, args.player_test.resolve(), args.capture, args.rounds, order)
        verify(args.directory, args.rounds, order, reference=window.VISIBILITY if args.dec26 else window.CURRENT)
