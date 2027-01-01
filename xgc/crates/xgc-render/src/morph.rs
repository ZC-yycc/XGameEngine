//! 形变目标（morph target）数据与 CPU 形变。
//!
//! CPU 负责按权重计算形变，顶点数不变时只重写法线和位置流。
//! 只有在权重确实产生位移时才把实体移出静态实例化组。
//! GPU 蒙皮管线不接收形变后的顶点，
//! 因此具有有效形变权重的实体先在 CPU 上做形变，再蒙皮。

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
/// 空实体权重表示沿用模型默认，
/// 非空时超出目标数的部分丢弃、缺少的目标按 0，越界与非有限值一律钳到 0..1。
pub(crate) fn effective_weights(mesh: &Mesh, item: &DrawItem) -> Option<Vec<f32>> {
    resolve_weights(mesh, weight_source(item))
}

pub(crate) fn weight_source(item: &DrawItem) -> Option<&[f32]> {
    let authored = (!item.morph_weights.is_empty()).then_some(item.morph_weights.as_slice());
    item.animated_morph.as_deref().or(authored)
}

pub(crate) fn deformation_key(entity: xgc_base::EntityId, model: &str) -> String {
    format!("deform:{}:{model}", entity.raw())
}

pub(crate) fn resolve_weights(mesh: &Mesh, source: Option<&[f32]>) -> Option<Vec<f32>> {
    let targets = mesh.morph.as_ref()?;
    let count = targets.positions.len();
    if count == 0 {
        return None;
    }
    let source = source.unwrap_or(&targets.defaults);
    let mut weights = Vec::with_capacity(count);
    for index in 0..count {
        weights.push(sanitize_weight(source.get(index).copied().unwrap_or(0.0)));
    }
    Some(weights)
}

impl Mesh {
    /// 预览单个模型的静止姿态或指定时刻的基础剪辑。与拾取共用先形变后蒙皮的顶点计算。
    /// 不采样场景控制器、叠加层和根运动。时间轴末端保留最后一帧，不绕回第一帧。
    pub fn preview_positions(
        &self,
        sample: Option<(&str, f32)>,
    ) -> Option<std::borrow::Cow<'_, [[f32; 3]]>> {
        let (pose, animated) = if let Some((name, time)) = sample {
            let set = self.animations.as_ref()?;
            let pose = self
                .skin
                .as_ref()
                .and_then(|skin| set.joint_pose(name, time, false, &skin.joint_nodes));
            let weights = set.morph_weights(name, time, false);
            if pose.is_none() && (self.morph.is_none() || weights.is_none()) {
                return None;
            }
            (pose, weights)
        } else {
            (None, None)
        };
        let weights = resolve_weights(self, animated.as_deref());
        Some(self.deformed_positions(weights.as_deref(), pose.as_deref()))
    }

    pub(crate) fn deformed_positions(
        &self,
        weights: Option<&[f32]>,
        pose: Option<&[[f32; 16]]>,
    ) -> std::borrow::Cow<'_, [[f32; 3]]> {
        if pose.is_none() && !has_displacement(weights) {
            std::borrow::Cow::Borrowed(&self.positions)
        } else {
            std::borrow::Cow::Owned(deform::<false>(self, weights, pose).0)
        }
    }
}

pub(crate) fn has_displacement(weights: Option<&[f32]>) -> bool {
    weights.is_some_and(|weights| weights.iter().any(|weight| *weight > 0.0))
}

/// 形变后的顶点位置与法线。缺少有效法线时由片元重建方向。
pub(crate) fn deform_geometry(
    mesh: &Mesh,
    weights: Option<&[f32]>,
    pose: Option<&[[f32; 16]]>,
) -> (Vec<[f32; 3]>, Option<Vec<[f32; 3]>>) {
    deform::<true>(mesh, weights, pose)
}

fn deform<const WITH_NORMALS: bool>(
    mesh: &Mesh,
    weights: Option<&[f32]>,
    pose: Option<&[[f32; 16]]>,
) -> (Vec<[f32; 3]>, Option<Vec<[f32; 3]>>) {
    let active = mesh
        .morph
        .as_ref()
        .zip(weights)
        .filter(|(_, weights)| has_displacement(Some(weights)));
    let with_normals = WITH_NORMALS
        && (active.is_some() || pose.is_some())
        && !mesh.normals.is_empty()
        && mesh.normals.len() == mesh.positions.len();
    #[cfg(test)]
    let mut timer = crate::gpu_mesh::trace::Timer::start();
    let mut positions = mesh.positions.clone();
    let mut normals = with_normals.then(|| mesh.normals.clone());
    if let Some((targets, weights)) = active {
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
            if let Some(normals) = &mut normals {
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
        #[cfg(test)]
        timer.mark(|r, t| r.evaluate += t);
        if let Some(normals) = normals.as_mut().filter(|_| !targets.normals.is_empty()) {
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
        #[cfg(test)]
        timer.mark(|r, t| r.normalize += t);
    }
    if let Some(pose) = pose {
        super::skinning::skin_in_place(mesh, &mut positions, normals.as_deref_mut(), pose);
    }
    (positions, normals)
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
    fn combined_skin_rotates_authored_normals_after_morph_without_translation() {
        use crate::{identity, translation, SkinData};

        let mut mesh = Mesh::new(vec![[1.0, 0.0, 0.0]; 4], vec![]);
        mesh.normals = vec![[1.0, 0.0, 0.0]; 4];
        mesh.morph = Some(MorphTargets {
            positions: vec![vec![[0.0, 2.0, 0.0]; 4]],
            normals: vec![vec![[-2.0, 2.0, 0.0]; 4]],
            ..Default::default()
        });
        mesh.skin = Some(SkinData {
            joints: vec![[0, 1, 3, 0]; 3],
            weights: vec![[0.5, 0.0, 0.5, 0.0], [0.25, 0.25, 0.0, 0.0], [0.0; 4]],
            joint_nodes: vec![0, 1],
            inverse_bind: vec![translation(-1.0, 0.0, 0.0), identity()],
        });
        // 左转 90°，再平移。第二个顶点等量混合两根骨骼，末两点无有效影响。
        let mut turn = translation(4.0, 3.0, 2.0);
        turn[..6].copy_from_slice(&[0.0, 1.0, 0.0, 0.0, -1.0, 0.0]);
        let pose = [turn, identity()];
        let (positions, normals) = deform_geometry(&mesh, Some(&[0.5]), Some(&pose));
        assert_eq!(
            positions,
            [
                [3.0, 3.0, 2.0],
                [2.0, 2.0, 1.0],
                [1.0, 1.0, 0.0],
                [1.0, 1.0, 0.0]
            ]
        );
        assert_eq!(
            positions,
            *mesh.deformed_positions(Some(&[0.5]), Some(&pose))
        );
        assert_eq!(
            normals.expect("混合形变丢失了逐顶点法线"),
            [
                [-1.0, 0.0, 0.0],
                [-0.5, 0.5, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 1.0, 0.0]
            ]
        );
        mesh.morph.as_mut().unwrap().normals.clear();
        for weights in [None, Some([0.5].as_slice())] {
            let (_, normals) = deform_geometry(&mesh, weights, Some(&pose));
            assert_eq!(normals.unwrap()[0], [0.0, 1.0, 0.0]);
        }
        mesh.normals.clear();
        assert!(deform_geometry(&mesh, Some(&[0.5]), Some(&pose))
            .1
            .is_none());
    }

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
