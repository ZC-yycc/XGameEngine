//! 内建网格：`Mesh` 保存首个图元的几何、PBR 基色因子、UV 与基色贴图。

use super::glb::AnimationSet;
use super::morph::MorphTargets;
use super::texture_data::TextureData;

#[cfg(test)]
mod tiles;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkinData {
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub joint_nodes: Vec<usize>,
    pub inverse_bind: Vec<[f32; 16]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// glTF `baseColorFactor`；逐实体颜色在提交 draw 时与它相乘。
    pub base_color_factor: [f32; 4],
    /// 模型材质的金属度；实体没有 `render.material` 时它就是有效值。
    ///
    /// glTF 规范缺省 1.0，内建图元与手工构造的网格取 0.0。
    pub metallic: f32,
    /// 模型材质的粗糙度；实体没有 `render.material` 时它就是有效值。
    ///
    /// glTF 规范缺省 1.0，内建图元取 0.45。
    pub roughness: f32,
    pub skin: Option<SkinData>,
    /// 每个顶点的 UV（`TEXCOORD_0`）；空 = 没有 UV，采样坐标为 (0,0)。
    pub uvs: Vec<[f32; 2]>,
    /// 每个顶点的法线（glTF `NORMAL`，模型空间、不保证归一）。
    ///
    /// glTF 模型没导 `NORMAL` 时，加载期按几何生成面积加权的顶点法线
    /// （`glb/normals.rs::face_normals`），
    /// 手工构造的网格可以省略法线，此时片元着色退回屏幕导数叉积。
    /// 两者在折角处观感不同。导数只看当前像素所在三角面（硬边），
    /// 插值顶点法线可保持共享边平滑。
    ///
    /// 非均匀缩放会把法线拉歪，必须用模型矩阵的逆转置变换法线。
    pub normals: Vec<[f32; 3]>,
    /// glTF 基色贴图，`None` 表示纯色。
    pub texture: Option<std::sync::Arc<TextureData>>,
    /// 模型自带的 glTF 动画（节点层级 + 剪辑）；`None` = 没有 animations。
    ///
    /// glTF 节点层级留在模型中，场景只需提供 `animation.animator`。
    /// 渲染侧按 `Animator.clip` 和 `Animator.time` 采样关节矩阵，
    /// 供蒙皮 palette 使用。
    pub animations: Option<AnimationSet>,
    /// glTF 形变目标；`None` = 模型没有 morph targets。
    pub morph: Option<MorphTargets>,
}

impl Mesh {
    pub(crate) fn has_vertex_normals(&self) -> bool {
        self.normals.len() == self.positions.len() && !self.normals.is_empty()
    }

