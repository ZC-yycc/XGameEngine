"""在同一接影墙上回放转向序列，核对投射体筛选与中灰墙的空间和运动误差。"""
import argparse
import json
from pathlib import Path
from statistics import median

from PIL import Image

from parallel import check_workers, digest
import wall_filter as wf
import window_shadows as win

SIZES = (1024, 2048, 4096)
WIDTH, HEIGHT = 1920, 1080


def verify_header(record, n, source):
    if (record["layout"] != "turn" or record["plan"] != win.plan(n, 240)
            or record["extent"] != "1920x1080" or record["device"] != source["device"]
            or record["surface_sha256"] != source["surface_sha256"]
            or record["camera_culled"] != source["camera_culled"]
            or len(record["images"]) != 240 or len(set(record["images"])) != 240
            or any(len(bytes.fromhex(x)) != 32 for x in record["images"])):
        raise ValueError("转向设备、工作量、相机或逐帧图像不符")
    win.check_cascades("turn", record["shadow_work"], n, 240)
    check_workers(f"{n}-3", record["workers"], 8, 240)


def coverage(before, after, cpu):
    """在原三个模型的顺序下，对齐实窗计数与独立的逐组 CPU 回放。"""
    if after["images"] != before["images"] or "grey_wall" in after:
        raise ValueError("筛选改变了原墙画面")
    extra = []
    for (draws, skipped), (new_draws, new_skipped) in zip(
            before["shadow_work"], after["shadow_work"], strict=True):
        if new_draws != draws or new_skipped < skipped:
            raise ValueError("绘制或投射数量异常")
        extra.append(new_skipped-skipped)
    for row in cpu:
        step = row["step"] + 24
        if (sum(row["culled"]) != before["shadow_work"][step][1]
                or sum(row["removed"]) != extra[step] or min(row["removed"]) < 0):
            raise ValueError("逐组回放和实窗筛选不一致")
    return extra[24:264]


def compare_images(folder, count, out):
    headers = [json.loads((folder/str(s)/"frames.json").read_text()) for s in SIZES]
    wall = wf.read_lines(wf.BASE/"coast-device-long"/f"wall-{count}.jsonl")[1:]
    previous = {}
    with out.open("x", encoding="utf8", newline="\n") as f:
        def emit(record):
            print(json.dumps(record, separators=(",", ":")), file=f)

        emit(dict(headers=headers))
        for step, sample in enumerate(wall):
            images = {}
            for size, meta in zip(SIZES, headers, strict=True):
                path = folder/str(size)/f"turn-{step}.rgba"
                if digest(path) != meta["images"][step] or path.stat().st_size != WIDTH*HEIGHT*4:
                    raise ValueError("中灰序列原图与记录不一致")
                images[size] = Image.frombytes("RGBA", (WIDTH, HEIGHT), path.read_bytes()).convert("RGB")
            errors = []
            for size in SIZES[:2]:
                frame = images[size]
                ref = images[4096]
                delta = win.error(frame, ref)
                pair = win.residual(frame, ref)
                if step:
                    delta.append(sum(win.error(a,b)[0] for a,b in zip(previous[size], pair, strict=True)))
                previous[size] = pair
                errors.append(delta)
            points = []
            for point in sample["points"]:
                xy = point["samples"][1][:2]
                points.append([xy, *[im.getpixel(tuple(xy)) for im in images.values()]])
            emit(dict(step=step, errors=errors, points=points))


def verify_grey(path, count, original):
    meta, *frames = wf.read_lines(path)
    headers = meta["headers"]
    for size, record in zip(SIZES, headers, strict=True):
        verify_header(record, count, original)
        if (record["binary"] != original["binary"] or record["side"] != original["side"]
                or record["grey_wall"] != size or record["images"] == original["images"]):
            raise ValueError("缺少独立中灰墙或实测阴影尺寸")
    if headers[0]["shadow_work"] != original["shadow_work"]:
        raise ValueError("只改墙色不应改变投射数量")
    wall = wf.read_lines(wf.BASE/"coast-device-long"/f"wall-{count}.jsonl")[1:]
    samples = []
    totals = [[0,0,0], [0,0,0]]
    improved = [0,0,0]
    for i, (frame, prior) in enumerate(zip(frames, wall, strict=True)):
        if frame["step"] != i or len(frame["errors"]) != 2:
            raise ValueError("帧号或档位错误")
        for sums, values in zip(totals, frame["errors"], strict=True):
            if (len(values) != 2 + int(i > 0) or any(type(x) is not int or x < 0 for x in values)
                    or not 0 < values[0] <= values[1] <= 255*values[0]
                    or values[0] > WIDTH*HEIGHT*3*255 or (i and values[2] > WIDTH*HEIGHT*3*510)):
                raise ValueError("空间或运动误差非法")
            for j,value in enumerate(values):
                sums[j] += value
        for j,(a,b) in enumerate(zip(*frame["errors"], strict=True)):
            improved[j] += b < a
        for p, old in zip(frame["points"], prior["points"], strict=True):
            if (p[0] != old["samples"][1][:2] or len(p) != 4
                    or any(len(rgb) != 3 or any(type(x) is not int or x not in range(256) for x in rgb)
                           for rgb in p[1:])):
                raise ValueError("墙面交点或颜色不符")
            samples.append(p[1:])
    return dict(totals=totals, improved=improved, points=len(samples),
                white=[sum(rgb==[255,255,255] for rgb in group) for group in zip(*samples)],
                differences=[sum(abs(x-y) for p in samples for x,y in zip(p[j],p[2])) for j in (0,1)])


def verify(folder, n):
    source, *scan = wf.read_lines(wf.BASE/"coast-texels"/f"scan-{n}.jsonl")
    current, *layers = wf.read_lines(folder/f"scan-{n}.jsonl")
    verify_header(current,n,source)
    if layers != scan:
        raise ValueError("三档全图摘要、光空间深度或几何射线改变")
    cpu = [row for row in wf.read_lines(folder/"groups.jsonl") if row["count"] == n]
    probes = [row for row in scan if row.get("size")==1024]
    for row, ref in zip(cpu, probes, strict=True):
        if row["step"] != ref["step"] or row["casters"] != ref["casters"]:
            raise ValueError("回放姿态或模型顺序不符")
    extra = coverage(source, current, cpu)
    data = verify_grey(folder/f"grey-{n}.jsonl", n, current)
    print(n, "第四级每帧额外剔除最小/中位/最大/总数",min(extra),median(extra),max(extra),sum(extra))
    print("中灰墙",data)
    return extra,data


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--compare", type=Path, help="读取三个分辨率目录并保存中灰序列数据")
    parser.add_argument("--count", type=int, choices=(24336,32768))
    args = parser.parse_args()
    if args.compare:
        if not args.count:
            parser.error("生成中灰墙数据需要数量")
        compare_images(args.folder, args.count, args.compare)
    else:
        for number in ((args.count,) if args.count else (24336,32768)):
            verify(args.folder,number)
