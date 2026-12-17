#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""LanternHarbor（灯塔港）独立真实项目生成器（M6 验收用）。

**来源声明**：这是一个为 XGC 割接 M6 全新创作的独立项目，不复制
SampleScene / CharacterDemo / BehaviorsDemo / XGame 的任何场景、脚本、
模型、音频或材质；只参考旧 XGameEngine 的磁盘格式（project.ron / 场景 RON /
预制体 RON / .meta / .mat / input.ron）与脚本 API 约定。

产物：
  xgc/acceptance/real-project/LanternHarbor/   旧 XGameEngine 格式源项目（迁移源）
  xgc/acceptance/real-project/inputs/         旧端 --input-script 与 XGC --replay 输入

脚本幂等：重复运行会按固定 GUID/固定字节覆盖生成物，不触碰迁移回执。
"""

import hashlib
import json
import math
import os
import shutil
import struct
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
PROJECT = os.path.join(HERE, "LanternHarbor")
INPUTS = os.path.join(HERE, "inputs")


def guid(key: str) -> str:
    """稳定 GUID：同一 key 永远得到同一 32 位小写十六进制串。"""
    return hashlib.md5(("xgc-m6-lantern-harbor-v1:" + key).encode("utf-8")).hexdigest()


def g(key: str) -> str:
    return "guid://" + guid(key)


def num(x: float) -> str:
    s = f"{x:.6f}".rstrip("0")
    if s.endswith("."):
        s += "0"
    if s == "-0.0":
        s = "0.0"
    return s


def vec3(v):
    return "(" + ", ".join(num(c) for c in v) + ")"


def write_text(rel: str, text: str):
    path = os.path.join(PROJECT, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    return path


def write_meta(rel: str, key: str, kind: str):
    body = "(\n    guid: \"%s\",\n    kind: %s,\n)\n" % (guid(key), kind)
    write_text(rel + ".meta", body)


# ---------------------------------------------------------------------------
# 小工具：向量 / 四元数
# ---------------------------------------------------------------------------

def vsub(a, b):
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def vcross(a, b):
    return (
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    )


def vnorm(a):
    n = math.sqrt(a[0] * a[0] + a[1] * a[1] + a[2] * a[2])
    return (a[0] / n, a[1] / n, a[2] / n)


def look_rotation(forward, up_hint=(0.0, 1.0, 0.0)):
    """与引擎 `camera::look_rotation` 同式：right = cross(up, dir)，再转四元数。"""
    d = vnorm(forward)
    r = vnorm(vcross(up_hint, d))
    u = vnorm(vcross(d, r))
    m00, m01, m02 = r[0], u[0], d[0]
    m10, m11, m12 = r[1], u[1], d[1]
    m20, m21, m22 = r[2], u[2], d[2]
    trace = m00 + m11 + m22
    if trace > 0.0:
        s = math.sqrt(trace + 1.0) * 2.0
        w = 0.25 * s
        x = (m21 - m12) / s
        y = (m02 - m20) / s
        z = (m10 - m01) / s
    elif m00 > m11 and m00 > m22:
        s = math.sqrt(1.0 + m00 - m11 - m22) * 2.0
        w = (m21 - m12) / s
        x = 0.25 * s
        y = (m01 + m10) / s
        z = (m02 + m20) / s
    elif m11 > m22:
        s = math.sqrt(1.0 + m11 - m00 - m22) * 2.0
        w = (m02 - m20) / s
        x = (m01 + m10) / s
        y = 0.25 * s
        z = (m12 + m21) / s
    else:
        s = math.sqrt(1.0 + m22 - m00 - m11) * 2.0
        w = (m10 - m01) / s
        x = (m02 + m20) / s
        y = (m12 + m21) / s
        z = 0.25 * s
    return (x, y, z, w)


# ---------------------------------------------------------------------------
# 自建 GLB（纯标准库，无外部依赖）
# ---------------------------------------------------------------------------

def build_tris(faces, center=(0.0, 0.0, 0.0)):
    """faces: [(a,b,c), ...] -> 扁平着色三角形（自动按中心朝外定向，保证 CCW）。"""
    tris = []
    for a, b, c in faces:
        n = vcross(vsub(b, a), vsub(c, a))
        ln = math.sqrt(n[0] ** 2 + n[1] ** 2 + n[2] ** 2)
        if ln < 1e-9:
            continue
        n = (n[0] / ln, n[1] / ln, n[2] / ln)
        cen = ((a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0)
        out = vsub(cen, center)
        if n[0] * out[0] + n[1] * out[1] + n[2] * out[2] < 0.0:
            b, c = c, b
            n = (-n[0], -n[1], -n[2])
        tris.append(((a, n), (b, n), (c, n)))
    return tris


def quad(a, b, c, d):
    return [(a, b, c), (a, c, d)]


def write_glb(path: str, tris, color, name: str):
    positions, normals, indices = [], [], []
    for i, tri in enumerate(tris):
        for p, n in tri:
            positions.append(p)
            normals.append(n)
            indices.append(i * 3 + tri.index((p, n)))
        # tri.index 对同顶点重复会有歧义；上面写法只用于去重前，改用显式计数：
    # 重算（避免 tri.index 在重复坐标上出错）：直接逐顶点追加。
    positions, normals, indices = [], [], []
    idx = 0
    for tri in tris:
        for p, n in tri:
            positions.append(p)
            normals.append(n)
            indices.append(idx)
            idx += 1
    if len(indices) > 65535:
        raise SystemExit("mesh too large for u16 indices")

    minp = [min(p[k] for p in positions) for k in range(3)]
    maxp = [max(p[k] for p in positions) for k in range(3)]

    pos_bytes = b"".join(struct.pack("<3f", *p) for p in positions)
    nrm_bytes = b"".join(struct.pack("<3f", *n) for n in normals)
    idx_bytes = b"".join(struct.pack("<H", i) for i in indices)
    if len(idx_bytes) % 4:
        idx_bytes += b"\x00" * (4 - len(idx_bytes) % 4)
    bin_blob = pos_bytes + nrm_bytes + idx_bytes
    off_pos = 0
    off_nrm = len(pos_bytes)
    off_idx = len(pos_bytes) + len(nrm_bytes)

    gltf = {
        "asset": {"version": "2.0", "generator": "lantern-harbor-generate.py"},
        "scene": 0,
        "scenes": [{"nodes": [0], "name": name}],
        "nodes": [{"mesh": 0, "name": name}],
        "meshes": [
            {
                "name": name,
                "primitives": [
                    {
                        "attributes": {"POSITION": 0, "NORMAL": 1},
                        "indices": 2,
                        "material": 0,
                        "mode": 4,
                    }
                ],
            }
        ],
        "materials": [
            {
                "name": name + "_mat",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [color[0], color[1], color[2], 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.6,
                },
            }
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": len(positions),
                "type": "VEC3",
                "min": minp,
                "max": maxp,
            },
            {"bufferView": 1, "componentType": 5126, "count": len(normals), "type": "VEC3"},
            {"bufferView": 2, "componentType": 5123, "count": len(indices), "type": "SCALAR"},
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": off_pos, "byteLength": len(pos_bytes), "target": 34962},
            {"buffer": 0, "byteOffset": off_nrm, "byteLength": len(nrm_bytes), "target": 34962},
            {"buffer": 0, "byteOffset": off_idx, "byteLength": len(idx_bytes), "target": 34963},
        ],
        "buffers": [{"byteLength": len(bin_blob)}],
    }
    js = json.dumps(gltf, separators=(",", ":"), ensure_ascii=True).encode("utf-8")
    js += b" " * ((4 - len(js) % 4) % 4)
    bin_blob += b"\x00" * ((4 - len(bin_blob) % 4) % 4)
    total = 12 + 8 + len(js) + 8 + len(bin_blob)
    with open(path, "wb") as f:
        f.write(struct.pack("<4sII", b"glTF", 2, total))
        f.write(struct.pack("<I4s", len(js), b"JSON"))
        f.write(js)
        f.write(struct.pack("<I4s", len(bin_blob), b"BIN\x00"))
        f.write(bin_blob)


def make_boat_glb(path: str):
    # 沿 +X 指向船头的小船壳：三站（船尾/船中/船头），闭合棱柱。
    stations = [
        (-1.15, 0.35, 0.40, -0.18, 0.28),
        (-0.15, 0.35, 0.46, -0.24, 0.34),
        (1.15, 0.35, 0.05, -0.08, 0.02),
    ]
    def corners(st):
        x, yt, wt, yb, wb = st
        return {
            "TL": (x, yt, wt),
            "TR": (x, yt, -wt),
            "BL": (x, yb, wb),
            "BR": (x, yb, -wb),
        }
    c = [corners(s) for s in stations]
    faces = []
    for i in range(2):
        a, b = c[i], c[i + 1]
        faces += quad(a["TL"], a["TR"], b["TR"], b["TL"])  # deck
        faces += quad(a["BL"], a["BR"], b["BR"], b["BL"])  # bottom
        faces += quad(a["TL"], a["TR"], b["TR"], b["BL"]) if False else []
        faces += quad(a["TL"], a["BL"], b["BL"], b["TL"])  # +Z side
        faces += quad(a["TR"], a["BR"], b["BR"], b["TR"])  # -Z side
    faces += quad(c[0]["TL"], c[0]["TR"], c[0]["BR"], c[0]["BL"])  # stern
    faces += quad(c[2]["TL"], c[2]["TR"], c[2]["BR"], c[2]["BL"])  # bow
    write_glb(path, build_tris(faces), (0.16, 0.26, 0.46), "boat")


def make_lantern_glb(path: str):
    top = (0.0, 0.38, 0.0)
    bot = (0.0, -0.38, 0.0)
    e = [(0.30, 0.0, 0.0), (0.0, 0.0, 0.30), (-0.30, 0.0, 0.0), (0.0, 0.0, -0.30)]
    faces = []
    for i in range(4):
        faces.append((top, e[i], e[(i + 1) % 4]))
        faces.append((bot, e[(i + 1) % 4], e[i]))
    write_glb(path, build_tris(faces), (1.0, 0.74, 0.24), "lantern")


def make_crate_glb(path: str):
    h = 0.4
    v = [(x, y, z) for x in (-h, h) for y in (-h, h) for z in (-h, h)]
    # 顶点下标：x*4 + y*2 + z
    def idx(x, y, z):
        return v[x * 4 + y * 2 + z]
    faces = []
    faces += quad(idx(0, 0, 0), idx(0, 1, 0), idx(1, 1, 0), idx(1, 0, 0))  # z-
    faces += quad(idx(0, 0, 1), idx(1, 0, 1), idx(1, 1, 1), idx(0, 1, 1))  # z+
    faces += quad(idx(0, 0, 0), idx(1, 0, 0), idx(1, 0, 1), idx(0, 0, 1))  # y-
    faces += quad(idx(0, 1, 0), idx(0, 1, 1), idx(1, 1, 1), idx(1, 1, 0))  # y+
    faces += quad(idx(0, 0, 0), idx(0, 0, 1), idx(0, 1, 1), idx(0, 1, 0))  # x-
    faces += quad(idx(1, 0, 0), idx(1, 1, 0), idx(1, 1, 1), idx(1, 0, 1))  # x+
    write_glb(path, build_tris(faces), (0.5, 0.34, 0.18), "crate")


# ---------------------------------------------------------------------------
# 自建 WAV（单声道 PCM16 44.1 kHz；与旧端 Beep.wav 同格式）
# ---------------------------------------------------------------------------

RATE = 44100


def write_pcm_wav(path: str, samples):
    frames = bytearray()
    for s in samples:
        s = max(-1.0, min(1.0, s))
        frames += struct.pack("<h", int(round(s * 32767.0)))
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(bytes(frames))


def make_bell(path: str):
    n = int(RATE * 0.8)
    out = []
    for i in range(n):
        t = i / RATE
        env = math.exp(-4.2 * t) * (1.0 - math.exp(-120.0 * t))
        s = (
            0.55 * math.sin(2 * math.pi * 880.0 * t)
            + 0.28 * math.sin(2 * math.pi * 1320.0 * t)
            + 0.14 * math.sin(2 * math.pi * 1760.0 * t)
            + 0.06 * math.sin(2 * math.pi * 2640.0 * t)
        )
        out.append(0.62 * env * s)
    write_pcm_wav(path, out)


def make_tide(path: str):
    n = int(RATE * 1.5)
    out = []
    for i in range(n):
        t = i / RATE
        env = min(1.0, t / 0.06) * min(1.0, (1.5 - t) / 0.12)
        swell = 0.65 + 0.35 * math.sin(2 * math.pi * 0.667 * t)
        s = (
            0.50 * math.sin(2 * math.pi * 196.0 * t)
            + 0.26 * math.sin(2 * math.pi * 294.0 * t)
            + 0.14 * math.sin(2 * math.pi * 392.0 * t)
            + 0.08 * math.sin(2 * math.pi * 588.0 * t)
        )
        out.append(0.50 * env * swell * s)
    write_pcm_wav(path, out)


# ---------------------------------------------------------------------------
# 旧格式 RON 片段
# ---------------------------------------------------------------------------

def comp_mesh(model: str, cid: int = 2, source_cid=None):
    ident = f"id: {cid}, source_component_id: Some({source_cid})" if source_cid is not None else f"id: {cid}"
    return (
        "                    (\n"
        f"                        identity: ({ident}),\n"
        "                        data: Mesh((\n"
        f"                            model: \"{model}\",\n"
        "                            morph_weights: [],\n"
        "                        )),\n"
        "                    ),\n"
    )


def comp_material(key: str, cid: int, source_cid=None):
    ident = f"id: {cid}, source_component_id: Some({source_cid})" if source_cid is not None else f"id: {cid}"
    return (
        "                    (\n"
        f"                        identity: ({ident}),\n"
        "                        data: Material((\n"
        f"                            asset: Some(\"{g(key)}\"),\n"
        "                            overrides: None,\n"
        "                        )),\n"
        "                    ),\n"
    )


def comp_camera(cid: int, fov: float, near: float, far: float):
    return (
        "                    (\n"
        f"                        identity: (id: {cid}),\n"
        "                        data: Camera((\n"
        f"                            fov: {num(fov)},\n"
        f"                            near: {num(near)},\n"
        f"                            far: {num(far)},\n"
        "                            active: true,\n"
        "                        )),\n"
        "                    ),\n"
    )


def comp_lua(key: str, cid: int, source_cid=None):
    ident = f"id: {cid}, source_component_id: Some({source_cid})" if source_cid is not None else f"id: {cid}"
    return (
        "                    (\n"
        f"                        identity: ({ident}),\n"
        "                        data: Lua(\n"
        f"                            path: \"{g(key)}\",\n"
        "                        ),\n"
        "                    ),\n"
    )


def comp_physics_static(half, cid: int, source_cid=None):
    ident = f"id: {cid}, source_component_id: Some({source_cid})" if source_cid is not None else f"id: {cid}"
    return (
        "                    (\n"
        f"                        identity: ({ident}),\n"
        "                        data: Physics((\n"
        "                            kind: Static,\n"
        "                            shape: Cuboid(\n"
        f"                                half_extents: {vec3(half)},\n"
        "                            ),\n"
        "                            mass: 0.0,\n"
        "                            friction: 0.7,\n"
        "                            restitution: 0.0,\n"
        "                            gravity_scale: 1.0,\n"
        "                            is_sensor: false,\n"
        "                        )),\n"
        "                    ),\n"
    )


def comp_ui_panel(cid: int, anchor_min, anchor_max, offset_min, offset_max, bg, border, border_w, radius, padding):
    return (
        "                    (\n"
        f"                        identity: (id: {cid}),\n"
        "                        data: Ui((\n"
        "                            kind: Panel,\n"
        f"                            anchor_min: {vec3(anchor_min) if len(anchor_min)==3 else '(' + ', '.join(num(v) for v in anchor_min) + ')'},\n"
        f"                            anchor_max: ({', '.join(num(v) for v in anchor_max)}),\n"
        f"                            offset_min: ({', '.join(num(v) for v in offset_min)}),\n"
        f"                            offset_max: ({', '.join(num(v) for v in offset_max)}),\n"
        "                            style: (\n"
        f"                                background: ({', '.join(num(v) for v in bg)}),\n"
        f"                                border_color: ({', '.join(num(v) for v in border)}),\n"
        f"                                border_width: {num(border_w)},\n"
        f"                                corner_radius: {num(radius)},\n"
        f"                                padding: {num(padding)},\n"
        "                            ),\n"
        "                            visible: true,\n"
        "                            interactable: true,\n"
        "                        )),\n"
        "                    ),\n"
    )


def comp_ui_text(cid: int, anchor_min, anchor_max, offset_min, offset_max, content, size, color, align="Left", valign="Middle", wrap=True, bold=False):
    return (
        "                    (\n"
        f"                        identity: (id: {cid}),\n"
        "                        data: Ui((\n"
        "                            kind: Text,\n"
        f"                            anchor_min: ({', '.join(num(v) for v in anchor_min)}),\n"
        f"                            anchor_max: ({', '.join(num(v) for v in anchor_max)}),\n"
        f"                            offset_min: ({', '.join(num(v) for v in offset_min)}),\n"
        f"                            offset_max: ({', '.join(num(v) for v in offset_max)}),\n"
        "                            text: (\n"
        f"                                content: \"{content}\",\n"
        f"                                size: {num(size)},\n"
        f"                                color: ({', '.join(num(v) for v in color)}),\n"
        f"                                align: {align},\n"
        f"                                valign: {valign},\n"
        f"                                wrap: {'true' if wrap else 'false'},\n"
        f"                                bold: {'true' if bold else 'false'},\n"
        "                            ),\n"
        "                            visible: true,\n"
        "                            interactable: true,\n"
        "                        )),\n"
        "                    ),\n"
    )


def comp_ui_button(cid: int, offset_min, offset_max, content, size, bg, border, text_color):
    return (
        "                    (\n"
        f"                        identity: (id: {cid}),\n"
        "                        data: Ui((\n"
        "                            kind: Button,\n"
        "                            anchor_min: (0.0, 0.0),\n"
        "                            anchor_max: (0.0, 0.0),\n"
        f"                            offset_min: ({', '.join(num(v) for v in offset_min)}),\n"
        f"                            offset_max: ({', '.join(num(v) for v in offset_max)}),\n"
        "                            style: (\n"
        f"                                background: ({', '.join(num(v) for v in bg)}),\n"
        f"                                border_color: ({', '.join(num(v) for v in border)}),\n"
        "                                border_width: 1.0,\n"
        "                                corner_radius: 6.0,\n"
        "                                padding: 6.0,\n"
        "                            ),\n"
        "                            text: (\n"
        f"                                content: \"{content}\",\n"
        f"                                size: {num(size)},\n"
        f"                                color: ({', '.join(num(v) for v in text_color)}),\n"
        "                                align: Center,\n"
        "                                valign: Middle,\n"
        "                                wrap: true,\n"
        "                                bold: true,\n"
        "                            ),\n"
        "                            visible: true,\n"
        "                            interactable: true,\n"
        "                        )),\n"
        "                    ),\n"
    )


def entity(eid, name, parent=None, prefab=None, pos=(0.0, 0.0, 0.0), rot=(0.0, 0.0, 0.0, 1.0), scale=(1.0, 1.0, 1.0),
           entries=None, next_id=None, prefab_identity=False):
    parent_s = "None" if parent is None else f"Some(({parent}))"
    if prefab is None:
        prefab_s = "None"
    else:
        prefab_s = "Some((\n                source: \"%s\",\n                source_id: (%d),\n                is_root: %s,\n            ))" % (
            g(prefab[0]), prefab[1], "true" if prefab[2] else "false")
    if prefab_identity:
        ti = "(\n                id: 1,\n                source_component_id: Some(1),\n            )"
    else:
        ti = "(\n                id: 1,\n            )"
    entries = entries or []
    if next_id is None:
        next_id = 2
    return (
        "        (\n"
        f"            id: ({eid}),\n"
        f"            name: \"{name}\",\n"
        f"            parent: {parent_s},\n"
        f"            prefab: {prefab_s},\n"
        "            layer: 0,\n"
        "            transform: (\n"
        f"                position: {vec3(pos)},\n"
        "                rotation: (" + ", ".join(num(v) for v in rot) + "),\n"
        f"                scale: {vec3(scale)},\n"
        "            ),\n"
        f"            transform_identity: {ti},\n"
        "            components: (\n"
        "                next_component_id: (\n"
        f"                    next_id: {next_id},\n"
        "                ),\n"
        "                entries: [\n"
        + "".join(entries)
        + "                ],\n"
        "            ),\n"
        "        ),\n"
    )


def scene_doc(name: str, entities, lights, ambient):
    light_s = ""
    for l in lights:
        light_s += (
            "        (\n"
            f"            name: \"{l['name']}\",\n"
            f"            kind: {l['kind']},\n"
            f"            direction: {vec3(l['direction'])},\n"
            f"            position: {vec3(l.get('position', (0.0, 0.0, 0.0)))},\n"
            f"            color: {vec3(l['color'])},\n"
            f"            intensity: {num(l['intensity'])},\n"
            f"            range: {num(l.get('range', 10.0))},\n"
            f"            casts_shadow: {'true' if l.get('casts_shadow', True) else 'false'},\n"
            f"            shadow_resolution: {l.get('shadow_resolution', 0)},\n"
            "        ),\n"
        )
    return (
        "(\n"
        "    format_version: 2,\n"
        f"    name: \"{name}\",\n"
        "    entities: [\n"
        + "".join(entities)
        + "    ],\n"
        "    lights: [\n"
        + light_s
        + "    ],\n"
        f"    ambient: {vec3(ambient)},\n"
        ")\n"
    )


# ---------------------------------------------------------------------------
# 脚本（旧 XGameEngine Lua API：start / fixed_update / pos / set_pos /
#        entity_id / entity_pos / destroy / ui_set_text / action_pressed /
#        axis / play_sound / load_scene / delta / state_get_or / state_set / log）
# ---------------------------------------------------------------------------

HARBOR_LUA = r"""-- LanternHarbor / Harbor：驾船收集 3 盏灯，回码头按 E 起航去灯塔。
-- 脚本挂在 Boat 实体上：set_pos 改的是自身（船）的位置。
local SPEED = 2.6
local COLLECT_RADIUS = 1.0
local LANTERN_NAMES = { "Lantern.1", "Lantern.2", "Lantern.3" }
local DOCK_MIN_X = -7.25
local DOCK_MAX_X = -4.20
local DOCK_MIN_Z = 1.45
local BOAT_Y = 0.35

