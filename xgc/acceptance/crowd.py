"""S3 人群中档采集与离线复核。首帧使用播放器，稳态与内存使用同一份宿主测试。"""

import argparse
import gzip
import json
import math
from pathlib import Path
import re
import tempfile

import cold
import series
from program_image import checked_image, digest
from series import frame_hash, require, sha
from systems import check_case, single

HERE = Path(__file__).resolve().parent
EVIDENCE = HERE / "s3/evidence/crowd-20261228"
PROGRAMS = ("crowd", "player", "cli")
CASE = "crowd_500x200"
BUDGET = 2_000_000_000
CONTROLS = ("stride", "lift", "lean", "balance", "after_steady_state")
IMAGES = ("warm", *CONTROLS)
HOST = "cpu_host_step"
RENDER = "cpu_renderer_entry_through_submit"
CPU = "cpu_step_and_renderer_through_submit"
WAIT = "host_post_submit_to_readback_fence"
WALL = "wall_step_through_readback_fence"
CLOCK = "cpu_animation_clocks_isolated"
POSE = "cpu_joint_pose_sampling_isolated"
ANIMATION = "cpu_animation_clocks_and_pose_isolated"
PASSES = ("gpu_clear_pass", "gpu_skin_pass", "gpu_tone_map_pass")
TOTAL = "gpu_pass_sum"
SPAN = "gpu_frame_span"
LIMIT_MS = {CPU: 6.7, ANIMATION: 2, POSE: 2, TOTAL: 10, SPAN: 10}
MODELS = ("crowd.gltf", "crowd.bin")


def timings(text):
    data = {}
    for key in (HOST, RENDER, CPU, WAIT, WALL, CLOCK, POSE, ANIMATION,
                "cpu_draw_list_extract_isolated", *PASSES, TOTAL, SPAN):
        line = single(text, rf"(?m)^S3 {key} samples=(.+)$")
        data[key] = series.nanoseconds(line, key, 120, extremes=True)
    for a, b, total in ((HOST, RENDER, CPU), (CPU, WAIT, WALL), (CLOCK, POSE, ANIMATION)):
        require([x + y for x, y in zip(data[a], data[b])] == data[total], f"{total} 逐帧求和错误")
    offsets = json.loads(single(text, r"(?m)^S3 gpu_offsets_ns=(.+)$"))
    series.check_passes(offsets, [data[key] for key in PASSES], data[TOTAL], data[SPAN])
    return data


def inspect(log):
    text = check_case(log, CASE)
    pid, nonce = single(text, r"(?m)^test crowd_500x200 \.\.\. S3 fixture=fixture-([1-9]\d*)-([1-9]\d*)$")
    adapter = single(text, r"(?m)^S3 characters=500 joints_per_character=200 animation_instances=2000 "
                     r"vertices_per_character=800 triangles_per_character=1580 asset_bytes=271428 "
                     r"resolution=1920x1080 msaa=1 fixed_dt_s=0\.016666668 warmup=24 samples=120 "
                     r"adapter=(AdapterInfo \{ .+ \}) features=.*\bTIMESTAMP_QUERY\b.*$")
    single(adapter, r"device_type: (?:DiscreteGpu|IntegratedGpu)\b")
    period = float(single(text, r"(?m)^S3 gpu_timestamp_period_ns=([\d.]+) passes_per_frame=3$"))
    require(math.isfinite(period) and period > 0, "时间戳周期异常")
    single(text, r"(?m)^S3 verified characters=500 sampled_joints_per_frame=100000 animation_instances=2000 "
                 r"main_skin_draws=500 logical_passes=2 palette_bytes_per_frame_from_source=8192000 "
                 r"initial_state_hash=237957b9916bf134 warm_state_hash=c48bae55116bf134 "
                 r"steady_end_state_hash=4e517021916bf134$")
    host, render, peak = single(text, r"(?m)^S3 rust_test_thread_alloc frames=8 host=\[(.*)\] "
                               r"renderer=\[(.*)\] peak_process_working_set_bytes=Some\(([1-9]\d*)\)$")
    for label, part in (("host", host), ("renderer", render)):
        counts = re.findall(r"Allocations \{ calls: (\d+), bytes: (\d+) \}", part)
        require(len(counts) == 8, "分配采样帧数不符")
        if label == "host":
            require(counts == [("0", "0")] * 8, "宿主固定步新增分配")
    warm = single(text, r"(?m)^S3 warm_rgba8_hash=([0-9a-f]{16})$")
    checks = tuple(single(text, rf"(?m)^S3 image_check={label} checked_characters=500 "
                          r"changed_rgb_pixels=(\d+) rgba8_hash=([0-9a-f]{16})$") for label in CONTROLS)
    require(len({warm, *(h for _, h in checks)}) == len(IMAGES), "对照画面重复")
    return (int(pid), int(nonce)), (adapter, period, warm, checks), int(peak), timings(text)


