"""离线重放冻结的 LanternHarbor。仅使用标准库，所有证据留在本次输出目录。"""

import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess


# 固定验收航程，避免两个阶段都换成同一份缩短或空白输入而通过比较。
# 摘要只覆盖按空格分隔、按 LF 连接的有效行，跨平台复制允许改变换行。
VOYAGE_SHA256 = "bf88343f52477e33d8e955eba988266b4088330770c9c6b3027c0b6758e239b4"
FRAMES = 895
FINAL_ENTITIES = {
    "Camera", "Water", "Island", "Tower", "Gallery", "BeaconLamp", "Roof", "Pier",
    "Rock.A", "Rock.B", "Boat", "BoatMast", "BoatSail", "Buoy", "HUD.Panel",
    "HUD.Title", "HUD.Score", "HUD.Hint", "HUD.Button",
}


def _timeline(voyage: Path) -> list:
    lines = [
        " ".join(line.split()) for line in voyage.read_text(encoding="utf-8").splitlines()
        if line.strip() and not line.lstrip().startswith("#")
    ]
    if sha256("\n".join(lines).encode()).hexdigest() != VOYAGE_SHA256:
        raise ValueError("验收输入与冻结的 voyage-895.input 不一致")
    # 两端都从 1 起算。同帧先抬键再按键，必须保留原序。
    return [
        {"frame": int(frame), "key": "Key" + key, "pressed": action == "down"}
        for frame, key, action in (line.split() for line in lines[1:])
    ]


def _check_scene(raw: bytes):
    # 只认冻结编辑器输出的 pretty RON 层级，把 HUD 文本绑定到对应实体。
    # 点亮灯塔后两盏灯笼与 LampShade 均已销毁，单看报告里的场景名无法区分。
    scene = raw.decode("utf-8").replace("\r\n", "\n")
    # Moon 在 lights 中，字段缩进与实体相同，不能混入实体计数。
    header, _, entities = scene.partition("\n    entities: [\n")
    body, end, _ = entities.partition("\n    ],\n")
    parts = re.split(r'^            name: "([^"\n]+)",\n', body, flags=re.M)
    names = parts[1::2]
    if (not end or '\n    name: "Lighthouse Point",' not in header
            or len(names) != len(FINAL_ENTITIES) or set(names) != FINAL_ENTITIES):
        raise RuntimeError("灯塔终态场景或实体集合不符")
    by_name = dict(zip(names, parts[2::2]))
    for name, expected in [
        ("HUD.Score", "Lanterns 2/2  Beacon lit"),
        ("HUD.Hint", "Voyage complete. The harbor is safe tonight."),
    ]:
        if re.findall(r'^ +content: "([^"\n]*)",$', by_name[name], re.M) != [expected]:
            raise RuntimeError(f"灯塔未点亮或航程未完成，{name} 不符")


def _check_report(report: dict, package: Path, dump: Path, event_count: int) -> dict:
    expected = {
        "ok": True, "project": "LanternHarbor", "scene": "Scenes/harbor.ron",
        "scene_name": "Lantern Harbor", "scene_current": "Scenes/lighthouse.ron",
        "scene_loads": 1, "frames": FRAMES, "input_events": event_count,
        "fixed_steps": FRAMES, "entities": len(FINAL_ENTITIES),
        "non_finite_transforms": 0, "error_samples": [],
    }
    if not isinstance(report, dict):
        raise RuntimeError("冻结编辑器未返回对象报告")
    for key, value in expected.items():
        actual = report.get(key)
        if type(actual) is not type(value) or actual != value:
            raise RuntimeError(f"冻结报告 {key} 不符，期望 {value!r}，实际 {actual!r}")
    for key, path in (("root", package), ("scene_dump", dump)):
        actual = report.get(key)
        if not isinstance(actual, str) or not Path(actual).is_absolute() or not path.samefile(actual):
            raise RuntimeError(f"冻结报告 {key} 未指向本次回放")
    for section, field in (("logs", "error"), ("audio", "failed_clips")):
        stats = report.get(section)
        if not isinstance(stats, dict) or type(stats.get(field)) is not int or stats[field] != 0:
            raise RuntimeError(f"冻结报告 {section}.{field} 缺失或存在错误")
    # 两关共记录出发、收集五盏灯、切关、到达和点亮九条游戏日志。
    if type(report["logs"].get("info")) is not int or report["logs"]["info"] < 9:
        raise RuntimeError("冻结报告缺少完整航程的游戏日志")
    return {key: report[key] for key in expected}


def replay(editor: Path, package: Path, voyage: Path, output: Path) -> dict:
    """运行一次旧端验收，保留原始证据，仅返回可跨工作目录逐项比较的字段。"""
    if not all(path.is_absolute() for path in (editor, package, voyage, output)):
        raise ValueError("冻结回放要求全部路径为绝对路径")
    events = _timeline(voyage)
    output.mkdir(parents=True, exist_ok=False)
    script = output / "input.json"
    report = output / "report.json"
    dump = output / "scene.ron"
    stdout = output / "stdout.txt"
    script.write_bytes(json.dumps(events, ensure_ascii=True).encode())
    command = [
        editor, "--headless", "--frames", str(FRAMES), "--input-script", script,
        "--report", report, "--dump-scene", dump, package,
    ]
    with stdout.open("xb") as out, (output / "stderr.txt").open("xb") as err:
        result = subprocess.run(command, cwd=output, stdout=out, stderr=err,
                                stdin=subprocess.DEVNULL, timeout=120, check=False)
    if result.returncode != 0:
        raise RuntimeError(f"冻结编辑器退出码 {result.returncode}，见 {output}")
    try:
        raw = report.read_bytes()
        if not raw or raw != stdout.read_bytes():
            raise RuntimeError("冻结编辑器 stdout 与报告不一致")
        receipt = _check_report(json.loads(raw), package, dump, len(events))
        scene = dump.read_bytes()
        _check_scene(scene)
    except (OSError, ValueError) as error:
        raise RuntimeError(f"冻结回放证据缺失或无效，见 {output}") from error
    return {**receipt, "dump_sha256": sha256(scene).hexdigest()}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for argument in ("editor", "package", "voyage", "output"):
        parser.add_argument(argument, type=Path)
    print(json.dumps(replay(**vars(parser.parse_args())), sort_keys=True))
