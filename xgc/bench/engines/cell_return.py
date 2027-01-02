"""分区返程的宿主分项。压力、短折返、完整节拍路线和独立读回分别验算。"""
import argparse
from hashlib import sha256
import json
from pathlib import Path
from statistics import median

import cell_history as history
from cell_commit import stages
from cell_route import compare


def breakdown(row):
    _, worst, phases = stages(row)
    assert len(row["host"]) == len(row["events"])
    for event, parts, internal in zip(row["events"], row["host"], row["commits"], strict=True):
        assert len(parts) == 4 and min(parts) >= 0
        assert sum(parts) + sum(internal.values()) <= event[5]
    values = []
    for event, parts in zip(row["events"][1:], row["host"][1:], strict=True):
        step = event[0]
        capture, overlay, align, activate = [v / 1e3 for v in parts]
        host = phases[step]["host_ns"] / 1e3
        values.append(dict(step=step, capture=capture, overlay=overlay, align=align,
                           activate=activate, host=host, commit=event[5] / 1e3, frame=row["frames"][step] / 1e3))
    return values, worst


def check_short(row, sizes, source, history_id):
    assert not row["images"] and row["source"] == source and row["peak_sample_bytes"] > 0
    history.check_history(row, sizes, 10000, returning=True)
    assert history.identity(row)[1:] == history_id
    result = history.paced(row, 513)
    values, _ = breakdown(row)
    assert [v["step"] for v in values] == [64, 192, 321, 449]
    return dict(**values[2], max_commit=result["commit99"], over=result["over"],
                before_commit=row["events"][3][4] / 1e3, frame99=result["frame99"],
                late=result["late"], missed=len(result["misses"]), peak=result["peak_mib"],
                decode=row["stream"]["decode_ns"] / 1e6)


def capture_extra(path, root, program, *, sweep):
    """诊断固定采四条，独立画面程序采两次 GPU 回读。"""
    digest = sha256(program.read_bytes()).hexdigest()
    index = (root / "fixture.json").read_bytes()
    trials = [("return-images", n) for n in (0, 10000)] if sweep else [
        ("cpu", 10000), ("return", 0), ("return", 10000), ("return", 10000)]
    with path.open("x", encoding="utf8") as out:
        if sweep:
            print(json.dumps(dict(binary=digest, index_sha256=sha256(index).hexdigest())), file=out)
        for mode, edits in trials:
            row = history.run(program, root, mode, str(edits))
            assert sha256(program.read_bytes()).hexdigest() == digest
            assert (root / "fixture.json").read_bytes() == index
            print(json.dumps(row, separators=(",", ":")), file=out, flush=True)

def check_images(row, anchor):
    assert not row["starts"] and row["images"]
    samples = [0, *range(188, 197), *range(316, 325), 512]
    for image, step in zip(row["images"], samples, strict=True):
        assert image[0] == step and image[1:3] == [3, 12] and len(image[3]) == 64
    assert row["images"][0] == anchor
    hashes = {frame: digest for frame, _, _, digest in row["images"]}
    assert all(digest == hashes[512 - frame] for frame, digest in hashes.items())
    assert len(set(hashes.values())) > 1
    return hashes