local function dist2(ax, az, bx, bz)
    local dx = ax - bx
    local dz = az - bz
    return dx * dx + dz * dz
end

function start(ctx)
    local p = pos(ctx)
    state_set(ctx, "bx", p.x)
    state_set(ctx, "bz", p.z)
    state_set(ctx, "t", 0.0)
    state_set(ctx, "score", 0)
    state_set(ctx, "done", 0)
    state_set(ctx, "hint", "")
    for i = 1, 3 do
        state_set(ctx, "got" .. i, 0)
    end
    ui_set_text(ctx, entity_id(ctx, "HUD.Score"), "Lanterns 0/3  Cargo 0/2")
    log(ctx, "Harbor: voyage started")
end

local function set_hint(ctx, text)
    if state_get_or(ctx, "hint", "") ~= text then
        state_set(ctx, "hint", text)
        ui_set_text(ctx, entity_id(ctx, "HUD.Hint"), text)
    end
end

function fixed_update(ctx)
    local dt = delta(ctx)
    local t = state_get_or(ctx, "t", 0.0) + dt
    state_set(ctx, "t", t)

    local bx = state_get_or(ctx, "bx", -5.5)
    local bz = state_get_or(ctx, "bz", 1.0)
    local mx = axis(ctx, "MoveX")
    local my = axis(ctx, "MoveY")
    local len = math.sqrt(mx * mx + my * my)
    if len > 0.0001 then
        mx = mx / len
        my = my / len
        bx = bx + mx * SPEED * dt
        bz = bz - my * SPEED * dt
        if bx < -7.2 then bx = -7.2 end
        if bx > 4.6 then bx = 4.6 end
        if bz < -2.4 then bz = -2.4 end
        if bz > 1.9 then bz = 1.9 end
    end
    state_set(ctx, "bx", bx)
    state_set(ctx, "bz", bz)
    set_pos(ctx, bx, BOAT_Y, bz)

    local score = state_get_or(ctx, "score", 0)
    for i = 1, 3 do
        if state_get_or(ctx, "got" .. i, 0) == 0 then
            local lid = entity_id(ctx, LANTERN_NAMES[i])
            if lid ~= nil then
                local lp = entity_pos(ctx, lid)
                if lp ~= nil and dist2(bx, bz, lp.x, lp.z) <= COLLECT_RADIUS * COLLECT_RADIUS then
                    state_set(ctx, "got" .. i, 1)
                    score = score + 1
                    state_set(ctx, "score", score)
                    destroy(ctx, lid)
                    play_sound(ctx, "Resources/Audio/bell.wav", 0.8, 1.0)
                    log(ctx, string.format("Harbor: collected lantern %d/3", score))
                    ui_set_text(ctx, entity_id(ctx, "HUD.Score"),
                        string.format("Lanterns %d/3  Cargo 0/2", score))
                end
            end
        end
    end

    if state_get_or(ctx, "done", 0) == 1 then
        return
    end

    local in_dock = bx <= DOCK_MAX_X and bx >= DOCK_MIN_X and bz >= DOCK_MIN_Z
    local all = score >= 3
    local pressed = action_pressed(ctx, "Interact")
    if all and in_dock and pressed then
        state_set(ctx, "done", 1)
        set_hint(ctx, "Casting off to the lighthouse...")
        play_sound(ctx, "Resources/Audio/tide.wav", 0.7, 0.8)
        log(ctx, "Harbor: cast off to the lighthouse")
        load_scene(ctx, "Scenes/lighthouse.ron")
        return
    end
    if pressed and in_dock and not all then
        log(ctx, string.format("Harbor: dock master needs all 3 lanterns (%d/3)", score))
    end
    if all then
        if in_dock then
            set_hint(ctx, "Press E to cast off to the lighthouse")
        else
            set_hint(ctx, "Return to the dock and press E")
        end
        ui_set_text(ctx, entity_id(ctx, "HUD.Score"), "Lanterns 3/3  Cargo 0/2")
    else
        set_hint(ctx, "WASD to sail. Gather 3 lanterns, then dock and press E.")
    end
