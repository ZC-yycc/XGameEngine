"""按实窗回读建立的九位掩码，复核不同投射层级的访问次数和每个模型的槽号。"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

from parallel import digest

GROUPS = (10924, 10923, 10922)
SIZES = (8, 32, 256, 512, 1024)
ALL = 511
PLANES = 63


def validate(pair):
    outside, inside = pair
    if outside & inside or not (0 <= outside <= ALL and 0 <= inside <= ALL):
        raise ValueError("裁剪面或世界轴的内外标记冲突")


def replay(layer, size):
    validate(layer["scene"])
    reject, covered = layer["scene"]
    if reject:
        raise ValueError("本场景的四级都应存在投射体")
    tests = [0, 0, 0]
    visited = [0, 0, 0]
    runs, slots = [], []
    base = kept = 0
    for n, levels in zip(GROUPS, layer["models"], strict=True):
        lookup = dict(zip(SIZES, levels, strict=True))
        for step, pairs in lookup.items():
            if len(pairs) != (n+step-1)//step:
                raise ValueError("模型尾组数量不符")
            for pair in pairs:
                validate(pair)
        leaves = lookup[8]
        expected = [i for i in range(n) if leaves[i//8][0] == 0]
        actual = []
        # 与引擎顺序一致，六面在前、三轴在后。遇到第一项判外即终止。
        def visit(start, level, todo):
            step = (size, 32, 8)[level]
            end = min(n, start+step)
            visited[level] += 1
            outside, inside = lookup[step][start//step]
            denied = todo & outside
            checked = todo & ((denied ^ (denied-1)) if denied else ALL)
            tests[0] += (checked & PLANES).bit_count()
            tests[1] += (checked >> 6).bit_count()
            if level < 2:
                tests[2] += (checked & PLANES & ~outside).bit_count()
            if denied:
                return
            remaining = todo & ~inside
            if not remaining or level == 2:
                actual.extend(range(start, end))
            else:
                for i in range(start, end, (32, 8)[level]):
                    visit(i, level+1, remaining)

        for i in range(0, n, size):
            visit(i, 0, ALL & ~covered)
        if actual != expected:
            raise ValueError("分层筛选与每个底层盒独立测试的保留槽号不同")
        start = kept
        for i in actual:
            if kept != start and runs[-1][1] == base+i:
                runs[-1][1] += 1
            else:
                runs.append([base+i, base+i+1])
            kept += 1
        if start == kept:
            runs.append([base, base])
        slots.append([start, kept])
        base += n
    if len(runs) == len(slots):
        slots, runs = runs, []
    if (slots, runs, base-kept) != (layer["slots"], layer["runs"], layer["hidden"]):
        raise ValueError("分层筛选结果、绘制区间或隐去数量与实测不符")
    return visited+tests


def verify(path, reference):
    head, *layers = map(json.loads, path.read_text(encoding="utf8").splitlines())
    probe = json.loads(reference.read_text(encoding="utf8").splitlines()[0])
    if (len(layers) != 4 or probe["key"] != "1024-0" or probe["layout"] != "interleaved"
            or head != {k: probe["planes"][k] for k in ("frame", "casters")}
            or sum(v["hidden"] for v in layers) != probe["shadow_work"][-16][1]):
        raise ValueError("输入或四级合计投射量与海岸记录不符")
    return {size: [replay(layer, size) for layer in layers] for size in SIZES[2:]}


def capture(path, reference, prefix):
    row = json.loads(reference.read_text(encoding="utf8").splitlines()[0])
    header = {}

    def check_inputs():
        for key in ("frame", "casters"):
            file = prefix.with_suffix("."+key)
            header[key] = [file.stat().st_size, digest(file)]
            if header[key] != row["planes"][key]:
                raise ValueError("原始帧与海岸记录不符")

    check_inputs()
    manifest = Path(__file__).resolve().parents[2]/"Cargo.toml"
    # 临时目录绑定到本次执行，避免把先前采集的分类结果与新矩阵混用。
    with tempfile.TemporaryDirectory() as folder:
        masks = Path(folder)/"masks.json"
        env = dict(os.environ, XGC_CASCADE_CAPTURE=str(prefix.resolve()), XGC_CASCADE_MASKS=str(masks))
        subprocess.run(["cargo", "test", "--manifest-path", str(manifest), "--locked", "-p", "xgc-render",
                        "--lib", "visibility::cascade::", "--", "--include-ignored", "--test-threads=1"],
                       env=env, check=True)
        layers = json.loads(masks.read_text(encoding="utf8"))
    check_inputs()
    with path.open("x", encoding="utf8", newline="\n") as out:
        for item in [header, *layers]:
            print(json.dumps(item, separators=(",", ":")), file=out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("reference", type=Path)
    parser.add_argument("--capture", type=Path, metavar="PREFIX", help="从同一相位的原始文件重新采集")
    args = parser.parse_args()
    if args.capture:
        capture(args.path, args.reference, args.capture)
    print("大段、32项、8项的访问次数，裁剪面、世界轴和最小支撑点测试次数")
    for group, cases in verify(args.path, args.reference).items():
        print(group, list(map(sum, zip(*cases))))
