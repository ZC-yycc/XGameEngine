"""交错平台离线验算。只读原始帧和矩阵，不使用引擎的可见性结果。
以双精度几何投影独立计算本夹具各级的实例数和连续区间。贴边时不替代运行时的保守判定。
"""
import struct
from itertools import groupby
from math import isfinite


def projection_planes(matrix):
    """从正交光源的变换矩阵构造六个投影区间。前三项为裁剪体在世界轴上的范围。"""
    if tuple(matrix[3::4]) != (0., 0., 0., 1.) or not all(map(isfinite, matrix)):
        raise ValueError("需要有限的正交光源矩阵")
    rows = [matrix[i:12:4] for i in range(3)]
    origin = [-matrix[12+i] + (.5 if i == 2 else 0.) for i in range(3)]
    extent = (1., 1., .5)
    # 逆变换将裁剪体中心和三个半轴转换到世界坐标。
    def world(i):
        j, k = (i+1) % 3, (i+2) % 3
        return [rows[j][(a+1)%3]*rows[k][(a+2)%3] -
                rows[j][(a+2)%3]*rows[k][(a+1)%3] for a in range(3)]
    inverse_columns = [world(i) for i in range(3)]
    det = sum(a*b for a, b in zip(rows[0], inverse_columns[0]))
    if not det:
        raise ValueError("光源矩阵不可逆")
    axes = []
    for i, coeff in enumerate(zip(*inverse_columns)):
        center = sum(a*b for a, b in zip(origin, coeff))/det
        radius = sum(abs(a*b) for a, b in zip(extent, coeff))/abs(det)
        axes.append(([float(i == j) for j in range(3)], center, radius))
    return axes + list(zip(rows, origin, extent))


def blocks(casters, n, step):
    # 方块、圆柱和球体的局部盒均为 [-0.5, 0.5]³。分组先还原中心和半径。
    sizes = [1+(n+2)//3, (n+1)//3, n//3]
    if len(casters) != (n+1)*64:
        raise ValueError("矩阵数量不符")
    transforms = struct.iter_unpack("<16f", casters)
    for size in sizes:
        group = []
        for start in range(0, size, step):
            count = min(size-start, step)
            lo = [float("inf")]*3
            hi = [-float("inf")]*3
            for _ in range(count):
                t = next(transforms)
                if t[3::4] != (0., 0., 0., 1.) or not all(map(isfinite, t)):
                    raise ValueError("投射矩阵不是有限仿射变换")
                for i in range(3):
                    r = .5*(abs(t[i])+abs(t[i+4])+abs(t[i+8]))
                    lo[i] = min(lo[i], t[i+12]-r)
                    hi[i] = max(hi[i], t[i+12]+r)
            group.append((count, [(a+b)*.5 for a, b in zip(lo, hi)], [(b-a)*.5 for a, b in zip(lo, hi)]))
        yield group


def visible(block, axes):
    _, center, radius = block
    for coeff, mid, half in axes:
        gap = abs(sum(c*x for c, x in zip(coeff, center))-mid)-half
        if gap > sum(abs(c)*r for c, r in zip(coeff, radius)):
            return False
    return True


def predict(frame, casters, n, step):
    if len(frame) != 1008 or step not in (8, 1024):
        raise ValueError("需要完整的场景参数和已知的分组大小")
    groups = list(blocks(casters, n, step))
    layers = []
    for layer in range(4):
        # Frame 中依次为相机矩阵、相机位置、环境光、9 组球谐和天空参数，合计 256 字节。
        axes = projection_planes(struct.unpack_from("<16f", frame, 256+64*layer))
        draws = []
        for group in groups:
            keep = [visible(block, axes) for block in group]
            runs = sum(ok for ok, _ in groupby(keep))
            if step == 1024 and runs:
                first, end = keep.index(True), len(keep) - keep[::-1].index(True)
                keep = [first <= i < end for i in range(len(keep))]
                runs = 1
            draws.append([sum(b[0] for b, v in zip(group, keep) if v), runs])
        layers.append(draws)
    return layers


# 粗判仅用于评估下一版候选的工作量。先沿用整级判空，统计各模型分段和待细查小组数。
SPANS = (32, 64, 128, 256, 512, 1024)


def envelope(boxes):
    lo = [min(c[j]-r[j] for _, c, r in boxes) for j in range(3)]
    hi = [max(c[j]+r[j] for _, c, r in boxes) for j in range(3)]
    return (sum(b[0] for b in boxes), [(x+y)/2 for x, y in zip(lo, hi)],
            [(y-x)/2 for x, y in zip(lo, hi)])


def classify(box, axes):
    """预留投影半宽的万分之一。返回整段在外、需要细查、整段在内。"""
    _, center, radius = box
    inside = True
    for coeff, mid, half in axes:
        gap = abs(sum(c*x for c, x in zip(coeff, center))-mid)-half
        r = sum(abs(c)*x for c, x in zip(coeff, radius))
        if gap > r + half*1e-4:
            return -1
        if gap + r > -half*1e-4:
            inside = False
    return int(inside)


def sweep(frame, casters, n):
    """用原始小组逐项复核每档粗判，结果只计判定次数，不代表耗时。"""
    if len(frame) != 1008 or n < 3:
        raise ValueError("需要完整帧和三个模型")
    groups = list(blocks(casters, n, 8))
    scene = envelope([b for g in groups for b in g])
    active = [projection_planes(struct.unpack_from("<16f", frame, 256+64*i)) for i in range(4)]
    active = [axes for axes in active if visible(scene, axes)]
    result = {}
    for span in SPANS:
        step = span//8
        parents = fine = 0
        for group in groups:
            for start in range(0, len(group), step):
                children = group[start:start+step]
                bounds = envelope(children)
                for axes in active:
                    parents += 1
                    state = classify(bounds, axes)
                    if not state:
                        fine += len(children)
                    elif any(visible(b, axes) != (state > 0) for b in children):
                        raise ValueError("粗判与小组结果不一致")
        result[str(span)] = [parents, fine]
    return dict(groups=len(active)*sum(map(len, groups)), spans=result)
