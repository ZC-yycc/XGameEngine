"""将 S6 原生窗口的同一份校时记录按呈现编号导出，保留首像素缺测帧。"""

import argparse
import io
import json
from pathlib import Path
from zipfile import ZipFile

from series import require, sha
from window import detailed, paired_runs, verified_runs


def report(archive, name):
    # 只读一份归档快照。完整核验这一批的原文、程序和进程身份后再读取目标帧表。
    require(archive.stat().st_size <= 32 << 20, "归档超过 32 MiB")
    source = io.BytesIO(archive.read_bytes())
    with ZipFile(source) as records:
        require(sum(f.file_size for f in records.infolist()) <= 64 << 20, "原文超过 64 MiB")
        names = records.namelist()
        if "continuous-1.log" in names or "mailbox-1.log" in names:
            runs = list(paired_runs("continuous" if "continuous-1.log" in names else "mailbox"))
        else:
            runs = [(f"stages-{i}.log", "stages") for i in range(1, 6)]
        groups = dict(runs)
        require(name in groups, "需要校时的阶段日志名")
        raw = records.read(name)
    batch = list(verified_runs(source, runs))
    require(len({item[1] for item in batch}) == len(batch), "重复进程")
    pid, _, data, bounds = detailed(raw, groups[name])
    valid = iter(zip(data["queue_to_output_lower"], data["queue_to_output_upper"], strict=True))
    frames = []
    for i, pixel in enumerate(bounds):
        frame = {k: data[k][i] for k in ("update", "tessellation", "painter", "submit", "present",
                                        "gpu", "composition", "present_to_queue_upper")}
        frame.update(present_id=i+1, pixel=pixel, after_queue=next(valid) if pixel else None)
        frames.append(frame)
    require(len(frames) == len(data["present"]) and next(valid, None) is None, "呈现记录未完整对齐")
    return dict(format="xgc-s6-1", run=name, pid=int(pid), binary=batch[0][4], log=sha(raw),
                refresh=data["refresh"][0], frames=frames)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("name")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    payload = report(args.archive, args.name)
    text = json.dumps(payload, ensure_ascii=False, allow_nan=False, indent=2)
    with args.output.open("x", encoding="utf8") as stream:
        stream.write(text + "\n")
    print(f'{len(payload["frames"])} 帧，{sum(bool(row["pixel"]) for row in payload["frames"])} 次有效首像素输出')


if __name__ == "__main__":
    main()
