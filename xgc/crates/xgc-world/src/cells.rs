//! 原生世界文件的一块驻留内容。后台装配的行仅在固定步边界进入目标世界。
use crate::{
    EntitySnapshot, GlobalTransform, Parent, Slope, Transform, World, WorldCell, WorldData,
};
use std::collections::{HashMap, HashSet};
use xgc_base::{EntityId, EntityKey};
use xgc_reflect::Component;

/// 进程内标记。移动世界保留标记，重建世界即使实体 ID 与代际完全一致也不可复用旧请求。
#[derive(Clone)]
pub struct WorldInstance(std::sync::Arc<()>);

impl WorldInstance {
    pub(super) fn new() -> Self {
        Self(std::sync::Arc::new(()))
    }

    pub fn matches(&self, world: &World) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &world.instance.0)
    }
}

pub struct PreparedCell {
    cell: WorldCell,
    rows: Vec<EntitySnapshot>,
}

impl EntitySnapshot {
    fn cell_value<T: Component>(&mut self) -> Option<&mut T> {
        self.components
            .iter_mut()
            .find(|(id, _)| *id == T::ID)?
            .1
            .as_any_mut()
            .downcast_mut::<Vec<T>>()?
            .first_mut()
    }

    fn place_in_cell(&mut self, delta: [f32; 3]) {
        let move_point = |p: &mut [f32; 3]| {
            p[0] += delta[0];
            p[2] += delta[2];
        };
        if self.cell_value::<Parent>().is_none() {
            if let Some(t) = self.cell_value::<Transform>() {
                move_point(&mut t.position);
            }
        }
        if let Some(t) = self.cell_value::<GlobalTransform>() {
            move_point(&mut t.position);
        }
        if let Some(s) = self.cell_value::<Slope>() {
            move_point(&mut s.origin);
        }
    }
}

impl World {
    pub fn instance(&self) -> WorldInstance {
        self.instance.clone()
    }

    /// 分区只承载实体，环境由常驻场景控制。强父引用必须在同一单元内闭合。
    pub fn prepare_cell(&self, cell: WorldCell, data: WorldData) -> Result<PreparedCell, String> {
        if !data.environment.is_default() {
            return Err("分区不能覆盖常驻世界的环境".into());
        }
        let mut rows = Vec::with_capacity(data.entities.len());
        let mut hierarchy = HashMap::with_capacity(data.entities.len());
        for entity in data.entities {
            let mut row = self.snapshot_from_data(&entity)?;
            let parent = row.cell_value::<Parent>().map(|p| p.entity);
            let global = row.cell_value::<GlobalTransform>().is_some();
            if global && row.cell_value::<Transform>().is_none() {
                return Err(format!("分区实体 {} 缺少局部变换", entity.id));
            }
            if hierarchy.insert(entity.id, (parent, global)).is_some() {
                return Err(format!("分区内 ID 重复 {}", entity.id));
            }
            rows.push(row);
        }
        // 每条父链只走一次。未完成链内再次遇到同一节点说明有环。
        let mut done = HashSet::new();
        let mut visiting = HashSet::new();
        for (&start, _) in hierarchy.iter().filter(|(_, (parent, _))| parent.is_some()) {
            let mut cursor = start;
            while !done.contains(&cursor) {
                if !visiting.insert(cursor) {
                    return Err(format!("分区内存在父链环 {cursor}"));
                }
                let Some(parent) = hierarchy[&cursor].0 else {
                    break;
                };
                if !hierarchy.get(&parent).is_some_and(|p| p.1) {
                    return Err(format!("分区内缺少有效父节点 {parent}"));
                }
                cursor = parent;
            }
            done.extend(visiting.drain());
        }
        Ok(PreparedCell { cell, rows })
    }

    /// 所有可能失败的检查在修改世界前完成。卸载按 ID 和句柄代际同时匹配，不会删掉重建后的同名对象。
    pub fn exchange_cells(
        &mut self,
        origin: WorldCell,
        remove: &[(EntityId, EntityKey)],
        mut add: Vec<PreparedCell>,
    ) -> Result<[f32; 3], String> {
        let mut ids =
            HashSet::with_capacity(remove.len() + add.iter().map(|c| c.rows.len()).sum::<usize>());
        for &(id, key) in remove {
            if self.entity(key) != Some(id) || !ids.insert(id) {
                return Err(format!("待卸载的实体已更换或重复 {id}"));
            }
        }
        for cell in &mut add {
            let delta = cell.cell.relative_to(origin).map(|v| v as f32);
            for row in &mut cell.rows {
                let id = row.id();
                if self.key(id).is_some() || !ids.insert(id) {
                    return Err(format!("分区 ID 已占用 {id}"));
                }
                self.validate_snapshot_f32(row)?;
                row.place_in_cell(delta);
            }
        }
        let changes = self.restored_batch_attachments(add.iter().flat_map(|c| &c.rows))?;
        let shift = self.rebase_coordinates(origin);
        for &(_, key) in remove {
            self.despawn(key);
        }
        let mut components = Vec::new();
        for row in add.into_iter().flat_map(|c| c.rows) {
            let id = row.id();
            self.restore_with_scratch(row, &mut components);
            let revision = self.bump_revision();
            self.touch(id, revision);
        }
        self.publish_f32_attachment_changes(changes);
        Ok(shift)
    }
}
