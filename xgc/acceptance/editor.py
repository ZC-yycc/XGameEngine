"""在有显卡的 Windows 上串行采集 S6，或在 CI 上复算同一组原始收据。"""

import argparse
import gzip
import json
import math
from pathlib import Path
import re

from systems import check_case, single
import series
from program_image import digest
from series import require, sha

HERE = Path(__file__).resolve().parent
EVIDENCE = HERE / "s6/evidence/editor-20261228"
PROGRAMS = ("editor",)
CASE = "app::editor_city_tests::editor_city_50k"
UI = ("idle", "select", "inspector_edit", "undo", "redo")
PASSES = ("shadow_cascade_0", "shadow_cascade_1", "shadow_cascade_2", "shadow_cascade_3",
          "instanced", "msaa_resolve", "tone_map")
BUDGET = 1_000_000_000
LOAD = "project_open_post_write_and_warm_cache"
SUBMIT = "viewport_timestamped_cpu_submit"
WALL = "viewport_timestamped_submit_through_queue_completion_wall"
SPAN = "viewport_gpu_first_begin_to_last_end"
TOTAL = "viewport_gpu_pass_sum"
LIMIT_MS = {**{name + "_cpu": 8 for name in UI}, SUBMIT: 8, LOAD: 500, SPAN: 4, TOTAL: 4}


def samples(text, label, count):
    return series.nanoseconds(single(text, rf"(?m)^s6 {label} n=(.+)$"), label, count)


def timings(text):
    data = {LOAD: samples(text, LOAD, 5)}
    for name in UI:
        count = 32 if name == "idle" else 10
        for stage in ("cpu", "layout", "tessellation"):
            key = f"{name}_{stage}"
            data[key] = samples(text, key, count)
        require(data[name + "_cpu"] == [a + b for a, b in zip(data[name + "_layout"],
                                                               data[name + "_tessellation"])],
                f"{name} 布局和网格耗时与 UI 总时长不符")
    passes = ["viewport_gpu_" + name for name in PASSES]
    for name in [SUBMIT, WALL, *passes, TOTAL, SPAN]:
        data[name] = samples(text, name, 30)
    require(all(cpu <= wall for cpu, wall in zip(data[SUBMIT], data[WALL])), "队列完成早于提交")
    starts = json.loads(single(text, r"(?m)^s6 viewport_gpu_offsets_ns=(.+)$"))
    series.check_passes(starts, [data[key] for key in passes], data[TOTAL], data[SPAN])
    return data


def inspect(log):
    text = check_case(log, CASE)
    pid, nonce = single(text, r"(?m)^s6 fixture=project-([1-9]\d*)-([1-9]\d*) entities=50000 "
                        r"parents=49949 mesh_entities=2000 scene_file_bytes=19780357 "
                        r"initial_hash=ac57d14b6fbfaecc$")
    single(text, r"(?m)^s6 final_hash=ac57d14b6fbfaecc$")
    single(text, r"(?m)^s6 viewport_gpu_timestamp=measured capture_off_on_rgba_equal_bytes=1440000 "
                 r"egui_gpu_compositor=unmeasured native_surface=unmeasured$")
    adapter, period = single(text, r"(?m)^s6 viewport_gpu_adapter=(AdapterInfo \{ .+ \}) "
                             r"resolved_msaa=4 shadow_resolution=2048 timestamp_period_ns=([\d.]+)$")
    single(adapter, r"device_type: (?:DiscreteGpu|IntegratedGpu)\b")
    require(math.isfinite(float(period)) and float(period) > 0, "GPU 时间戳周期异常")
    single(text, "(?m)^s6 viewport_fingerprint=" + re.escape(adapter) + "$")
    covered, stats = single(text, r"(?m)^s6 viewport=800x450 covered_pixels=(\d+) stats=RenderStats \{ (.+) \}$")
    for key, expected in (("draws", 2000), ("draw_calls", 1), ("passes", 2),
                          ("directional_shadow_passes", 4), ("directional_shadow_draw_calls", 4)):
        require(int(single(stats, rf"\b{key}: (\d+)\b")) == expected, f"{key} 绘制数异常")
    for label in ["project_open", "viewport_cpu_submit",
                  *(f"{name}_{part}" for name in UI for part in ("layout", "tessellation"))]:
        single(text, rf"(?m)^s6 {label} rust_test_thread_alloc_calls=\d+ rust_requested_bytes=\d+$")
    peak = int(single(text, r"(?m)^s6 after_viewport process_working_set_bytes=\d+ "
                      r"process_lifetime_peak_working_set_bytes=([1-9]\d*) "))
    return (int(pid), int(nonce)), (adapter, period, int(covered)), peak, timings(text)


# 原生世界 v7 与项目清单 v5。S6 固定 game_id，保证每轮输入摘要一致。
INPUTS = {"project.xgc": "35a77667a2579a5169cea5e57d2512391c657fd21b9de5c2c6f1b727139ad8a7",
          "scenes/city.json": "5b600dfe81410ef5519e6d86158359b8efc54e7a773b14a64372c0ba66ecbc24"}
# 只用于复算 2026-12-28 已归档的指定程序收据，采集始终要求 INPUTS。
RECORDED_INPUTS = {**INPUTS, "project.xgc": "e9943731cff656b792e530e2eadaa614804c116fb66cd05e2bdc34a913c105d0"}


def capture(out, programs):
    out.mkdir(parents=True, exist_ok=False)
    control = None

    def collect(temp, pid, nonce):
        nonlocal control
        project = temp / f"project-{pid}-{nonce}"
        inputs = {p: digest(project / p) for p in INPUTS}
        require(inputs == INPUTS, "项目清单或场景内容不符")
        rgba = (project / "viewport.rgba8").read_bytes()
        if control is None:
            control = rgba
            (out / "viewport.rgba8.gz").write_bytes(gzip.compress(rgba, mtime=0))
        require(control == rgba, "视口逐字节比对失败")
        return dict(inputs=inputs, rgba8_sha256=sha(rgba))

    receipt = series.capture(out, programs["editor"], scene="S6", case=CASE, switch="-Editor",
                             inspect=inspect, collect=collect)
    (out / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf8")


def verify(root=EVIDENCE):
    receipt = json.loads((root / "receipt.json").read_bytes())
    rgba = gzip.decompress((root / "viewport.rgba8.gz").read_bytes())
    require(len(rgba) == 800 * 450 * 4, "视口尺寸不符")
    coverage = sum(rgba[i:i+4] != rgba[:4] for i in range(0, len(rgba), 4))
    require(coverage >= 2000, "覆盖像素过少")
    inputs = INPUTS
    if receipt["exe_sha256"] == "3c90fa3e9bd5ef45640a59af22eb1dc00973e05589988ab7fe3013adebe69f2c":
        inputs = RECORDED_INPUTS
    summary, frame = series.review(root, receipt, inspect=inspect, budget=BUDGET, limits=LIMIT_MS,
                                   inputs=inputs, rgba_sha=sha(rgba))
    require(frame[2] == coverage, "覆盖像素数与画面不符")
    return dict(summary, covered_pixels=coverage, adapter=frame[0], binaries=dict(editor=receipt["exe_sha256"]))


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