end
"""

LIGHTHOUSE_LUA = r"""-- LanternHarbor / Lighthouse：收集 2 盏灯，回码头按 E 点亮灯塔。
local SPEED = 2.6
local COLLECT_RADIUS = 1.0
local LANTERN_NAMES = { "Lantern.A", "Lantern.B" }
local PIER_MIN_X = 7.0
local PIER_MAX_X = 9.0
local PIER_MIN_Z = 1.85
local BOAT_Y = 0.35

local function dist2(ax, az, bx, bz)
    local dx = ax - bx
    local dz = az - bz
    return dx * dx + dz * dz
end

function start(ctx)
    local p = pos(ctx)
    state_set(ctx, "bx", p.x)
    state_set(ctx, "bz", p.z)
    state_set(ctx, "t", 0.0)
    state_set(ctx, "score", 0)
    state_set(ctx, "done", 0)
    state_set(ctx, "hint", "")
    for i = 1, 2 do
        state_set(ctx, "got" .. i, 0)
    end
    ui_set_text(ctx, entity_id(ctx, "HUD.Score"), "Lanterns 0/2  Beacon dark")
    log(ctx, "Lighthouse: arrived at the point")
end

local function set_hint(ctx, text)
    if state_get_or(ctx, "hint", "") ~= text then
        state_set(ctx, "hint", text)
        ui_set_text(ctx, entity_id(ctx, "HUD.Hint"), text)
    end
