//! 形变目标（morph target）数据与 CPU 形变。
//!
//! 为什么放在 CPU：旧端的形变目标就是 CPU 加权后整批重写顶点缓冲，权重不变时
//! 零开销；这里沿用同一策略，顶点数不变时只写法线 / 位置流，且只有权重确实
//! 产生位移时才把实体从静态实例化组里拆出来。GPU 蒙皮管线不接收形变后的顶点，
//! 因此带有效形变权重的实体走 CPU 路径（形变后再蒙皮，顺序与旧端一致）。

use super::draw::DrawItem;
use super::mesh::Mesh;

/// 模型自带的形变目标：目标名、默认权重与逐顶点位移。
///
/// 位移按目标分组保存（与 GLB 顶点顺序一致），坐标已是模型局部空间；法线表为空
/// 表示模型没有导出任何形变法线（位置形变后继续使用原法线，而不是清零走
/// 屏幕空间导数）。
#[derive(Clone, Debug, PartialEq, Default)]
pub struct MorphTargets {
    pub names: Vec<String>,
    pub defaults: Vec<f32>,
    pub positions: Vec<Vec<[f32; 3]>>,
    pub normals: Vec<Vec<[f32; 3]>>,
}

impl MorphTargets {
    pub fn target_count(&self) -> usize {
        self.positions.len()
    }
}

