"""S1 同一原生项目的生成、整包发布、播放器冷启动与离线复核。"""

import argparse
import hashlib
import json
import math
import os
import statistics
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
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


def test(exe, case):
    return [exe, f"static_city_load::{case}", "--exact", "--ignored",
            "--nocapture", "--test-threads=1"]


def prepare(out, exe, cli):
    out.mkdir(parents=True, exist_ok=False)
    for count in (50000, 200000):
        log = out / f"prepare-{count}.log"
        run(log, test(exe, "prepare"), XGC_S1_INSTANCES=str(count))
        project = record(log, "S1_PROJECT ")
        native = Path(project["root"])
        package = out.resolve() / f"pack-{count}"
        run(out / f"pack-{count}.log", [cli, "pack", native, package])
        print(count, native, package, flush=True)


def inputs(fixtures):
    # 大文件只在计量结束后取摘要，不给播放器做预读。
    files = {}
    for count in (50000, 200000):
        project = record(fixtures / f"prepare-{count}.log", "S1_PROJECT ")
        native = Path(project["root"])
        package = fixtures / f"pack-{count}"
        if (project["instances"] != count or project["materials"] != [count // 8] * 8
                or project["points"] != 8 or project["packed_points"] != 7):
            raise ValueError("夹具实例、材质或光源数量异常")
        for root, scene, manifest in ((native, "Scenes/city.json", "project.xgc"),
                                      (package, "Worlds/Scenes/city.xgcb", "cook.json")):
            for name in (scene, manifest):
                path = root / name
                with path.open("rb") as src:
                    digest = hashlib.file_digest(src, "sha256").hexdigest()
                files[f"{count}/{name}"] = {"bytes": path.stat().st_size, "sha256": digest}
    return files


def capture(out, exe, fixtures, rounds):
    out.mkdir(parents=True, exist_ok=False)
    # 不用补跑替换失败进程。每个计划内样本只执行一次，整组保留后再报错。
    failures = {}
    for i in range(rounds):
        for count, cooked in ORDER[::(-1 if i % 2 else 1)]:
            project = record(fixtures / f"prepare-{count}.log", "S1_PROJECT ")
            root = fixtures.resolve() / f"pack-{count}" if cooked else Path(project["root"])
            log = out / filename(i, count, cooked)
            try:
                run(log, test(exe, "cold"), XGC_S1_INSTANCES=str(count), XGC_S1_PROJECT=str(root))
                row = record(log, "S1_COLD ")
                if row["world"] != project["world"] or row["rgba8"] != project["rgba8"]:
                    raise ValueError("与生成时的源世界或画面不符")
                print(log.name, row["ms"], flush=True)
            except subprocess.CalledProcessError as error:
                failures[log.name] = f"进程退出码 {error.returncode}"
            except (ValueError, KeyError) as error:
                failures[log.name] = str(error)
    (out / "inputs.json").write_text(json.dumps(inputs(fixtures), indent=2) + "\n", encoding="utf8")
    if failures:
        (out / "failures.json").write_text(
            json.dumps(failures, ensure_ascii=False, indent=2) + "\n", encoding="utf8")
        raise ValueError(f"冷加载采集失败 {failures}")


def filename(i, count, cooked):
    return f"{'pack' if cooked else 'native'}-{count}-{i+1}.log"


def verify(out, rounds):
    if (out / "failures.json").exists():
        raise ValueError(f"{out} 含失败样本，请查看 failures.json")
    baseline = json.loads((HERE / "evidence/s1-visibility-20261226.json").read_text(encoding="utf8"))
    failures = []
    adapter = None
    for count, cooked in ORDER:
        ref = baseline["runs"]["after1" if count == 200000 else "after50g"]
        evidence = ref["evidence"]
        submitted = ref["submitted_instances"]
        frames = []
        loads = []
        for i in range(rounds):
            path = out / filename(i, count, cooked)
            row = record(path, "S1_COLD ")
            adapter = adapter or row["adapter"]
            if (row["adapter"] != adapter or "Gpu" not in adapter
                    or row["instances"] != count or row["cooked"] is not cooked
                    or row["world"] != evidence["world_state_hash"]
                    or row["rgba8"] != evidence["frame_rgba8_hash"]
                    or row["main"] != submitted["main"]
                    or row["shadow"] != submitted["directional_total"]):
                raise ValueError(f"{path} 的世界、画面或提交量不一致")
            ms = row["ms"]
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


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--player-test", type=Path)
    parser.add_argument("--rounds", type=int, default=5)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--prepare", type=Path, help="xgc CLI 路径，生成原生项目和包")
    group.add_argument("--capture", type=Path, help="已生成的夹具目录")
    args = parser.parse_args()
    if args.rounds < 1 or ((args.prepare or args.capture) and not args.player_test):
        parser.error("轮数须为正，生成和实测须指定 --player-test")
    if args.prepare:
        prepare(args.directory, args.player_test.resolve(), args.prepare.resolve())
    else:
        if args.capture:
            capture(args.directory, args.player_test.resolve(), args.capture, args.rounds)
        verify(args.directory, args.rounds)
