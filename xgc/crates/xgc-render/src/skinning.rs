//! CPU 蒙皮：`pose[joint] * inverse_bind[joint]` 加权变换顶点。

use super::mesh::Mesh;

/// 没有蒙皮 / 逆绑定 / 姿态时返回原顶点副本。
pub fn skin_positions(mesh: &Mesh, pose: &[[f32; 16]]) -> Vec<[f32; 3]> {
    skin_positions_with_base(mesh, &mesh.positions, pose)
}

/// 以给定基础位置做 CPU 蒙皮（形变目标先于蒙皮应用）。
pub fn skin_positions_with_base(
    mesh: &Mesh,
    base_positions: &[[f32; 3]],
    pose: &[[f32; 16]],
) -> Vec<[f32; 3]> {
    let mut positions = base_positions.to_vec();
    skin_in_place(mesh, &mut positions, None, pose);
    positions
}

/// 与 GPU 共用关节矩阵和权重规则，位置、法线在同一组有效影响上累加。
/// 直接覆盖当前姿态的副本，不给拾取、包围盒等只读位置的使用方生成法线。
pub(crate) fn skin_in_place(
    mesh: &Mesh,
    positions: &mut [[f32; 3]],
    mut normals: Option<&mut [[f32; 3]]>,
    pose: &[[f32; 16]],
) {
    let Some(skin) = &mesh.skin else { return };
    if skin.inverse_bind.is_empty() || pose.is_empty() || positions.is_empty() {
        return;
    }
    // CPU 也处理超过 GPU 调色板容量的骨架。关节下标是 u16。
    let palette: Vec<_> = pose
        .iter()
        .zip(&skin.inverse_bind)
        .take(usize::from(u16::MAX) + 1)
        .map(|(&joint, &inverse)| super::camera::mul(joint, inverse))
        .collect();
    for (index, ((position, joints), weights)) in positions
        .iter_mut()
        .zip(&skin.joints)
        .zip(&skin.weights)
        .enumerate()
    {
        let normal = normals
            .as_deref_mut()
            .and_then(|values| values.get_mut(index));
        let mut out = [0.0_f32; 3];
        let mut direction = [0.0_f32; 3];
        let mut total = 0.0_f32;
        for slot in 0..4 {
            let weight = weights[slot];
            if weight <= 0.0 {
                continue;
            }
            let Some(matrix) = palette.get(joints[slot] as usize) else {
                continue;
            };
            let point = transform_direction(matrix, *position);
            for axis in 0..3 {
                out[axis] += (point[axis] + matrix[12 + axis]) * weight;
            }
            if let Some(n) = normal.as_deref() {
                let v = transform_direction(matrix, *n);
                for axis in 0..3 {
                    direction[axis] += v[axis] * weight;
                }
            }
            total += weight;
        }
        if total > 0.0 {
            *position = out.map(|v| v / total);
            if let Some(n) = normal {
                // 与 skin_deformed_normal 一致，混合后的单位化留给片元。
                *n = direction.map(|v| v / total);
            }
        }
    }
}

fn transform_direction(matrix: &[f32; 16], v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| matrix[i] * v[0] + matrix[4 + i] * v[1] + matrix[8 + i] * v[2])
}

/// 单位矩阵，测试 / 默认姿态共用。
pub fn identity() -> [f32; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

/// 平移矩阵（列主序）。
pub fn translation(x: f32, y: f32, z: f32) -> [f32; 16] {
    let mut matrix = identity();
    matrix[12] = x;
    matrix[13] = y;
    matrix[14] = z;
    matrix
}
