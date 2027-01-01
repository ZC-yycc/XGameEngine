"""用跨区 TAA 的像素和 HDR 回读复算失败/通过记录，复现前后保留同一个像素观察点。"""
import argparse
import hashlib
import json
from pathlib import Path


def archive(folder, log, tag):
    import numpy as np

    rows = [json.loads(line.split("ORIGIN ")[-1]) for line in log.read_text(encoding="utf8").splitlines()
            if "ORIGIN " in line]
    for row, (x, z) in zip(rows, ((0, 0), (781, -782)), strict=True):
        if row["home"] != {"x": x, "z": z} or len(row["frames"]) != 32:
            raise ValueError("原点或帧数不符")
        previous = None
        for n, frame in enumerate(row["frames"]):
            paths = [folder / f"{x}-{z}-{n}-{k}" for k in (0, 1)]

            def load(suffix, dtype):
                return [np.fromfile(p.with_suffix(suffix), dtype).reshape(144, 256, 4) for p in paths]

            a, b = load(".rgba", np.uint8)
            diff = a[:, :, :3].astype(np.int16) - b[:, :, :3]
            motion = 0 if previous is None else np.abs(diff-previous).sum()
            if (frame["frame"] != n or np.abs(diff).sum() != frame["total"]
                    or np.abs(diff).max() != frame["peak"] or motion != frame["motion"]):
                raise ValueError("原始回读与空间、运动或通道峰值不符")
            previous = diff
            h, g = load(".hdr", "<f2")
            worst = np.abs(h.astype(np.float32)-g.astype(np.float32))[:, :, :3]
            r, c, _ = map(int, np.unravel_index(worst.argmax(), worst.shape))
            # (106,54) 为改前最后一帧的峰值，另查其上一行。全图峰值仍独立计算。
            frame.update(hdr_sha256=[hashlib.sha256(t.tobytes()).hexdigest() for t in (h, g)],
                         hdr_peak=float(worst.max()), hdr_at=[c, r],
                         hdr_row=[float(t[53, 106, 0]) for t in (h, g)],
                         output=[int(t[54, 106, 0]) for t in (a, b)])
        yield dict(row, tag=tag)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("result", type=Path)
    p.add_argument("--before", type=Path, nargs=2, required=True, metavar=("FOLDER", "LOG"))
    p.add_argument("--after", type=Path, nargs=2, required=True, metavar=("FOLDER", "LOG"))
    args = p.parse_args()
    records = [*archive(*args.before, "jg"), *archive(*args.after, "jh")]
    if len({(r["adapter"], r["backend"]) for r in records}) != 1:
        p.error("切换原点前后设备不同")
    with args.result.open("x", encoding="utf8", newline="\n") as output:
        for record in records:
            print(json.dumps(record, separators=(",", ":")), file=output)
