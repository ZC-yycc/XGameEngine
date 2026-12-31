"""按同一世界位置比较常驻与流送画面。检查两个方向、回程、默认材质和作者材质。"""
import json
from pathlib import Path

EVIDENCE = Path(__file__).resolve().parents[1] / "evidence"
SAMPLES = 320 * 180 * 3


def sequence(run, first, axis, wet):
    assert run["wet"] is wet and run["axis"] == axis
    stream = run["stream"]
    assert stream["activated"] == stream["jobs"] == 15 and stream["unloaded"] == 6
    assert stream["peak_slots"] == 12 and stream["peak_entities"] == 1536
    assert stream["failures"] == stream["stale"] == stream["canceled"] == 0
    frames = run["frames"]
    assert len(frames) == 64
    previous = 0
    for i, f in enumerate(frames):
        out = 16 <= i < 48
        x = first[0] + int(out and axis == 0)
        z = first[1] + int(out and axis == 2)
        assert f["origin"] == {"x": x, "z": z} and f["frame"] == i
        assert f["road"] == 1 + ((z + 782) * 16 + x - 781) * 128
        assert f["draws"] == [[3, 12], [3, 12]]
        a, b = f["hashes"]
        assert len(a) == len(b) == 64 and (a == b) == (f["total"] == 0)
        assert 0 <= f["peak"] <= 255 and f["peak"] <= f["total"] <= f["peak"] * SAMPLES
        assert abs(f["total"] - previous) <= f["motion"] <= f["total"] + previous
        if i < 16:
            assert a == b
        previous = f["total"]
    assert len({f["hashes"][0] for f in frames}) >= 32
    return (max(f["total"] for f in frames) / SAMPLES,
            max(f["motion"] for f in frames) / SAMPLES,
            max(f["peak"] for f in frames))


def verify(path, original):
    new, old = [json.loads(p.read_text(encoding="utf8")) for p in (path, original)]
    assert all(new[k] == old[k] for k in ("source", "gpu", "backend"))
    assert old["rain"] != new["rain"]
    assert len(old["runs"]) == 4 and len(new["runs"]) == 8
    scores = []
    for i, run in enumerate(new["runs"]):
        first = [(782, -781), (783, -777)][i // 4]
        axis, wet = (i // 2 % 2) * 2, bool(i % 2)
        measured = sequence(run, first, axis, wet)
        scores.append(measured)
        if wet:
            dry = new["runs"][i - 1]["frames"]
            assert all(a["hashes"][0] != b["hashes"][0]
                       for a, b in zip(dry, run["frames"], strict=True))
        if i < 4:
            prior = old["runs"][i]
            before = sequence(prior, first, axis, wet)
            if wet:
                assert before[0] > 1 and before[1] > 1
            else:
                assert prior["frames"] == run["frames"]
        assert measured[0] < 0.05 and measured[1] < 0.05, (i, measured)
    return scores


if __name__ == "__main__":
    for index, score in enumerate(verify(EVIDENCE / "cell-motion-world.json",
                                         EVIDENCE / "cell-motion-local.json")):
        print(index, "spatial / motion / peak", *score)
