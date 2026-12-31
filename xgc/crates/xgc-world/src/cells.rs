//! 分区在后台复用原生世界装配器。主线程只接管已校验的列，按文件行序分配运行时句柄。
use crate::{GlobalTransform, Parent, Script, Transform, World, WorldCell, WorldData};
use std::collections::HashSet;
use std::time::{Duration, Instant};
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
    staged: Box<World>,
}

/// 一次成功交换的平移和主线程分项。不写入世界状态或快照。
#[derive(Debug)]
pub struct CellExchange {
    pub shift: [f32; 3],
    pub validate: Duration,
    pub rebase: Duration,
    pub unload: Duration,
    pub append: Duration,
}

impl World {
    pub fn instance(&self) -> WorldInstance {
        self.instance.clone()
    }

    /// 单元文件只承载实体。环境由常驻场景控制，强父引用必须在本单元内闭合。
    pub fn prepare_cell(&self, cell: WorldCell, data: WorldData) -> Result<PreparedCell, String> {
        if !data.environment.is_default() {
            return Err("分区不能覆盖常驻世界的环境".into());
        }
        let mut staged = Box::new(self.empty_with_same_components());
        staged.restore_world_data(&data)?;
        staged.origin = cell;
        // 新建世界没有空槽，代际和下标均由装配器确定。每条父链只遍历一次。
        let mut done = HashSet::new();
        let mut visiting = HashSet::new();
        for arch in staged.archetypes.iter() {
            if arch.columns.contains_key(&GlobalTransform::ID)
                && !arch.columns.contains_key(&Transform::ID)
            {
                return Err("分区实体缺少局部变换".into());
            }
            if !arch.columns.contains_key(&Parent::ID) {
                continue;
            }
            for &start in &arch.entities {
                let mut key = start;
                while !done.contains(&key) {
                    if !visiting.insert(key) {
                        return Err("分区内存在父链环".into());
                    }
                    let Some(parent) = staged.get::<Parent>(key) else {
                        break;
                    };
                    key = staged
                        .key(parent.entity)
                        .filter(|&p| staged.has::<GlobalTransform>(p))
                        .ok_or_else(|| format!("分区内缺少有效父节点 {}", parent.entity))?;
                }
                done.extend(visiting.drain());
            }
        }
        Ok(PreparedCell { staged })
    }

    /// 所有可能失败的检查在修改世界前完成。卸载时同时匹配 ID 与句柄代际。
    pub fn exchange_cells(
        &mut self,
        origin: WorldCell,
        remove: &[(EntityId, EntityKey)],
        mut add: Vec<PreparedCell>,
    ) -> Result<CellExchange, String> {
        let start = Instant::now();
        let mut ids = HashSet::with_capacity(
            remove.len() + add.iter().map(|c| c.staged.len()).sum::<usize>(),
        );
        for &(id, key) in remove {
            if self.entity(key) != Some(id) || !ids.insert(id) {
                return Err(format!("待卸载的实体已更换或重复 {id}"));
            }
        }
        let mut mounts = Vec::new();
        for cell in &mut add {
            let source = &mut cell.staged;
            for meta in &source.metas {
                if self.key(meta.id).is_some() || !ids.insert(meta.id) {
                    return Err(format!("分区 ID 已占用 {}", meta.id));
                }
            }
            for arch in source.archetypes.iter() {
                for (&id, column) in arch.columns.iter() {
                    let factory = self
                        .factories
                        .get(&id)
                        .ok_or_else(|| format!("分区组件未登记 {id}"))?;
                    if factory.empty_column().as_any().type_id() != column.as_any().type_id() {
                        return Err(format!("分区组件列类型不一致 {id}"));
                    }
                    self.validate_snapshot_schema(id, column.f32_schema())?;
                    if self.attachments.is_some() && column.f32_schema().is_some() {
                        mounts.extend(
                            arch.entities
                                .iter()
                                .map(|k| (source.metas[k.index() as usize].id, id)),
                        );
                    }
                }
            }
            source.rebase_coordinates(origin);
        }
        let changes = self.restored_batch_attachments(mounts.into_iter())?;
        drop(ids);
        let checked = Instant::now();
        let shift = self.rebase_coordinates(origin);
        let moved = Instant::now();
        for &(_, key) in remove {
            self.despawn(key);
        }
        let removed = Instant::now();
        for cell in add {
            self.append_cell(*cell.staged);
        }
        self.publish_f32_attachment_changes(changes);
        Ok(CellExchange {
            shift,
            validate: checked - start,
            rebase: moved - checked,
            unload: removed - moved,
            append: removed.elapsed(),
        })
    }

    fn append_cell(&mut self, mut source: World) {
        // 先整列转移，再按原文件的跨原型顺序登记实体。列追加顺序与原型内的行序相同。
        let mut layouts = Vec::with_capacity(source.archetypes.len());
        for from in source.archetypes.iter_mut() {
            let ids = from.columns.keys().copied().collect::<Vec<_>>();
            let index = self.archetype_for(&ids);
            let target = &mut self.archetypes[index as usize];
            target.entities.reserve(from.entities.len());
            for (&id, column) in from.columns.iter_mut() {
                target
                    .columns
                    .entry(id)
                    .or_insert_with(|| self.factories[&id].empty_column())
                    .append_column(column.as_mut());
            }
            if from.columns.contains_key(&Script::ID) {
                self.script_epoch = self.script_epoch.wrapping_add(from.entities.len() as u64);
            }
            layouts.push(index);
        }
        self.by_id.reserve(source.metas.len());
        self.hierarchy_epoch = self.hierarchy_epoch.wrapping_add(source.metas.len() as u64);
        self.invalidate_transform_cache();
        for entry in source.metas {
            let key = self.alloc_key();
            self.by_id.insert(entry.id, key);
            let revision = self.bump_revision();
            let index = layouts[entry.archetype as usize];
            let arch = &mut self.archetypes[index as usize];
            let meta = &mut self.metas[key.index() as usize];
            meta.id = entry.id;
            meta.revision = revision;
            meta.archetype = index;
            meta.row = arch.entities.len() as u32;
            arch.entities.push(key);
            self.next_id = self.next_id.max(entry.id.raw() + 1);
        }
    }
}