end

function fixed_update(ctx)
    local dt = delta(ctx)
    local t = state_get_or(ctx, "t", 0.0) + dt
    state_set(ctx, "t", t)

    local bx = state_get_or(ctx, "bx", 8.0)
    local bz = state_get_or(ctx, "bz", 2.0)
    local mx = axis(ctx, "MoveX")
    local my = axis(ctx, "MoveY")
    local len = math.sqrt(mx * mx + my * my)
    if len > 0.0001 then
        mx = mx / len
        my = my / len
        bx = bx + mx * SPEED * dt
        bz = bz - my * SPEED * dt
        if bx < 4.8 then bx = 4.8 end
        if bx > 10.8 then bx = 10.8 end
        if bz < -1.0 then bz = -1.0 end
        if bz > 2.1 then bz = 2.1 end
    end
    state_set(ctx, "bx", bx)
    state_set(ctx, "bz", bz)
    set_pos(ctx, bx, BOAT_Y, bz)

    local score = state_get_or(ctx, "score", 0)
    for i = 1, 2 do
        if state_get_or(ctx, "got" .. i, 0) == 0 then
            local lid = entity_id(ctx, LANTERN_NAMES[i])
            if lid ~= nil then
                local lp = entity_pos(ctx, lid)
                if lp ~= nil and dist2(bx, bz, lp.x, lp.z) <= COLLECT_RADIUS * COLLECT_RADIUS then
                    state_set(ctx, "got" .. i, 1)
                    score = score + 1
                    state_set(ctx, "score", score)
                    destroy(ctx, lid)
                    play_sound(ctx, "Resources/Audio/bell.wav", 0.8, 1.1)
                    log(ctx, string.format("Lighthouse: collected lantern %d/2", score))
                    ui_set_text(ctx, entity_id(ctx, "HUD.Score"),
                        string.format("Lanterns %d/2  Beacon dark", score))
                end
            end
        end
    end

    if state_get_or(ctx, "done", 0) == 1 then
        return
    end

    local in_pier = bx >= PIER_MIN_X and bx <= PIER_MAX_X and bz >= PIER_MIN_Z
    local all = score >= 2
    local pressed = action_pressed(ctx, "Interact")
    if all and in_pier and pressed then
        state_set(ctx, "done", 1)
        local shade = entity_id(ctx, "LampShade")
        if shade ~= nil then
            destroy(ctx, shade)
        end
        play_sound(ctx, "Resources/Audio/bell.wav", 0.9, 0.75)
        log(ctx, "Lighthouse: beacon lit! voyage complete")
        ui_set_text(ctx, entity_id(ctx, "HUD.Score"), "Lanterns 2/2  Beacon lit")
        set_hint(ctx, "Voyage complete. The harbor is safe tonight.")
        return
    end
    if pressed and in_pier and not all then
        log(ctx, string.format("Lighthouse: the beacon needs both lanterns (%d/2)", score))
    end
    if all then
        if in_pier then
            set_hint(ctx, "Press E to light the beacon")
        else
            set_hint(ctx, "Return to the pier and press E")
        end
    else
        set_hint(ctx, "WASD to sail. Gather 2 lanterns, then return to the pier and press E.")
    end