def capture(out, programs):
    # 三份程序全部编译好再开始计量。打包工具不参与任何一段首帧计时。
    out.mkdir(parents=True, exist_ok=False)
    exe, player, cli = (programs[name] for name in PROGRAMS)
    player_sha = digest(player)
    with checked_image(player, player_sha, out / "player-check.json"), \
            checked_image(cli, digest(cli), out / "cli-check.json"), \
            tempfile.TemporaryDirectory(dir=out.parent, prefix="s3-load-") as tmp:
        fixtures = Path(tmp) / "fixtures"
        cold.prepare(fixtures, player, cli, [500])
        cold.capture(out / "load", player, fixtures, len(series.ROUNDS), cold.CROWD_ORDER)
    load_sha = loads(out / "load")[2]
    reference = {}

    def collect(temp, pid, nonce):
        root = temp / f"fixture-{pid}-{nonce}"
        inputs = {name: digest(root / name) for name in MODELS}
        hashes = {}
        for label in IMAGES:
            rgba = (root / f"{label}.rgba8").read_bytes()
            if label not in reference:
                reference[label] = rgba
                (out / f"{label}.rgba8.gz").write_bytes(gzip.compress(rgba, mtime=0))
            require(reference[label] == rgba, f"{label} 跨进程画面不同")
            hashes[label] = sha(rgba)
        return dict(inputs=inputs, rgba8_sha256=hashes)

    receipt = series.capture(out, exe, scene="S3", case=CASE, switch="-Crowd",
                             inspect=inspect, collect=collect)
    receipt.update(player_sha256=player_sha, load_sha256=load_sha)
    (out / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf8")


def loads(folder):
    rows, files = cold.verify(folder, len(series.ROUNDS), cold.CROWD_ORDER)
    # 源世界和角色资产固定；打包清单自身会随发布格式和构建指纹变化。
    reference = json.loads((HERE / "s3/evidence/shared-load-20261226/inputs.json").read_bytes())
    for name, original in reference.items():
        if name.startswith("native/"):
            require(files[name] == original, f"{name} 不是指定的原生项目")
    previous = 0
    for i in range(len(series.ROUNDS)):
        for count, cooked in cold.CROWD_ORDER[::(-1 if i % 2 else 1)]:
            row = rows[cold.filename(i, count, cooked)]
            require(row["world"] == "da5001a0716bf134" and re.fullmatch(r"[a-f0-9]{16}", row["rgba8"])
                    and row["static_meshes"] == 0, "首帧场景不符")
            require(type(row["pid"]) is int and row["pid"] > 0
                    and type(row["finished_ns"]) is int and row["finished_ns"] > previous,
                    "首帧采集进程或交替顺序异常")
            previous = row["finished_ns"]
    # 对已复核的数据直接求摘要。替换首帧组或另一个构建的发布清单，都要整批重测。
    payload = json.dumps([files, rows], sort_keys=True, separators=(",", ":")).encode()
    models = {p: files[f"native/500/Models/{p}"]["sha256"] for p in MODELS}
    return row["adapter"], models, sha(payload), sorted(r["finished_ns"] for r in rows.values())


def changed_pixels(reference, comparison, label):
    # 按夹具的 25×20 个角色中心重新投影。每格独立计数，单个静止角色也不能漏过。
    scale = 1080 / (2 * 40 * math.tan(math.radians(30)))
    half = math.floor(scale)
    total = 0
    for character in range(500):
        cx = round(960 + (character % 25 - 12) * 2 * scale)
        cy = round(540 - (character // 25 - 9.5) * 2 * scale)
        lit = changed = 0
        for y in range(cy - half, cy + half):
            start = (y * 1920 + cx - half) * 4
            for i in range(start, start + 8 * half, 4):
                pixel = reference[i:i+3]
                lit += pixel != b"\0\0\0"
                changed += pixel != comparison[i:i+3]
        require(lit and changed, f"{label} 角色 {character} 无有效像素变化")
        total += changed
    return total


def verify(root=EVIDENCE):
    receipt = json.loads((root / "receipt.json").read_bytes())
    require(re.fullmatch("[a-f0-9]{64}", receipt["player_sha256"]), "缺少播放器摘要")
    adapter, inputs, load_sha, finished = loads(root / "load")
    require(receipt["load_sha256"] == load_sha, "首帧记录或发布文件摘要不符")
    images = {name: gzip.decompress((root / f"{name}.rgba8.gz").read_bytes()) for name in IMAGES}
    require(all(len(image) == 1920 * 1080 * 4 for image in images.values()), "人群画面尺寸错误")
    hashes = {name: sha(image) for name, image in images.items()}
    summary, (gpu, _, warm, checks) = series.review(root, receipt, inspect=inspect, budget=BUDGET,
                                                   limits=LIMIT_MS, inputs=inputs, rgba_sha=hashes)
    require(adapter == gpu, "播放器和宿主的适配器不同")
    require(frame_hash(images["warm"]) == warm, "暖态画面不符")
    for label, (count, expected) in zip(CONTROLS, checks):
        rgba = images[label]
        require(frame_hash(rgba) == expected, f"{label} 画面哈希不符")
        require(changed_pixels(images["warm"], rgba, label) == int(count), f"{label} 变化像素数不符")
    require(finished[-1] < summary["observed_ns"][0], "人群首帧和稳态运行顺序异常")
    return dict(summary, adapter=gpu, observed_ns=finished + summary["observed_ns"],
                binaries=dict(player=receipt["player_sha256"], crowd=receipt["exe_sha256"]))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", nargs="?", type=Path, help="缺省复核仓库收据")
    parser.add_argument("--capture", action="store_true", help="在全新目录采集并复核")
    args = parser.parse_args()
    if args.capture:
        if not args.folder:
            parser.error("采集须指定新目录")
        capture(args.folder.resolve(), series.build(PROGRAMS))
    print(json.dumps(verify(args.folder or EVIDENCE), indent=2))
