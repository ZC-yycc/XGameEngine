use glam::Quat;
use xgc_base::EntityId;
use xgc_world::GlobalTransform;

use super::ScriptView;
use crate::pose::{collect_parents, local_point, world_point};

impl ScriptView {
    pub(crate) fn world_position(&mut self, id: u64) -> Option<[f32; 3]> {
        let row = self.entity(id)?;
        let Some(local) = row.position else {
            return Some([0.0; 3]);
        };
        let Some(parent) = row.parent else {
            return Some(local);
        };
        Some(world_point(local, self.parents(parent)))
    }

    pub(crate) fn local_position(&mut self, id: u64, world: [f32; 3]) -> [f32; 3] {
        let Some(parent) = self.entity(id).and_then(|row| row.parent) else {
            return world;
        };
        local_point(world, self.parents(parent))
    }

    pub(crate) fn local_rotation(&mut self, id: u64, world: [f32; 4]) -> [f32; 4] {
        let Some(parent) = self.entity(id).and_then(|row| row.parent) else {
            return world;
        };
        // 相机读取层级传播的四元数，所以这里按同一旋转顺序抵消父级。
        self.parents(parent)
            .iter()
            .rev()
            .fold(world, |rotation, parent| parent.to_local_rotation(rotation))
    }

    /// 世界旋转：与 `world_position` 同一层级口径，沿父链左乘。
    pub(crate) fn world_rotation(&mut self, id: u64) -> Option<[f32; 4]> {
        let row = self.entity(id)?;
        let local = row.rotation;
        let Some(parent) = row.parent else {
            return Some(normalize_quat(local));
        };
        let mut quat = Quat::from_array(local);
        for parent in self.parents(parent) {
            quat = Quat::from_array(parent.rotation) * quat;
        }
        Some(normalize_quat(quat.to_array()))
    }

    /// 世界缩放：沿父链逐轴相乘（TRS 近似，非均匀缩放口径与 `GlobalTransform` 一致）。
    pub(crate) fn world_scale(&mut self, id: u64) -> Option<[f32; 3]> {
        let row = self.entity(id)?;
        let local = row.scale.unwrap_or([1.0; 3]);
        let Some(parent) = row.parent else {
            return Some(local);
        };
        let parents = self.parents(parent);
        let scale = parents.iter().fold(local, |scale, parent| {
            [
                scale[0] * parent.scale[0],
                scale[1] * parent.scale[1],
                scale[2] * parent.scale[2],
            ]
        });
        Some(scale)
    }

    /// 当前世界 TRS；`set_parent` 要保住子节点的世界变换再反解新局部值。
    pub(crate) fn world_transform(&mut self, id: u64) -> Option<([f32; 3], [f32; 4], [f32; 3])> {
        let row = self.entity(id)?;
        let local_position = row.position;
        let local_rotation = row.rotation;
        let local_scale = row.scale.unwrap_or([1.0; 3]);
        let Some(parent) = row.parent else {
            return Some((
                local_position.unwrap_or([0.0; 3]),
                normalize_quat(local_rotation),
                local_scale,
            ));
        };
        let mut quat = Quat::from_array(local_rotation);
        for ancestor in self.parents(parent) {
            quat = Quat::from_array(ancestor.rotation) * quat;
        }
        let rotation = normalize_quat(quat.to_array());
        // 位置沿用 `world_position` 的语义：没有 Transform 的行按原点处理。
        let position = self.world_position(id).unwrap_or([0.0; 3]);
        let scale = self.world_scale(id).unwrap_or(local_scale);
        Some((position, rotation, scale))
    }

    /// 给定新父节点（`None` 为根）把世界位置换成局部位置。
    pub(crate) fn local_position_under(
        &mut self,
        parent: Option<EntityId>,
        world: [f32; 3],
    ) -> [f32; 3] {
        let Some(parent) = parent else {
            return world;
        };
        local_point(world, self.parents(parent))
    }

    /// 给定新父节点把世界旋转换成局部旋转。
    pub(crate) fn local_rotation_under(
        &mut self,
        parent: Option<EntityId>,
        world: [f32; 4],
    ) -> [f32; 4] {
        let Some(parent) = parent else {
            return normalize_quat(world);
        };
        self.parents(parent)
            .iter()
            .rev()
            .fold(world, |rotation, parent| parent.to_local_rotation(rotation))
    }

    /// 给定新父节点把世界缩放换成局部缩放；父链退化时保留旧局部值。
    pub(crate) fn local_scale_under(
        &mut self,
        parent: Option<EntityId>,
        world: [f32; 3],
        old_local: [f32; 3],
    ) -> [f32; 3] {
        let Some(parent) = parent else {
            return world;
        };
        let scale = self.parents(parent).iter().fold([1.0; 3], |scale, parent| {
            [
                scale[0] * parent.scale[0],
                scale[1] * parent.scale[1],
                scale[2] * parent.scale[2],
            ]
        });
        let determinant = f64::from(scale[0]) * f64::from(scale[1]) * f64::from(scale[2]);
        if !scale.iter().all(|axis| axis.is_finite()) || determinant.abs() <= 1e-12 {
            return old_local;
        }
        [
            world[0] / scale[0],
            world[1] / scale[1],
            world[2] / scale[2],
        ]
    }

    fn parents(&mut self, id: EntityId) -> &[GlobalTransform] {
        // 临时移出缓冲来借用完整的帧内视图，保留原容量和暂存生成物的查找语义。
        let mut scratch = std::mem::take(&mut self.parent_transforms);
        collect_parents(&mut scratch, id, |id| {
            let row = self.entity(id.raw())?;
            Some((
                GlobalTransform {
                    position: row.position?,
                    rotation: row.rotation,
                    scale: row.scale.unwrap_or([1.0; 3]),
                },
                row.parent,
            ))
        });
        self.parent_transforms = scratch;
        &self.parent_transforms
    }
}

fn normalize_quat(rotation: [f32; 4]) -> [f32; 4] {
    let quat = Quat::from_array(rotation);
    if quat.is_finite() && quat.length_squared() > 0.0 {
        quat.normalize().to_array()
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}
