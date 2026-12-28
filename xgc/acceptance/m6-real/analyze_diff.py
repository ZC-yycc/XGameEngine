#!/usr/bin/env python3
"""两份同尺寸截图逐像素归因（复刻 xgc-render/src/diff.rs 的 parity 口径）。

用途：`xgc parity` 只给总量；本脚本把结构性差异（单通道 >=8）按
xgc-render 的轮廓带口径（中心像素与 8 邻域任一分量差 > 40，两图取并集）
拆成轮廓/内部，并对内部像素做连通域聚类、按 HUD / 场景分区、导出裁剪图。
只读 PNG、只写 --out 目录；不修改任何图像或阈值。
"""
import argparse
import os
import sys

try:
    from PIL import Image
except ImportError:
    print("截图分析需要 Pillow", file=sys.stderr)
    raise

PARITY_EDGE_THRESHOLD = 40
HUD_RECT = (24, 24, 444, 190)  # HUD.Panel: offset_min=(24,24) offset_max=(444,190)


def load_rgba(path):
    image = Image.open(path).convert("RGBA")
    return image.width, image.height, image.tobytes()


def edge_mask(width, height, rgba):
    """逐像素：中心与 8 邻域任一分量差 > 40 即轮廓带。"""
    stride = width * 4
    mask = bytearray(width * height)
    for y in range(height):
        row = y * stride
        for x in range(width):
            c = row + x * 4
            r0, g0, b0 = rgba[c], rgba[c + 1], rgba[c + 2]
            hit = False
            for dy in (-1, 0, 1):
                ny = y + dy
                if ny < 0 or ny >= height:
                    continue
                nrow = ny * stride
                for dx in (-1, 0, 1):
                    if dx == 0 and dy == 0:
                        continue
                    nx = x + dx
                    if nx < 0 or nx >= width:
                        continue
                    n = nrow + nx * 4
                    if (
                        abs(r0 - rgba[n]) > PARITY_EDGE_THRESHOLD
                        or abs(g0 - rgba[n + 1]) > PARITY_EDGE_THRESHOLD
                        or abs(b0 - rgba[n + 2]) > PARITY_EDGE_THRESHOLD
                    ):
                        hit = True
                        break
                if hit:
                    break
            if hit:
                mask[y * width + x] = 1
    return mask


def clusters(points, width):
    """8 连通聚类；points 是 (x, y) 列表，返回 [(count, minx, miny, maxx, maxy, [(x,y),...])]。"""
    remaining = set(points)
    out = []
    while remaining:
        seed = remaining.pop()
        stack = [seed]
        comp = [seed]
        while stack:
            x, y = stack.pop()
            for dx in (-1, 0, 1):
                for dy in (-1, 0, 1):
                    if dx == 0 and dy == 0:
                        continue
                    p = (x + dx, y + dy)
                    if p in remaining:
                        remaining.remove(p)
                        stack.append(p)
                        comp.append(p)
        xs = [p[0] for p in comp]
        ys = [p[1] for p in comp]
        out.append((len(comp), min(xs), min(ys), max(xs), max(ys), comp))
    out.sort(key=lambda c: (-c[0], c[2], c[1]))
    return out


def in_hud(x, y):
    return HUD_RECT[0] <= x <= HUD_RECT[2] and HUD_RECT[1] <= y <= HUD_RECT[3]


