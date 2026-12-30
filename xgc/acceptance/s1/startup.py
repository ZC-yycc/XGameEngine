"""S1 新文件名、同名再次及固定文件名的播放器首帧，三组各四个入口。"""

import json
from pathlib import Path
import re
import tempfile

import cold
import paired_images
from s1 import window
from program_image import digest
from series import ROUNDS, require, sha

SIZES = (50000, 200000)
MATERIALS = tuple(f"Materials/building-{i}.mat" for i in range(8))


def materials(root):
    return {name: digest(root / name) for name in MATERIALS}


def capture(out, player, cli):
    out.mkdir()
    with tempfile.TemporaryDirectory(dir=out.parent, prefix="s1-load-") as tmp:
        fixtures = Path(tmp) / "fixtures"
        cold.prepare(fixtures, player, cli, SIZES)
        # 先做新文件名启动，不能用重启的结果替换第一次打开的超限样本。
        paired_images.capture(out / "images", fixtures, None, player)
        cold.capture(out / "fixed", player, fixtures, len(ROUNDS))
        for count in SIZES:
            native = Path(cold.source(fixtures, count)["root"])
            packed = fixtures / f"pack-{count}"
            files = materials(native)
            require(files == materials(packed), "发布包改变静态城材质")
            (out / f"materials-{count}.json").write_text(json.dumps(files, indent=2) + "\n", encoding="utf8")
            (out / f"cook-{count}.json").write_bytes((packed / "cook.json").read_bytes())


def verify(root, player_sha, reference=window.CURRENT):
    pairs = root / "images"
    require(not (pairs / "failures.json").exists(), "存在首帧失败记录")
    batch = json.loads((pairs / "pairs.json").read_bytes())
    require(batch["sha256"] == {"head": player_sha}, "首帧使用了不同的播放器")
    files = batch["inputs"]
    rows = {}
    for phase in ("first", "repeat"):
        rows[phase], _ = cold.verify(pairs / "head" / phase, len(ROUNDS), city_inputs=files, reference=reference)
    rows["fixed"], fixed = cold.verify(root / "fixed", len(ROUNDS), reference=reference)
    require(fixed == files, "三组首帧使用了不同文件")
    names = [cold.filename(i, count, cooked) for i in range(len(ROUNDS))
             for count, cooked in cold.ORDER[::(-1 if i % 2 else 1)]]
    require([r["log"] for r in batch["runs"]] == names, "首帧入口或顺序异常")
    # 从进程自己的回包检查运行文件名，不能只看采集脚本声称复制了几次。
    seen = set()
    sequence = []
    for run in batch["runs"]:
        image = run["image"]
        require(run["side"] == "head" and re.fullmatch(r"s1-[a-f0-9]{32}\.exe", image)
                and image not in seen, "首次启动文件名重复或异常")
        seen.add(image)
        for phase in ("first", "repeat"):
            row = rows[phase][run["log"]]
            require(row["image"] == image, "播放器文件名与采集记录不同")
            sequence.append(row)
    fixed_names = {row["image"] for row in rows["fixed"].values()}
    require(len(fixed_names) == 1 and fixed_names.isdisjoint(seen), "固定文件名启动异常")
    sequence.extend(rows["fixed"][name] for name in names)
    last = 0
    samples = set()
    adapter = sequence[0]["adapter"]
    for row in sequence:
        require(row["adapter"] == adapter and row["static_meshes"] == 1 and row["skin_meshes"] == 0,
                "首帧适配器或网格不符")
        timing = tuple(sorted(row["ms"].items()))
        require(type(row["pid"]) is int and row["pid"] > 0 and type(row["finished_ns"]) is int
                and row["finished_ns"] > last and timing not in samples, "首帧计量重复或乱序")
        last = row["finished_ns"]
        samples.add(timing)
    expected = None
    for count in SIZES:
        manifest = (root / f"cook-{count}.json").read_bytes()
        require(files[f"{count}/cook.json"] == {"bytes": len(manifest), "sha256": sha(manifest)},
                "发布清单摘要不符")
        cooked = json.loads(manifest)
        paths = [item["path"] for item in cooked["files"]]
        # 归档静态城的播放器只认可其原始清单字节。新程序必须采集当前格式。
        if player_sha == "3523e29db1e630d2fac5ab5d5c62deac8401e05ad931830983fa23965ed973e7":
            recorded = {50000: "0b92bb1dc55906668bb6ca0bca8c6e2902f3b7b6ea90225c940e98c2f5b58dfc",
                        200000: "b74e711642d57bf99ac12bede33881b7826184e23320908192aa56d7f6e78a90"}
            require(sha(manifest) == recorded[count], "静态城归档清单变化")
        else:
            require(cooked["version"] == 5, "发布清单版本不符")
        require(sorted(paths) == [*MATERIALS, "Worlds/Scenes/city.xgcb"],
                "发布包模型或材质清单异常")
        hashes = json.loads((root / f"materials-{count}.json").read_bytes())
        require(set(hashes) == set(MATERIALS) and (expected is None or hashes == expected),
                "两档材质不一致")
        expected = hashes
    return adapter, expected, sequence[0]["finished_ns"], last
