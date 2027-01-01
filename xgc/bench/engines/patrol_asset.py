"""为实窗专项生成两套带服装、关节、动作和形变的原生 glTF 二进制模型。"""
import json
import math
import struct
import zlib
from math import cos, pi, sin


def chunk(name, data):
    return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))


def fabric(colors):
    # 每条色带在 16 个纹素中部采样。缝线与面料的明暗由纵向坐标索引。
    data = bytearray()
    for y in range(32):
        data.append(0)
        for color in colors:
            value = 0.78 if y in (2, 28) else 1 if y % 2 else 0.965
            data.extend(bytes(round(c * value) for c in color) * 16)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 128, 32, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(data), 9)) + chunk(b"IEND", b""))


class Suit:
    def __init__(self, heavy):
        self.heavy = heavy
        self.points, self.normals, self.uvs, self.triangles = [], [], [], []
        self.joints, self.weights, self.delta = [], [], []
        self.nodes, self.bind, self.rig = [], [], {}
        self.norm_delta = []
        self.payload, self.views, self.accessors = bytearray(), [], []

    def bone(self, name, origin, parent=None):
        slot = len(self.nodes)
        self.rig[name] = slot
        self.bind.append(origin)
        target = list(origin)
        if parent:
            owner = self.rig[parent]
            self.nodes[owner].setdefault("children", []).append(slot)
            target = [a-b for a, b in zip(target, self.bind[owner], strict=True)]
        self.nodes.append(dict(name=name, translation=target))

    def shell(self, joint, color, x, y, z, width, height, depth, *, edge=1, cloth=False,
              rings=6, sides=12, parent=None, tilt=0):
        """椭圆截面沿衣物高度扫掠。两端收束，法线取局部曲面的切向量叉积。"""
        first = len(self.points)
        for r in range(rings + 1):
            v = r / rings
            phi = (v-0.5) * (pi-0.002)
            h = sin(phi)
            radius = cos(phi)**edge
            slope = edge * sin(phi) * cos(phi)**(edge-2)
            w = min(0.5, max(0., (v-0.72)*1.8)) if parent else 0.
            for c in range(sides):
                angle = c * 2 * pi / sides
                a, b = sin(angle), cos(angle)
                point = [x + a*width*radius + tilt*h, y + h*height, z + b*depth*radius]
                self.points.append(point)
                normal = (a/width, (slope-tilt*a/width)/height, b/depth)
                length = math.hypot(*normal)
                self.normals.append([t/length for t in normal])
                self.uvs.append(((color+0.5)/8, 0.02+0.96*v))
                self.joints.append((self.rig[joint], self.rig[parent or joint], 0, 0))
                self.weights.append((1-w, w, 0., 0.))
                self.delta.append([a*0.017*radius, 0., b*0.035*radius] if cloth else [0., 0., 0.])
                shape = (a/(width+0.017), slope/height, b/(depth+0.035))
                self.norm_delta.append([p/math.hypot(*shape)-q/length for p, q in zip(shape, normal, strict=True)]
                                       if cloth else [0., 0., 0.])
                if r:
                    i = first + (r-1)*sides + c
                    j = first + (r-1)*sides + (c+1) % sides
                    self.triangles.extend([i, j, i+sides, j, j+sides, i+sides])

        top = first + rings*sides
        for k in range(1, sides-1):
            self.triangles.extend([first, first+k+1, first+k, top, top+k, top+k+1])

    def assemble(self):
        self.bone("belt", [0, 0.94, 0])
        self.bone("chest", [0, 1.13, 0], "belt")
        self.bone("head", [0, 1.55, 0], "chest")
        part = self.shell
        size = 1.10 if self.heavy else 1
        part("belt", 1, 0, 0.95, 0, 0.207, 0.154, 0.143, edge=0.64)
        part("chest", 0, 0, 1.265, 0, 0.233*size, 0.28, 0.16, cloth=True, edge=0.6, sides=20)
        part("chest", 2, 0, 1.32, 0.038, 0.224*size, 0.18, 0.148, edge=0.45, cloth=True)
        part("belt", 3, 0, 1.047, 0, 0.236, 0.047, 0.175, edge=0.26)
        part("belt", 4, 0, 1.048, 0.168, 0.055, 0.037, 0.014, edge=0.35)
        part("chest", 1, 0, 1.545, 0, 0.14, 0.076, 0.139, edge=0.56)
        part("head", 0, 0, 1.713, 0.0, 0.163, 0.195, 0.165, sides=20, rings=10)
        part("head", 3, 0, 1.72, 0.072, 0.16, 0.119, 0.126, sides=20)
        part("head", 5, 0, 1.72, 0.09, 0.151, 0.095, 0.121, sides=20)
        part("head", 4, 0, 1.79, 0.132, 0.155, 0.018, 0.066)
        part("head", 6, 0, 1.606, 0.116, 0.092, 0.048, 0.071, edge=0.6)
        if self.heavy:
            part("chest", 3, 0, 1.354, -0.18, 0.24, 0.278, 0.129, edge=0.35)
            part("head", 7, 0, 1.895, 0, 0.079, 0.037, 0.077)
        for sign, side in [(-1, "L"), (1, "R")]:
            def limb(name, origin, parent):
                self.bone(side+name, [origin[0]*sign, *origin[1:]], parent)
                return side+name

            arm = limb("arm", [0.265, 1.412, 0], "chest")
            forearm = limb("elbow", [0.34, 1.112, 0], arm)
            hand = limb("hand", [0.36, 0.837, 0.04], forearm)
            leg = limb("leg", [0.118, 0.931, 0], "belt")
            shin = limb("knee", [0.145, 0.526, 0.015], leg)
            foot = limb("boot", [0.158, 0.122, 0], shin)
            part("head", 6, 0.153*sign, 1.714, 0, 0.038, 0.075, 0.067)
            part("chest", 4, 0.098*sign, 1.351, 0.172, 0.061, 0.017, 0.026, cloth=True)
            part("chest", 3, 0.109*sign, 1.217, 0.156, 0.078, 0.054, 0.031, edge=0.36, cloth=True)
            part(arm, 0, 0.301*sign, 1.272, 0, 0.092, 0.214, 0.1, tilt=-0.046*sign, parent="chest")
            part(arm, 2, 0.29*sign, 1.406, 0, 0.132*size, 0.115, 0.133, edge=0.59)
            part(arm, 4, 0.316*sign, 1.278, 0, 0.105, 0.025, 0.106, edge=0.3)
            part(forearm, 1, 0.35*sign, 0.997, 0.02, 0.083, 0.178, 0.091, parent=arm)
            part(forearm, 6, 0.36*sign, 0.907, 0.042, 0.089, 0.058, 0.096, edge=0.43)
            part(hand, 3, 0.36*sign, 0.788, 0.049, 0.074, 0.103, 0.086)
            part(leg, 1, 0.134*sign, 0.742, 0., 0.114, 0.247, 0.132, tilt=-0.019*sign, parent="belt")
            part(leg, 0, 0.167*sign, 0.75, 0., 0.098, 0.109, 0.149, edge=0.49)
            part(shin, 6, 0.145*sign, 0.509, 0.078, 0.102, 0.103, 0.093, parent=leg)
            part(shin, 1, 0.151*sign, 0.324, 0, 0.102, 0.229, 0.114, parent=leg)
            part(shin, 4, 0.156*sign, 0.252, 0, 0.105, 0.022, 0.113, edge=0.4)
            part(foot, 3, 0.158*sign, 0.128, 0.053, 0.118, 0.103, 0.192, edge=0.54)
            part(foot, 6, 0.158*sign, 0.043, 0.067, 0.125, 0.043, 0.207, edge=0.4)
            if self.heavy:
                part("chest", 7, 0.19*sign, 1.373, -0.235, 0.083, 0.267, 0.091, edge=0.28)

    def view(self, data):
        self.payload.extend(bytes(-len(self.payload) % 4))
        self.views.append(dict(buffer=0, byteOffset=len(self.payload), byteLength=len(data)))
        self.payload.extend(data)
        return len(self.views)-1

    def stream(self, rows, kind="VEC3", integer=False, bounds=False):
        fmt = struct.Struct("<"+str(len(rows[0]))+("H" if integer else "f"))
        data = b"".join(fmt.pack(*row) for row in rows)
        accessor = dict(bufferView=self.view(data), componentType=5123 if integer else 5126,
                        count=len(rows), type=kind)
        if bounds:
            # 对输出的单精度值取边界，避免解码器看到精度不同的范围。
            cols = list(zip(*fmt.iter_unpack(data), strict=True))
            accessor.update(min=list(map(min, cols)), max=list(map(max, cols)))
        self.accessors.append(accessor)
        return len(self.accessors)-1

    def action(self, signal):
        frames = 24
        times = self.stream([(i / 12,) for i in range(frames+1)], "SCALAR", bounds=True)
        samplers, channels = [], []
        for key, axis, base, gain, phase in [
            ("chest", 1, 0., 0.13, 0.), ("head", 1, 0., 0.43, 0.7),
            ("Larm", 0, -0.12, 0.12, 0.2), ("Lelbow", 0, -0.43, 0.18, -0.9),
            ("Rarm", 0, -0.11, 0.11, pi), ("Relbow", 0, -0.39, 0.12, 2.),
            ("Rhand", 2, 0., 0.17, 1.4),
        ]:
            if signal and key == "Rarm":
                base, gain = -0.68, 0.46
            if signal and key == "Relbow":
                base, gain = -1.38, 0.62
            samples = []
            for i in range(frames+1):
                theta = 0.5*(base + gain*sin(phase + (i % frames)*2*pi/frames))
                q = [0., 0., 0., cos(theta)]
                q[axis] = sin(theta)
                samples.append(q)
            channels.append(dict(sampler=len(samplers), target=dict(node=self.rig[key], path="rotation")))
            samplers.append(dict(input=times, output=self.stream(samples, "VEC4"), interpolation="LINEAR"))
        return dict(name="Signal" if signal else "Watch", samplers=samplers, channels=channels)

    def write(self, path, neutral=False):
        self.assemble()
        if neutral:
            # 动作、骨骼和非零权重不变，隔离 CPU 与 GPU 使用不同法线引起的着色差异。
            self.delta = [[0., 0., 0.] for _ in self.delta]
            self.norm_delta = [[0., 0., 0.] for _ in self.norm_delta]
        colors = [(231, 111, 43), (58, 76, 88), (216, 230, 221), (35, 46, 55),
                  (255, 213, 87), (33, 96, 121), (85, 103, 114), (244, 169, 51)]
        if self.heavy:
            colors[0], colors[2], colors[5] = (35, 132, 154), (108, 174, 178), (225, 118, 37)
        image = self.view(fabric(colors))
        attrs = dict(POSITION=self.stream(self.points, bounds=True), TEXCOORD_0=self.stream(self.uvs, "VEC2"),
                     NORMAL=self.stream(self.normals), JOINTS_0=self.stream(self.joints, "VEC4", True),
                     WEIGHTS_0=self.stream(self.weights, "VEC4"))
        ib = [[1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, -a, -b, -c, 1] for a, b, c in self.bind]
        skin = dict(joints=list(range(len(ib))), inverseBindMatrices=self.stream(ib, "MAT4"), skeleton=0)
        indices = self.stream([(x,) for x in self.triangles], "SCALAR", True)
        targets = [dict(POSITION=self.stream(self.delta, bounds=True), NORMAL=self.stream(self.norm_delta))]
        primitive = dict(attributes=attrs, indices=indices, material=0, targets=targets)
        self.nodes.append(dict(mesh=0, skin=0, name="Patrol"))
        motion = [self.action(signal) for signal in [False, True]]
        pbr = dict(baseColorTexture=dict(index=0), metallicFactor=0.23 if self.heavy else 0.08,
                   roughnessFactor=0.54 if self.heavy else 0.72)
        gltf = dict(asset=dict(version="2.0"), scene=0, scenes=[dict(nodes=[0, len(ib)])], nodes=self.nodes,
                    skins=[skin], meshes=[dict(primitives=[primitive], weights=[0.], extras=dict(targetNames=["Coat"]))],
                    materials=[dict(pbrMetallicRoughness=pbr)], textures=[dict(source=0)],
                    images=[dict(bufferView=image, mimeType="image/png")], animations=motion,
                    buffers=[dict(byteLength=len(self.payload))], bufferViews=self.views, accessors=self.accessors)
        header = json.dumps(gltf, separators=(",", ":"), allow_nan=False).encode()
        header += b" " * (-len(header) % 4)
        self.payload.extend(bytes(-len(self.payload) % 4))
        packed = (struct.pack("<4sIIII", b"glTF", 2, 28+len(header)+len(self.payload), len(header), 0x4e4f534a)
                  + header + struct.pack("<II", len(self.payload), 0x004e4942) + self.payload)
        path.write_bytes(packed)
        return [len(self.points), len(self.triangles)//3, len(ib)]