def analyze(reference_path, candidate_path, out_dir, tag):
    w1, h1, a = load_rgba(reference_path)
    w2, h2, b = load_rgba(candidate_path)
    if (w1, h1) != (w2, h2):
        raise SystemExit(f"尺寸不同：{w1}x{h1} vs {w2}x{h2}")
    width, height = w1, h1
    ea = edge_mask(width, height, a)
    eb = edge_mask(width, height, b)
    structural = []
    edge_structural = 0
    interior = []
    buckets = {"same": 0, "1": 0, "2-3": 0, "4-7": 0, ">=8": 0}
    for y in range(height):
        base = y * width * 4
        for x in range(width):
            c = base + x * 4
            d = max(abs(a[c] - b[c]), abs(a[c + 1] - b[c + 1]), abs(a[c + 2] - b[c + 2]))
            if d == 0:
                buckets["same"] += 1
            elif d == 1:
                buckets["1"] += 1
            elif d <= 3:
                buckets["2-3"] += 1
            elif d <= 7:
                buckets["4-7"] += 1
            else:
                buckets[">=8"] += 1
                structural.append((x, y))
                if ea[y * width + x] or eb[y * width + x]:
                    edge_structural += 1
                else:
                    interior.append((x, y))
    structural = set(structural)
    hud_struct = sum(1 for x, y in structural if in_hud(x, y))
    hud_interior = sum(1 for x, y in interior if in_hud(x, y))
    pixel_count = width * height
    lines = []
    lines.append(f"== {tag}: {reference_path} vs {candidate_path}")
    lines.append(f"size={width}x{height} pixels={pixel_count}")
    lines.append(f"buckets={buckets}")
    lines.append(
        f"structural={len(structural)} ({len(structural) / pixel_count * 100:.4f}%) "
        f"edge={edge_structural} interior={len(interior)} ({len(interior) / pixel_count * 100:.4f}%)"
    )
    lines.append(
        f"HUD rect={HUD_RECT}: structural={hud_struct} (interior={hud_interior}); "
        f"scene: structural={len(structural) - hud_struct} (interior={len(interior) - hud_interior})"
    )
    comps = clusters(interior, width)
    lines.append(f"interior clusters={len(comps)}; top clusters (count, x0..x1, y0..y1, where):")
    for count, x0, y0, x1, y1, comp in comps[:15]:
        where = "HUD" if in_hud((x0 + x1) // 2, (y0 + y1) // 2) else "scene"
        # 采样几个像素的颜色，便于判断是文字/阴影/几何
        samples = []
        for x, y in comp[:3]:
            c = (y * width + x) * 4
            samples.append((x, y, tuple(a[c : c + 3]), tuple(b[c : c + 3])))
        lines.append(f"  n={count} bbox=({x0},{y0})..({x1},{y1}) {where} samples={samples}")
    # 内部像素最大差与坐标分布
    if interior:
        diffs = []
        for x, y in interior:
            c = (y * width + x) * 4
            d = max(abs(a[c] - b[c]), abs(a[c + 1] - b[c + 1]), abs(a[c + 2] - b[c + 2]))
            diffs.append((d, x, y))
        diffs.sort(reverse=True)
        lines.append(f"interior max_delta={diffs[0][0]} at ({diffs[0][1]},{diffs[0][2]}); top10={diffs[:10]}")
        xs = sorted({x for _, x, _ in diffs})
        ys = sorted({y for _, _, y in diffs})
        lines.append(f"interior x range {xs[0]}..{xs[-1]}, y range {ys[0]}..{ys[-1]}")
    os.makedirs(out_dir, exist_ok=True)
    # 裁剪最差块与 HUD 区域，便于人工目检
    reference_img = Image.open(reference_path).convert("RGB")
    candidate_img = Image.open(candidate_path).convert("RGB")
    # 内部像素 bbox 外扩 24px
    crops = {}
    if interior:
        xs = [x for x, _ in interior]
        ys = [y for _, y in interior]
        crops["interior-bbox"] = (max(0, min(xs) - 24), max(0, min(ys) - 24), min(width, max(xs) + 25), min(height, max(ys) + 25))
    crops["hud"] = (0, 0, 480, 210)
    for name, box in crops.items():
        for label, img in (("reference", reference_img), ("candidate", candidate_img)):
            img.crop(box).save(os.path.join(out_dir, f"{tag}-{name}-{label}.png"))
        lines.append(f"crop {name}: box={box}")
    report = "\n".join(lines) + "\n"
    with open(os.path.join(out_dir, f"{tag}.analysis.txt"), "w", encoding="utf-8") as f:
        f.write(report)
    print(report, end="")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--reference", required=True)
    ap.add_argument("--candidate", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--tag", required=True)
    args = ap.parse_args()
    if not args.tag or any(c not in "._-" and not c.isalnum() for c in args.tag):
        ap.error("标签仅允许字母、数字、点号、连字符和下划线")
    analyze(args.reference, args.candidate, args.out, args.tag)


if __name__ == "__main__":
    main()
