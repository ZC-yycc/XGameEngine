//! 按驻留网格归纳蒙皮判据。投影和颜色共用，实体自身的姿态不进网格缓存。
use super::{GpuSkinMeshCache, Mesh, MAX_JOINTS};

impl GpuSkinMeshCache {
    /// 只缓存模型的最低关节数。每个实体仍须单独检查姿态长度、形变权重和设备上限。
    pub(crate) fn supports(&mut self, key: &str, mesh: &Mesh, pose: &[[f32; 16]]) -> bool {
        if pose.is_empty() || pose.len() > MAX_JOINTS {
            return false;
        }
        let required = match self.requirements.get(key) {
            Some(&n) => n,
            None => {
                let n = required_joints(mesh);
                self.requirements.insert(key.to_owned(), n);
                n
            }
        };
        required.is_some_and(|n| pose.len() >= n)
    }
}

/// 网格不变时，只有姿态长度随实体和帧变化。非正权重不读关节，全零时仍要求非空姿态。
fn required_joints(mesh: &Mesh) -> Option<usize> {
    let skin = mesh.skin.as_ref()?;
    if mesh.positions.is_empty()
        || skin.joints.len() != mesh.positions.len()
        || skin.weights.len() != mesh.positions.len()
        || skin.inverse_bind.is_empty()
    {
        return None;
    }
    let mut required = 1;
    for (joints, weights) in skin.joints.iter().zip(&skin.weights) {
        for (&joint, &weight) in joints.iter().zip(weights) {
            if !weight.is_finite() {
                return None;
            }
            if weight > 0.0 {
                required = required.max(usize::from(joint) + 1);
            }
        }
    }
    (required <= skin.inverse_bind.len().min(MAX_JOINTS)).then_some(required)
}
