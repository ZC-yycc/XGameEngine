"""S1 同机交替首帧测量。每个入口用新文件名启动，再用原名启动，分开保留两次读数。"""

import argparse
import json
import shutil
import subprocess
import tempfile
from pathlib import Path
from uuid import uuid4

import cold
from program_image import checked_image
from series import digest


def capture(out, fixtures, base, head):
    out.mkdir(parents=True, exist_ok=False)
    executables = {"base": base, "head": head} if base is not None else {"head": head}
    hashes = {key: digest(exe) for key, exe in executables.items()}
    if base is not None and hashes["base"] == hashes["head"]:
        raise ValueError("两版播放器相同")
    runs = []
    failures = {}
    adapter = None
    for side in executables:
        for phase in ("first", "repeat"):
            (out / side / phase).mkdir(parents=True)
    for i in range(5):
        step = -1 if i % 2 else 1
        for count, cooked in cold.ORDER[::step]:
            name = cold.filename(i, count, cooked)
            for side in list(executables)[::step]:
                with tempfile.TemporaryDirectory(dir=out) as tmp:
                    image = Path(tmp).resolve() / f"s1-{uuid4().hex}.exe"
                    shutil.copyfile(executables[side], image)
                    runs.append({"log": name, "side": side, "image": image.name})
                    for phase in ("first", "repeat"):
                        log = out / side / phase / name
                        with checked_image(image, hashes[side], log.parent / "image-check.json"):
                            try:
                                row = cold.sample(log, image, fixtures, count, cooked)
                                if adapter is None:
                                    adapter = row["adapter"]
                                if row["adapter"] != adapter:
                                    raise ValueError("两版全部样本须使用同一显卡和驱动")
                                print(side, phase, name, row["ms"]["to_first_frame"], flush=True)
                            except (subprocess.CalledProcessError, ValueError, KeyError) as error:
                                failures[log.relative_to(out).as_posix()] = str(error)
    metadata = {"sha256": hashes, "runs": runs, "inputs": cold.inputs(fixtures, [50000, 200000])}
    (out / "pairs.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf8")
    if failures:
        (out / "failures.json").write_text(json.dumps(failures, ensure_ascii=False, indent=2), encoding="utf8")
        raise ValueError(f"采集失败 {failures}")
    return metadata


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("out", "fixtures", "base", "head"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    metadata = capture(args.out, args.fixtures.resolve(), args.base, args.head)
    missed = []
    for side in ("base", "head"):
        for phase in ("first", "repeat"):
            print(side, phase)
            try:
                cold.verify(args.out / side / phase, 5, city_inputs=metadata["inputs"])
            except SystemExit as error:
                print(error)
                if side == "head":
                    missed.append(phase)
    if missed:
        raise SystemExit(f"候选版超限 {missed}")