def verify(directory):
    old = directory.parent / "cell-history"
    groups = history.verify(directory, old / "baseline.jsonl")
    with (old / "departures" / "forward.jsonl").open(encoding="utf8") as data:
        previous = json.loads(next(data))
        sample = next(r for r in map(json.loads, data) if r["edits"] == 10000)
    source = sample["source"]
    history_id = history.identity(sample)[1:]
    with (directory / "forward.jsonl").open(encoding="utf8") as data:
        header = json.loads(next(data))
        header.pop("mode")
    assert header["cells"] == previous["cells"] and header["index_sha256"] == previous["index_sha256"]
    sizes = {(x, z): size for x, z, size in header["cells"]}
    ids = {}
    for name in ("forward", "reverse", "images", "reference", "drive", *history.RETEST):
        with (directory / f"{name}.jsonl").open(encoding="utf8") as data:
            assert json.loads(next(data)) == dict(header, mode=name)
            for row in map(json.loads, data):
                breakdown(row)
                if name == "images":
                    ids[row["edits"]] = history.identity(row)
    with (directory / "baseline.jsonl").open(encoding="utf8") as data:
        row = json.loads(next(data))
        assert not row["starts"] and not row["images"]
        history.check_history(row, sizes, 10000)
        assert row["source"] == source and history.identity(sample) == history.identity(row)
        breakdown(row)
        for item, edits in zip(data, (0, 10000, 10000), strict=True):
            row = json.loads(item)
            history.check_history(row, sizes, edits, returning=True)
            assert row["source"] == source and not row["images"]
            if edits:
                assert history.identity(row) == history.identity(sample)
            history.paced(row, 513)
            breakdown(row)
    pairs = [[], []]
    starts = set()
    world = None
    for mode in ("return", "return-reverse"):
        with (directory / f"{mode}.jsonl").open(encoding="utf8") as data:
            assert json.loads(next(data)) == dict(header, mode=mode)
            for item, (pair, count, variant) in zip(data, history.plan(mode), strict=True):
                row = json.loads(item)
                assert (row["pair"], row["edits"], row["variant"]) == (pair, count, variant)
                if world is None:
                    world = row["world"]
                assert row["world"] == world
                starts.add(tuple(row["starts"]))
                pairs[variant].append(check_short(row, sizes, source, history_id))
    assert len(starts) == 20 and world == sample["world"]
    with (directory / "images.jsonl").open(encoding="utf8") as data:
        next(data)
        images = json.loads(next(data))["images"]
    with (old / "departures" / "images.jsonl").open(encoding="utf8") as data:
        next(data)
        assert images == json.loads(next(data))["images"]
    with (directory / "sweep.jsonl").open(encoding="utf8") as data:
        meta = json.loads(next(data))
        assert len(meta["binary"]) == 64 and meta["index_sha256"] == header["index_sha256"]
        expected = None
        for row, count in zip(map(json.loads, data), (0, 10000), strict=True):
            history.check_history(row, sizes, count, returning=True)
            assert row["source"] == source and history.identity(row) == ids[count]
            breakdown(row)
            hashes = check_images(row, images[0])
            expected = expected or hashes
            assert hashes == expected
    return groups, pairs


def report(directory):
    groups, pairs = verify(directory)
    for key in pairs[0][0]:
        values = [(a[key], b[key]) for a, b in zip(*pairs, strict=True)]
        print("返程", key, *[list(col) for col in zip(*values)],
              [round(v, 2) for v in compare(values)] if min(t[0] for t in values) else "")
    for name, count in history.RETEST.items():
        groups[name + "-all"] = [a + b for a, b in zip(groups[count], groups[name], strict=True)]
    for count, (before, after) in groups.items():
        for key in ("commit50", "commit99", "frame99", "route_ms", "ready_ms",
                    "crossing_ms", "boundary_ms", "peak_mib"):
            values = [(a[key], b[key]) for a, b in zip(before, after, strict=True)]
            print(count, key, *(round(median(c), 3) for c in zip(*values)),
                  [round(v, 2) for v in compare(values)] if min(a for a, _ in values) else "")
    for name in ("reference", "drive"):
        with (directory / f"{name}.jsonl").open(encoding="utf8") as data:
            next(data)
            row = json.loads(next(data))
        values, worst = breakdown(row)
        print(name, history.paced(row))
        for v in values:
            if v["step"] in (3137, 6465, 9793, worst):
                print(name, v)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--before", type=Path, metavar="PROGRAM")
    group.add_argument("--sweep", type=Path, metavar="PROGRAM")
    parser.add_argument("--root", type=Path)
    args = parser.parse_args()
    if args.sweep or args.before:
        if not args.root:
            parser.error("采集需要原生目录 --root")
        output = "sweep.jsonl" if args.sweep else "baseline.jsonl"
        capture_extra(args.directory / output, args.root, args.sweep or args.before,
                      sweep=bool(args.sweep))
    else:
        report(args.directory)