pub(crate) fn sanitize_weight(weight: f32) -> f32 {
    if weight.is_finite() {
        weight.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// 按「动画 > 实体组件 > 模型默认」解析出与目标数等长的有效权重。
///
/// 空实体权重表示沿用模型默认（旧端 `morph_weights.is_empty()` 同语义）；
/// 非空时超出目标数的部分丢弃、缺少的目标按 0，越界与非有限值一律钳到 0..1。
pub(crate) fn effective_weights(mesh: &Mesh, item: &DrawItem) -> Option<Vec<f32>> {
    let targets = mesh.morph.as_ref()?;
    let count = targets.positions.len();
    if count == 0 {
        return None;
    }
    let source: &[f32] = if let Some(animated) = item.animated_morph.as_deref() {
        animated
    } else if !item.morph_weights.is_empty() {
        &item.morph_weights
    } else {
        &targets.defaults
    };
    let mut weights = Vec::with_capacity(count);
    for index in 0..count {
        weights.push(sanitize_weight(source.get(index).copied().unwrap_or(0.0)));
    }
    Some(weights)
}

pub(crate) fn has_displacement(weights: Option<&[f32]>) -> bool {
    weights.is_some_and(|weights| weights.iter().any(|weight| *weight > 0.0))
}

/// 形变后的顶点位置与法线。返回 `None` 法线表示调用方保持原有法线。
pub(crate) fn deform_geometry(
    mesh: &Mesh,
    weights: Option<&[f32]>,
    pose: Option<&[[f32; 16]]>,
) -> (Vec<[f32; 3]>, Option<Vec<[f32; 3]>>) {
    let active = weights.filter(|weights| weights.iter().any(|weight| *weight > 0.0));
    let Some(targets) = mesh.morph.as_ref().filter(|_| active.is_some()) else {
        let positions = match pose {
            Some(pose) => super::skinning::skin_positions(mesh, pose),
            None => mesh.positions.clone(),
        };
        return (positions, None);
    };
    let weights = active.unwrap_or(&[]);
    let mut positions = mesh.positions.clone();
    let mut normals = if targets.normals.is_empty() {
        Vec::new()
    } else {
        mesh.normals.clone()
    };
    for (target_index, weight) in weights.iter().enumerate() {
        let Some(weight) = Some(weight).filter(|weight| **weight > 0.0) else {
            continue;
        };
        let Some(target_positions) = targets.positions.get(target_index) else {
            continue;
        };
        let count = positions.len().min(target_positions.len());
        for vertex in 0..count {
            let delta = target_positions[vertex];
            for axis in 0..3 {
                positions[vertex][axis] += delta[axis] * weight;
            }
        }
        if !targets.normals.is_empty() {
            if let Some(target_normals) = targets.normals.get(target_index) {
                let count = normals.len().min(target_normals.len());
                for vertex in 0..count {
                    let delta = target_normals[vertex];
                    for axis in 0..3 {
                        normals[vertex][axis] += delta[axis] * weight;
                    }
                }
            }
        }
    }
    if !targets.normals.is_empty() {
        for (normal, base) in normals.iter_mut().zip(mesh.normals.iter()) {
            let length_squared =
                normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2];
            if length_squared.is_finite() && length_squared > 1e-12 {
                let inverse = length_squared.sqrt().recip();
                for component in normal.iter_mut() {
                    *component *= inverse;
                }
            } else {
                *normal = *base;
            }
        }
    }
    match pose {
        Some(pose) => {
            // 蒙皮后法线本应由逆绑定 / 关节旋转重算；XGC 的 CPU 蒙皮回退与旧端
            // `skin_positions` 只重算位置，这里继续清空法线让片元走几何导数。
            let positions = super::skinning::skin_positions_with_base(mesh, &positions, pose);
            (positions, None)
        }
        None => {
            let normals = if targets.normals.is_empty() {
                (!mesh.normals.is_empty()).then(|| mesh.normals.clone())
            } else {
                Some(normals)
            };
            (positions, normals)
        }
    }
}

/// 所有目标位移的保守局部包围盒（权重视为 0..1 任意取值）。
pub(crate) fn conservative_bounds(mesh: &Mesh) -> Option<([f32; 3], [f32; 3])> {
    let targets = mesh.morph.as_ref()?;
    if targets.positions.is_empty() || mesh.positions.is_empty() {
        return None;
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for (vertex, base) in mesh.positions.iter().enumerate() {
        let mut low = *base;
        let mut high = *base;
        for target in &targets.positions {
            let Some(delta) = target.get(vertex) else {
                continue;
            };
            for axis in 0..3 {
                if delta[axis] < 0.0 {
                    low[axis] += delta[axis];
                } else {
                    high[axis] += delta[axis];
                }
            }
        }
        for axis in 0..3 {
            min[axis] = min[axis].min(low[axis]);
            max[axis] = max[axis].max(high[axis]);
        }
    }
    (min[0] <= max[0] && min[1] <= max[1] && min[2] <= max[2]).then_some((min, max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgc_world::{GlobalTransform, Material, MeshRenderer, Morph, World};

    #[test]
    fn sanitize_weight_clamps_and_rejects_non_finite() {
        assert_eq!(sanitize_weight(f32::NAN), 0.0);
        assert_eq!(sanitize_weight(f32::INFINITY), 0.0);
        assert_eq!(sanitize_weight(-0.5), 0.0);
        assert_eq!(sanitize_weight(2.0), 1.0);
        assert_eq!(sanitize_weight(0.25), 0.25);
    }

    #[test]
    fn effective_weights_follow_animation_entity_model_priority() {
        let mut mesh = Mesh::new(vec![[0.0, 0.0, 0.0]], Vec::new());
        mesh.morph = Some(MorphTargets {
            names: vec!["a".into(), "b".into()],
            defaults: vec![0.25, 0.5],
            positions: vec![vec![[0.0; 3]], vec![[0.0; 3]]],
            normals: Vec::new(),
        });
        let mut world = World::new();
        world.spawn((
            GlobalTransform::default(),
            MeshRenderer {
                model: "m.glb".into(),
            },
            Material::default(),
            Morph {
                weights: vec![0.75],
            },
        ));
        let mut list = crate::build_draw_list(&world);
        let item = &mut list.items[0];
        assert_eq!(effective_weights(&mesh, item), Some(vec![0.75, 0.0]));
        // 空实体权重回落到模型默认，不会把默认表情清零。
        item.morph_weights.clear();
        assert_eq!(effective_weights(&mesh, item), Some(vec![0.25, 0.5]));
        // 剪辑权重覆盖实体权重；越界值与 NaN 按 0..1 过滤。
        item.morph_weights = vec![0.75];
        item.animated_morph = Some(vec![2.0, f32::NAN]);
        assert_eq!(effective_weights(&mesh, item), Some(vec![1.0, 0.0]));
    }

    #[test]
    fn deform_geometry_adds_targets_normalizes_normals_and_keeps_bounds() {
        let mut mesh = Mesh::new(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]], vec![]);
        mesh.normals = vec![[0.0, 0.0, 1.0], [0.0, 0.0, 1.0]];
        mesh.morph = Some(MorphTargets {
            names: vec!["shift".into()],
            defaults: vec![0.0],
            positions: vec![vec![[2.0, 0.0, 0.0], [0.0, 1.0, 0.0]]],
            normals: vec![vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]],
        });
        let (positions, normals) = deform_geometry(&mesh, Some(&[0.5]), None);
        assert!((positions[0][0] - 1.0).abs() < 1e-6);
        assert!((positions[1][1] - 0.5).abs() < 1e-6);
        let normals = normals.expect("有法线位移时应返回重算后的法线");
        let expected = 1.0_f32 / (5.0_f32).sqrt();
        assert!((normals[0][0] - expected).abs() < 1e-5);
        assert!((normals[0][2] - 2.0 * expected).abs() < 1e-5);

        // 零权重不产生位移，法线保持原样由调用方沿用。
        let (base, zero_normals) = deform_geometry(&mesh, Some(&[0.0]), None);
        assert_eq!(base, mesh.positions);
        assert!(zero_normals.is_none());

        let (min, max) = conservative_bounds(&mesh).expect("有目标时应有保守包围盒");
        assert_eq!(min, [-0.0, 0.0, 0.0]);
        assert!((max[0] - 2.0).abs() < 1e-6);
        assert!((max[1] - 1.0).abs() < 1e-6);
    }
}