end
"""

BOB_LUA = r"""-- LanternHarbor / 浮标：绕出生点做确定性的正弦漂移（只动自身）。
local AMP_X = 1.2
local AMP_Y = 0.06
local RATE_X = 0.9
local RATE_Y = 1.7

function start(ctx)
    local p = pos(ctx)
    state_set(ctx, "x0", p.x)
    state_set(ctx, "y0", p.y)
    state_set(ctx, "z0", p.z)
    state_set(ctx, "t", 0.0)
end

function fixed_update(ctx)
    local t = state_get_or(ctx, "t", 0.0) + delta(ctx)
    state_set(ctx, "t", t)
    local x0 = state_get_or(ctx, "x0", 0.0)
    local y0 = state_get_or(ctx, "y0", 0.55)
    local z0 = state_get_or(ctx, "z0", 2.6)
    set_pos(ctx,
        x0 + math.sin(t * RATE_X) * AMP_X,
        y0 + math.sin(t * RATE_Y) * AMP_Y,
        z0)
end
"""


def script(key: str, name: str, body: str):
    write_text("Scripts/" + name, body)
    write_meta("Scripts/" + name, key, "Script")


# ---------------------------------------------------------------------------
# 项目内容
# ---------------------------------------------------------------------------

def make_assets():
    os.makedirs(os.path.join(PROJECT, "Resources", "Models"), exist_ok=True)
    os.makedirs(os.path.join(PROJECT, "Resources", "Audio"), exist_ok=True)
    os.makedirs(os.path.join(PROJECT, "Resources", "Materials"), exist_ok=True)
    os.makedirs(os.path.join(PROJECT, "Scenes"), exist_ok=True)
    os.makedirs(os.path.join(PROJECT, "Prefabs"), exist_ok=True)
    os.makedirs(os.path.join(PROJECT, "Scripts"), exist_ok=True)

    make_boat_glb(os.path.join(PROJECT, "Resources", "Models", "boat.glb"))
    write_meta("Resources/Models/boat.glb", "model:boat", "Model")
    make_lantern_glb(os.path.join(PROJECT, "Resources", "Models", "lantern.glb"))
    write_meta("Resources/Models/lantern.glb", "model:lantern", "Model")
    make_crate_glb(os.path.join(PROJECT, "Resources", "Models", "crate.glb"))
    write_meta("Resources/Models/crate.glb", "model:crate", "Model")

    make_bell(os.path.join(PROJECT, "Resources", "Audio", "bell.wav"))
    write_meta("Resources/Audio/bell.wav", "audio:bell", "Audio")
    make_tide(os.path.join(PROJECT, "Resources", "Audio", "tide.wav"))
    write_meta("Resources/Audio/tide.wav", "audio:tide", "Audio")

    materials = {
        "water": ((0.05, 0.22, 0.30, 1.0), 0.1, 0.18),
        "hull": ((0.11, 0.20, 0.42, 1.0), 0.2, 0.35),
        "sail": ((0.86, 0.82, 0.70, 1.0), 0.0, 0.80),
        "wood": ((0.38, 0.24, 0.13, 1.0), 0.0, 0.75),
        "crate": ((0.50, 0.34, 0.18, 1.0), 0.0, 0.70),
        "lantern": ((1.0, 0.72, 0.22, 1.0), 0.0, 0.30),
        "lamp": ((1.0, 0.86, 0.42, 1.0), 0.0, 0.25),
        "stone": ((0.45, 0.45, 0.48, 1.0), 0.0, 0.85),
        "buoy": ((0.82, 0.20, 0.14, 1.0), 0.0, 0.45),
    }
    for name, (color, metallic, rough) in materials.items():
        write_text(
            "Resources/Materials/%s.mat" % name,
            "(\n    base_color: (%s),\n    metallic: %s,\n    roughness: %s,\n)\n"
            % (", ".join(num(c) for c in color), num(metallic), num(rough)),
        )
        write_meta("Resources/Materials/%s.mat" % name, "mat:" + name, "Material")


def make_prefab():
    crate = g("model:crate")
    entries_root = (
        comp_mesh(crate, 2)
        + comp_material("mat:crate", 3)
        + comp_physics_static((0.4, 0.4, 0.4), 4)
    )
    entries_lid = comp_mesh("builtin://cube", 2) + comp_material("mat:hull", 3)
    ents = [
        entity(1, "Crate", pos=(0.0, 0.0, 0.0), entries=entries_root, next_id=5),
        entity(2, "CrateLid", parent=1, pos=(0.0, 0.44, 0.0), scale=(0.86, 0.12, 0.86),
               entries=entries_lid, next_id=4),
    ]
    body = (
        "(\n"
        "    format_version: 2,\n"
        "    name: \"Crate\",\n"
        "    entities: [\n"
        + "".join(ents)
        + "    ],\n"
        ")\n"
    )
    write_text("Prefabs/Crate.prefab.ron", body)
    write_meta("Prefabs/Crate.prefab.ron", "prefab:crate", "Prefab")


def prefab_instance(eid, name, parent, source_id, is_root, pos, scale=(1.0, 1.0, 1.0), entries=None, next_id=2):
    return entity(
        eid, name, parent=parent,
        prefab=("prefab:crate", source_id, is_root),
        pos=pos, scale=scale, entries=entries, next_id=next_id, prefab_identity=True,
    )


def crate_instance(root_id, lid_id, name, pos):
    root_entries = (
        comp_mesh(g("model:crate"), 2, source_cid=2)
        + comp_material("mat:crate", 3, source_cid=3)
        + comp_physics_static((0.4, 0.4, 0.4), 4, source_cid=4)
    )
    lid_entries = comp_mesh("builtin://cube", 2, source_cid=2) + comp_material("mat:hull", 3, source_cid=3)
    return [
        prefab_instance(root_id, name, None, 1, True, pos, entries=root_entries, next_id=5),
        prefab_instance(lid_id, "CrateLid", root_id, 2, False, (0.0, 0.44, 0.0),
                        scale=(0.86, 0.12, 0.86), entries=lid_entries, next_id=4),
    ]


def hud_entities(panel_id, title_text, score_text, hint_text, button_text):
    """HUD：Panel + Title + Score + Hint + Button（子实体用局部偏移，行为与 XGame HUD 同构）。"""
    gold = (0.95, 0.86, 0.62, 1.0)
    amber = (1.0, 0.84, 0.45, 1.0)
    soft = (0.80, 0.84, 0.90, 1.0)
    ents = [
        entity(panel_id, "HUD.Panel", pos=(0.0, 0.0, 0.0), next_id=3, entries=[
            comp_ui_panel(2, (0.0, 0.0), (0.0, 0.0), (24.0, 24.0), (444.0, 190.0),
                          (0.02, 0.035, 0.055, 0.86), (0.85, 0.65, 0.30, 0.9), 1.0, 10.0, 0.0),
        ]),
        entity(panel_id + 1, "HUD.Title", parent=panel_id, pos=(0.0, 0.0, 0.0), next_id=3, entries=[
            comp_ui_text(2, (0.0, 0.0), (0.0, 0.0), (16.0, 10.0), (404.0, 36.0), title_text, 20.0, gold, bold=True),
        ]),
        entity(panel_id + 2, "HUD.Score", parent=panel_id, pos=(0.0, 0.0, 0.0), next_id=3, entries=[
            comp_ui_text(2, (0.0, 0.0), (0.0, 0.0), (16.0, 42.0), (404.0, 68.0), score_text, 17.0, amber, bold=True),
        ]),
        entity(panel_id + 3, "HUD.Hint", parent=panel_id, pos=(0.0, 0.0, 0.0), next_id=3, entries=[
            comp_ui_text(2, (0.0, 0.0), (0.0, 0.0), (16.0, 72.0), (404.0, 102.0), hint_text, 14.0, soft, wrap=True),
        ]),
        entity(panel_id + 4, "HUD.Button", parent=panel_id, pos=(0.0, 0.0, 0.0), next_id=3, entries=[
            comp_ui_button(2, (16.0, 110.0), (250.0, 150.0), button_text, 15.0,
                           (0.0194, 0.107, 0.3916, 1.0), (0.117, 0.2961, 0.6724, 1.0), (0.8879, 0.9047, 0.9387, 1.0)),
        ]),
    ]
    return ents


def make_harbor_scene():
    eye = (0.0, 6.5, -10.5)
    target = (0.2, 0.7, 0.2)
    cam_rot = look_rotation(vsub(target, eye))
    ents = []
    ents.append(entity(1, "Camera", pos=eye, rot=cam_rot, next_id=3, entries=[comp_camera(2, 50.0, 0.1, 200.0)]))
    ents.append(entity(2, "Water", pos=(0.0, 0.0, 0.0), scale=(60.0, 1.0, 60.0), next_id=4, entries=[
        comp_mesh("builtin://plane", 2), comp_material("mat:water", 3),
    ]))
    ents.append(entity(3, "Dock", pos=(-5.6, 0.15, 2.7), scale=(3.4, 0.30, 1.4), next_id=5, entries=[
        comp_mesh("builtin://cube", 2), comp_material("mat:wood", 3), comp_physics_static((1.7, 0.15, 0.7), 4),
    ]))
    ents.append(entity(4, "DockPostA", pos=(-7.15, 0.55, 3.30), scale=(0.18, 1.1, 0.18), next_id=4, entries=[
        comp_mesh("builtin://cube", 2), comp_material("mat:wood", 3),
    ]))
    ents.append(entity(5, "DockPostB", pos=(-4.05, 0.55, 3.30), scale=(0.18, 1.1, 0.18), next_id=4, entries=[
        comp_mesh("builtin://cube", 2), comp_material("mat:wood", 3),
    ]))
    ents.append(entity(6, "Boat", pos=(-5.5, 0.35, 1.0), next_id=5, entries=[
        comp_mesh(g("model:boat"), 2), comp_material("mat:hull", 3), comp_lua("script:harbor", 4),
    ]))
    ents.append(entity(7, "BoatMast", parent=6, pos=(-0.35, 1.05, 0.0), scale=(0.07, 1.4, 0.07), next_id=4, entries=[
        comp_mesh("builtin://cube", 2), comp_material("mat:wood", 3),
    ]))
    ents.append(entity(8, "BoatSail", parent=6, pos=(0.10, 1.05, 0.0), scale=(0.90, 1.05, 0.06), next_id=4, entries=[
        comp_mesh("builtin://cube", 2), comp_material("mat:sail", 3),
    ]))
    for i, (x, z) in enumerate([(-3.0, 1.0), (-0.4, -1.4), (3.3, 0.4)], start=1):
        ents.append(entity(8 + i, "Lantern.%d" % i, pos=(x, 0.95, z), scale=(1.4, 1.4, 1.4), next_id=4, entries=[
            comp_mesh(g("model:lantern"), 2), comp_material("mat:lantern", 3),
        ]))
    ents.append(entity(12, "Buoy", pos=(-2.0, 0.55, 2.6), scale=(0.72, 0.72, 0.72), next_id=5, entries=[
        comp_mesh("builtin://sphere", 2), comp_material("mat:buoy", 3), comp_lua("script:bob", 4),
    ]))
    ents += crate_instance(13, 14, "Crate.A", (-6.6, 0.70, 2.75))
    ents += crate_instance(15, 16, "Crate.B", (-4.6, 0.70, 2.85))
    ents += hud_entities(17, "LANTERN HARBOR", "Lanterns 0/3  Cargo 0/2",
                         "WASD to sail. Gather 3 lanterns, then dock and press E.", "Cast Off")
    # 实体必须按 ID 升序落盘（引擎读盘按顺序占位）。
    ents.sort(key=lambda s: int(s.split("id: (")[1].split(")")[0]))
    lights = [{
        "name": "Sun", "kind": "Directional", "direction": (0.45, -1.0, 0.35),
        "color": (1.0, 0.94, 0.84), "intensity": 1.6, "casts_shadow": True,
    }]
    write_text("Scenes/harbor.ron", scene_doc("Lantern Harbor", ents, lights, (0.14, 0.16, 0.20)))


def make_lighthouse_scene():
    eye = (8.0, 6.0, -12.0)
    target = (8.0, 3.2, 0.0)
    cam_rot = look_rotation(vsub(target, eye))
    ents = []
    ents.append(entity(1, "Camera", pos=eye, rot=cam_rot, next_id=3, entries=[comp_camera(2, 50.0, 0.1, 200.0)]))
    ents.append(entity(2, "Water", pos=(0.0, 0.0, 0.0), scale=(60.0, 1.0, 60.0), next_id=4, entries=[
        comp_mesh("builtin://plane", 2), comp_material("mat:water", 3),
    ]))
    ents.append(entity(3, "Island", pos=(8.0, 0.15, 0.0), scale=(3.0, 0.30, 3.0), next_id=4, entries=[
        comp_mesh("builtin://cylinder", 2), comp_material("mat:stone", 3),
    ]))
    ents.append(entity(4, "Tower", pos=(8.0, 2.9, 0.0), scale=(2.2, 5.2, 2.2), next_id=4, entries=[
        comp_mesh("builtin://cylinder", 2), comp_material("mat:stone", 3),
    ]))
    ents.append(entity(5, "Gallery", pos=(8.0, 5.7, 0.0), scale=(3.0, 0.40, 3.0), next_id=4, entries=[
        comp_mesh("builtin://cylinder", 2), comp_material("mat:hull", 3),
    ]))
    ents.append(entity(6, "BeaconLamp", pos=(8.0, 6.55, 0.0), scale=(2.0, 2.0, 2.0), next_id=4, entries=[
        comp_mesh(g("model:lantern"), 2), comp_material("mat:lamp", 3),
    ]))
    ents.append(entity(7, "LampShade", pos=(8.0, 6.55, 0.0), scale=(2.1, 1.9, 2.1), next_id=4, entries=[
        comp_mesh("builtin://cylinder", 2), comp_material("mat:stone", 3),
    ]))
    ents.append(entity(8, "Roof", pos=(8.0, 7.70, 0.0), scale=(2.4, 0.70, 2.4), next_id=4, entries=[
        comp_mesh("builtin://cylinder", 2), comp_material("mat:hull", 3),
    ]))
    ents.append(entity(9, "Pier", pos=(8.0, 0.15, 3.2), scale=(2.6, 0.30, 1.2), next_id=5, entries=[
        comp_mesh("builtin://cube", 2), comp_material("mat:wood", 3), comp_physics_static((1.3, 0.15, 0.6), 4),
    ]))
    ents.append(entity(10, "Rock.A", pos=(4.6, 0.40, 0.2), scale=(1.2, 0.80, 1.0), next_id=4, entries=[
        comp_mesh("builtin://sphere", 2), comp_material("mat:stone", 3),
    ]))
    ents.append(entity(11, "Rock.B", pos=(12.2, 0.38, 0.9), scale=(1.0, 0.75, 0.9), next_id=4, entries=[
        comp_mesh("builtin://sphere", 2), comp_material("mat:stone", 3),
    ]))
    ents.append(entity(12, "Boat", pos=(8.0, 0.35, 2.0), next_id=5, entries=[
        comp_mesh(g("model:boat"), 2), comp_material("mat:hull", 3), comp_lua("script:lighthouse", 4),
    ]))
    ents.append(entity(13, "BoatMast", parent=12, pos=(-0.35, 1.05, 0.0), scale=(0.07, 1.4, 0.07), next_id=4, entries=[
        comp_mesh("builtin://cube", 2), comp_material("mat:wood", 3),
    ]))
    ents.append(entity(14, "BoatSail", parent=12, pos=(0.10, 1.05, 0.0), scale=(0.90, 1.05, 0.06), next_id=4, entries=[
        comp_mesh("builtin://cube", 2), comp_material("mat:sail", 3),
    ]))
    for i, (x, z) in enumerate([(5.4, 0.6), (10.6, 0.6)], start=1):
        ents.append(entity(14 + i, "Lantern.%s" % "AB"[i - 1], pos=(x, 0.95, z), scale=(1.4, 1.4, 1.4), next_id=4, entries=[
            comp_mesh(g("model:lantern"), 2), comp_material("mat:lantern", 3),
        ]))
    ents.append(entity(17, "Buoy", pos=(13.6, 0.55, 2.3), scale=(0.72, 0.72, 0.72), next_id=5, entries=[
        comp_mesh("builtin://sphere", 2), comp_material("mat:buoy", 3), comp_lua("script:bob", 4),
    ]))
    ents += hud_entities(18, "LIGHTHOUSE POINT", "Lanterns 0/2  Beacon dark",
                         "WASD to sail. Gather 2 lanterns, then return to the pier and press E.", "Light the Beacon")
    ents.sort(key=lambda s: int(s.split("id: (")[1].split(")")[0]))
    lights = [{
        "name": "Moon", "kind": "Directional", "direction": (-0.35, -1.0, 0.30),
        "color": (0.78, 0.84, 1.0), "intensity": 1.15, "casts_shadow": True,
    }]
    write_text("Scenes/lighthouse.ron", scene_doc("Lighthouse Point", ents, lights, (0.09, 0.10, 0.15)))


def make_project_files():
    write_text("project.ron", """(
    format_version: 1,
    name: "LanternHarbor",
    entry_scene: "Scenes/harbor.ron",
    window: (
        title: "Lantern Harbor - M6 independent project",
        width: 1280,
        height: 720,
        resizable: true,
        vsync: true,
    ),
    content: (
        scenes_dir: "Scenes",
        models_dir: "Resources",
        textures_dir: "Resources",
        audio_dir: "Resources",
        shaders_dir: "Shaders",
        prefabs_dir: "Prefabs",
        scripts_dir: "Scripts",
        search_paths: [],
    ),
    render: (
        exposure: 1.0,
        tone_map: Aces,
        sky: (
            enabled: true,
            intensity: 1.0,
            zenith: (0.10, 0.20, 0.42),
            horizon: (0.95, 0.62, 0.38),
            ground: (0.12, 0.13, 0.15),
            sun_size: 2.0,
            sun_intensity: 1.2,
        ),
    ),
    build: (
        version: "1.0.0",
        scenes: [
            "Scenes/harbor.ron",
            "Scenes/lighthouse.ron",
        ],
    ),
)
""")
    write_text("input.ron", """InputMap(
    actions: {
        "Interact": [Key(KeyE)],
    },
    axes: {
        "MoveX": (positive: [Key(KeyD)], negative: [Key(KeyA)]),
        "MoveY": (positive: [Key(KeyW)], negative: [Key(KeyS)]),
    },
)
""")


# ---------------------------------------------------------------------------
# 输入脚本（旧端 --input-script JSON 与 XGC --replay 文本同源）
# ---------------------------------------------------------------------------

# 每个场景的按键段（闭区间帧号；场景内 1 基）。同一帧的 up 写在 down 之前。
HARBOR_SEGMENTS = [
    ("KeyD", 1, 121),
    ("KeyW", 121, 181),
    ("KeyS", 181, 216),
    ("KeyD", 216, 301),
]
HARBOR_RETURN_SEGMENTS = [
    ("KeyS", 301, 338),
    ("KeyA", 338, 541),
    ("KeyE", 545, 546),
]
LIGHTHOUSE_SEGMENTS = [
    ("KeyA", 1, 61),
    ("KeyW", 61, 94),
    ("KeyD", 94, 214),
    ("KeyA", 214, 274),
    ("KeyS", 274, 308),
    ("KeyE", 330, 331),
]
VOYAGE_SHIFT = 545  # 第 545 帧末切换场景；灯塔第 1 帧 = 全局第 546 帧


def edges_from_segments(segments, shift=0):
    """返回 [(frame, key, pressed)]，同帧 up 先于 down。"""
    ev = []
    for key, start, end in segments:
        ev.append((start + shift, key, True))
        ev.append((end + shift, key, False))
    ev.sort(key=lambda e: (e[0], 0 if not e[2] else 1))
    return ev


def write_inputs():
    os.makedirs(INPUTS, exist_ok=True)
    harbor_ev = edges_from_segments(HARBOR_SEGMENTS)
    voyage_harbor_ev = edges_from_segments(HARBOR_SEGMENTS + HARBOR_RETURN_SEGMENTS)
    light_ev = edges_from_segments(LIGHTHOUSE_SEGMENTS)
    voyage_light_ev = edges_from_segments(LIGHTHOUSE_SEGMENTS, VOYAGE_SHIFT)
    voyage_ev = sorted(voyage_harbor_ev + voyage_light_ev, key=lambda e: (e[0], 0 if not e[2] else 1))

    # XGC --replay 文本（顺序即文件行序）。XGC 回放键名走 egui `Key::from_name`
    # （`D`/`W`/`A`/`S`/`E`/`Space`），旧端 --input-script 走 W3C `KeyCode`
    # （`KeyD`/…），两边只在文本/JSON 的键名写法上不同。
    def replay_text(frames, events):
        lines = ["# LanternHarbor replay input: <step> <key> down|up", "frames %d" % frames]
        for frame, key, pressed in events:
            key_name = key[3:] if key.startswith("Key") else key
            lines.append("%d %s %s" % (frame, key_name, "down" if pressed else "up"))
        return "\n".join(lines) + "\n"

    def legacy_json(events, frames):
        # 旧端校验：输入时间线帧号必须落在 1..=frames，超界会被拒绝；调用方只传
        # 帧内事件（300 帧时间线不含 301 的松键，与 XGC 300 帧输入同源一致）。
        return json.dumps(
            [{"frame": f, "key": k, "pressed": p} for f, k, p in events if 1 <= f <= frames],
            ensure_ascii=True,
        ) + "\n"

    # 300 帧对照：旧端校验拒绝 >frames 的事件，故 `D up@301` 被丢；为了旧/新两份
    # 300 帧时间线逐事件一致，XGC 侧 300 帧输入也只保留帧号 <=300 的事件（D 在第
    # 300 帧仍按住，与旧端语义相同）。另出 301 帧一对：把 301 的松键纳入时间线，
    # 验证「松键在 301 生效」不会改变船的位置（松键帧不产生位移），且旧/新仍一致。
    harbor_300 = [e for e in harbor_ev if e[0] <= 300]
    write_text_in(INPUTS, "harbor-300.input", replay_text(300, harbor_300))
    write_text_in(INPUTS, "harbor-301.input", replay_text(301, harbor_ev))
    write_text_in(INPUTS, "lighthouse-350.input", replay_text(350, light_ev))
    write_text_in(INPUTS, "voyage-895.input", replay_text(895, voyage_ev))
    write_text_in(INPUTS, "harbor-300.json", legacy_json(harbor_300, 300))
    write_text_in(INPUTS, "harbor-301.json", legacy_json(harbor_ev, 301))
    write_text_in(INPUTS, "lighthouse-350.json", legacy_json(light_ev, 350))


def write_text_in(root, rel, text):
    path = os.path.join(root, rel)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


def main():
    if os.path.isdir(PROJECT):
        shutil.rmtree(PROJECT)
    os.makedirs(PROJECT, exist_ok=True)
    make_assets()
    script("script:harbor", "harbor.lua", HARBOR_LUA)
    script("script:lighthouse", "lighthouse.lua", LIGHTHOUSE_LUA)
    script("script:bob", "bob.lua", BOB_LUA)
    make_prefab()
    make_harbor_scene()
    make_lighthouse_scene()
    make_project_files()
    write_inputs()
    print("generated:", PROJECT)
    print("inputs:", INPUTS)


if __name__ == "__main__":
    main()
