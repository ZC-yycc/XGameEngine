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