    pub fn new(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> Self {
        Self {
            positions,
            indices,
            base_color_factor: [1.0; 4],
            // 内建图元和手工构造的网格默认使用非金属材质。
            metallic: 0.0,
            roughness: 0.45,
            skin: None,
            uvs: Vec::new(),
            normals: Vec::new(),
            texture: None,
            animations: None,
            morph: None,
        }
    }

    pub fn fullscreen_triangle() -> Self {
        Self::new(
            vec![[-1.0, -1.0, 0.0], [3.0, -1.0, 0.0], [-1.0, 3.0, 0.0]],
            Vec::new(),
        )
    }

    pub fn quad() -> Self {
        // 保留双面平面原有的导数法线，UV 的原点在左上角。
        Self::textured(
            vec![
                [-0.5, -0.5, 0.0],
                [0.5, -0.5, 0.0],
                [0.5, 0.5, 0.0],
                [-0.5, 0.5, 0.0],
            ],
            vec![0, 1, 2, 0, 2, 3],
            Vec::new(),
            vec![[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
        )
    }

    /// 模型材质因子与实体材质都是乘法因子，顺序不改变结果。
    pub fn tint(&self, entity_color: [f32; 4]) -> [f32; 4] {
        std::array::from_fn(|index| self.base_color_factor[index] * entity_color[index])
    }

    /// 内建图元的位置 / 法线 / UV 三流一次构造。
    ///
    /// 内建图元只需提供几何属性。颜色由实体或材质给出，
    /// 蒙皮数据只属于 glTF 模型。
    fn textured(
        positions: Vec<[f32; 3]>,
        indices: Vec<u32>,
        normals: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
    ) -> Self {
        Self {
            normals,
            uvs,
            ..Self::new(positions, indices)
        }
    }

    /// 单位立方体每面 4 个角，共享面法线，带独立 UV。
    ///
    /// 使用 24 个顶点。法线和 UV 在棱角上不连续，必须按面重复角点
    /// 才能同时得到硬边法线与正确的 UV；片元着色优先用顶点法线，棱角才不糊。
    pub fn cube() -> Self {
        const HALF: f32 = 0.5;
        // 各面按 (面法线, 面内 u 轴, 面内 v 轴) 定义局部基。
        const FACES: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
            ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
            ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ];
        // 四角按 (u 方向, v 方向, UV) 定义。
        const CORNERS: [([f32; 2], [f32; 2]); 4] = [
            ([-1.0, -1.0], [0.0, 0.0]),
            ([1.0, -1.0], [1.0, 0.0]),
            ([1.0, 1.0], [1.0, 1.0]),
            ([-1.0, 1.0], [0.0, 1.0]),
        ];
        let mut positions = Vec::with_capacity(24);
        let mut normals = Vec::with_capacity(24);
        let mut uvs = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);
        for (normal, axis_u, axis_v) in FACES {
            let base = positions.len() as u32;
            for (corner, uv) in CORNERS {
                positions.push([
                    normal[0] * HALF + axis_u[0] * HALF * corner[0] + axis_v[0] * HALF * corner[1],
                    normal[1] * HALF + axis_u[1] * HALF * corner[0] + axis_v[1] * HALF * corner[1],
                    normal[2] * HALF + axis_u[2] * HALF * corner[0] + axis_v[2] * HALF * corner[1],
                ]);
                normals.push(normal);
                uvs.push(uv);
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        Self::textured(positions, indices, normals, uvs)
    }

    /// 单位平面使用 +Y 法线，UV 铺满四角。
    pub fn plane() -> Self {
        const HALF: f32 = 0.5;
        let positions = vec![
            [-HALF, 0.0, HALF],
            [HALF, 0.0, HALF],
            [HALF, 0.0, -HALF],
            [-HALF, 0.0, -HALF],
        ];
        let normals = vec![[0.0, 1.0, 0.0]; 4];
        let uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        Self::textured(positions, vec![0, 1, 2, 0, 2, 3], normals, uvs)
    }

    /// 半径 0.5 的球体按 24 圈 × 32 段生成，
    /// 顶点法线就是归一化位置（平滑着色），UV 按经纬度铺满 0..1。
    ///
    /// 环数和段数决定轮廓与高光形状，减少环数会出现分面感。
    pub fn sphere() -> Self {
        const RADIUS: f32 = 0.5;
        const RINGS: usize = 24;
        const SECTORS: usize = 32;
        let stride = SECTORS + 1;
        let mut positions = Vec::with_capacity((RINGS + 1) * stride);
        let mut normals = Vec::with_capacity((RINGS + 1) * stride);
        let mut uvs = Vec::with_capacity((RINGS + 1) * stride);
        for ring in 0..=RINGS {
            let phi = std::f32::consts::PI * ring as f32 / RINGS as f32;
            for sector in 0..=SECTORS {
                let theta = std::f32::consts::TAU * sector as f32 / SECTORS as f32;
                let normal = [phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin()];
                positions.push([normal[0] * RADIUS, normal[1] * RADIUS, normal[2] * RADIUS]);
                normals.push(normal);
                uvs.push([sector as f32 / SECTORS as f32, ring as f32 / RINGS as f32]);
            }
        }
        let mut indices = Vec::with_capacity((2 * RINGS - 1) * SECTORS * 3);
        // 4×4 格共享至多 25 个顶点。保留经线接缝和每段独立的极点 UV。
        const TILE: usize = 4;
        const { assert!(RINGS % TILE == 0 && SECTORS % TILE == 0) };
        for top in (0..RINGS).step_by(TILE) {
            for left in (0..SECTORS).step_by(TILE) {
                for ring in top..top + TILE {
                    for sector in left..left + TILE {
                        let a = (ring * stride + sector) as u32;
                        let b = a + stride as u32;
                        // 北极的 a 和 a+1 位置完全重合。南极的 sin(π) 有舍入差，保留原面。
                        if ring != 0 {
                            indices.extend_from_slice(&[a, a + 1, b]);
                        }
                        indices.extend_from_slice(&[a + 1, b + 1, b]);
                    }
                }
            }
        }
        Self::textured(positions, indices, normals, uvs)
    }

    /// 半径 0.5、高 1.0 的圆柱由 32 段侧面（径向
    /// 平滑法线）+ 顶 / 底两个三角扇盖（平面 ±Y 法线），全部带 UV。
    pub fn cylinder() -> Self {
        const RADIUS: f32 = 0.5;
        const HEIGHT: f32 = 1.0;
        const SEGMENTS: usize = 32;
        let half_h = HEIGHT * 0.5;
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();
        let mut indices = Vec::new();
        for segment in 0..=SEGMENTS {
            let theta = std::f32::consts::TAU * segment as f32 / SEGMENTS as f32;
            let normal = [theta.cos(), 0.0, theta.sin()];
            let u = segment as f32 / SEGMENTS as f32;
            positions.push([normal[0] * RADIUS, half_h, normal[2] * RADIUS]);
            normals.push(normal);
            uvs.push([u, 0.0]);
            positions.push([normal[0] * RADIUS, -half_h, normal[2] * RADIUS]);
            normals.push(normal);
            uvs.push([u, 1.0]);
        }
        for segment in 0..SEGMENTS {
            let top0 = (segment * 2) as u32;
            let bot0 = top0 + 1;
            let top1 = top0 + 2;
            let bot1 = top0 + 3;
            indices.extend_from_slice(&[top0, top1, bot0, top1, bot1, bot0]);
        }
        let top_center = positions.len() as u32;
        positions.push([0.0, half_h, 0.0]);
        normals.push([0.0, 1.0, 0.0]);
        uvs.push([0.5, 0.5]);
        for segment in 0..=SEGMENTS {
            let theta = std::f32::consts::TAU * segment as f32 / SEGMENTS as f32;
            positions.push([theta.cos() * RADIUS, half_h, theta.sin() * RADIUS]);
            normals.push([0.0, 1.0, 0.0]);
            uvs.push([theta.cos() * 0.5 + 0.5, theta.sin() * 0.5 + 0.5]);
        }
        for segment in 0..SEGMENTS {
            let a = top_center + 1 + segment as u32;
            let b = a + 1;
            indices.extend_from_slice(&[top_center, b, a]);
        }
        let bottom_center = positions.len() as u32;
        positions.push([0.0, -half_h, 0.0]);
        normals.push([0.0, -1.0, 0.0]);
        uvs.push([0.5, 0.5]);
        for segment in 0..=SEGMENTS {
            let theta = std::f32::consts::TAU * segment as f32 / SEGMENTS as f32;
            positions.push([theta.cos() * RADIUS, -half_h, theta.sin() * RADIUS]);
            normals.push([0.0, -1.0, 0.0]);
            uvs.push([theta.cos() * 0.5 + 0.5, 1.0 - (theta.sin() * 0.5 + 0.5)]);
        }
        for segment in 0..SEGMENTS {
            let a = bottom_center + 1 + segment as u32;
            let b = a + 1;
            indices.extend_from_slice(&[bottom_center, a, b]);
        }
        Self::textured(positions, indices, normals, uvs)
    }
}

type Primitive = (&'static str, fn() -> Mesh);
const BUILTINS: &[Primitive] = &[
    ("builtin://quad", Mesh::quad),
    ("builtin://triangle", || {
        Mesh::new(
            vec![[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.0, 0.5, 0.0]],
            vec![0, 1, 2],
        )
    }),
    ("builtin://cube", Mesh::cube),
    ("builtin://sphere", Mesh::sphere),
    ("builtin://capsule", Mesh::sphere),
    ("builtin://plane", Mesh::plane),
    ("builtin://cylinder", Mesh::cylinder),
];

/// 编辑器按渲染器的实际注册表列出内建图元，不必为列表生成几何。
pub fn builtin_models() -> impl Iterator<Item = &'static str> {
    BUILTINS.iter().map(|(name, _)| *name)
}

/// 已知 builtin 名称返回占位网格；未知模型返回 None，由调用方决定跳过或兜底。
pub fn builtin_mesh(model: &str) -> Option<Mesh> {
    BUILTINS
        .iter()
        .find(|(name, _)| *name == model)
        .map(|(_, make)| make())
}
