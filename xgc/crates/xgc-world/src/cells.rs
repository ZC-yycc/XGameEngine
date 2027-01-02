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

impl PreparedCell {
    /// 宿主读取未发布的原始变换与父链，不可修改实体集合。
    pub fn world(&self) -> &World {
        &self.staged
    }
}

/// 一次成功交换的平移和主线程分项。不写入世界状态或快照。
#[derive(Debug)]
pub struct CellExchange {
    pub shift: [f32; 3],
    /// 按单元及原文件行序交回新句柄，避免宿主按每个 ID 反查世界。
    pub added: Vec<Vec<(EntityId, EntityKey)>>,
    pub validate: Duration,
    pub rebase: Duration,
    pub unload: Duration,
    pub append: Duration,
}

/// 对同一帧内的分区成员进行只读抽查。借用世界期间，原型列和句柄代际保持有效。
pub struct CellPose<'a> {
    pub id: EntityId,
    pub local: Option<&'a Transform>,
    pub parent: Option<EntityId>,
}

impl World {
    /// 每个原型只查找一次组件列，之后按句柄直接定位。无需追踪每次游戏写入。
    pub fn cell_poses<'a>(&'a self) -> impl Fn(EntityKey) -> Option<CellPose<'a>> + 'a {
        let columns: Vec<_> = self
            .archetypes
            .iter()
            .map(|arch| {
                let local = arch
                    .columns
                    .get(&Transform::ID)
                    .and_then(|c| c.as_any().downcast_ref::<Vec<Transform>>());
                let parent = arch
                    .columns
                    .get(&Parent::ID)
                    .and_then(|c| c.as_any().downcast_ref::<Vec<Parent>>());
                (local, parent)
            })
            .collect();
        move |key| {
            let meta = self.meta(key)?;
            let (local, parent) = columns[meta.archetype as usize];
            let i = meta.row as usize;
            Some(CellPose {
                id: meta.id,
                local: local.map(|v| &v[i]),
                parent: parent.map(|v| v[i].entity),
            })
        }
    }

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
            if arch.columns.contains_key(&crate::StreamingSource::ID) {
                return Err("分区不能声明新的流送中心".into());
            }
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
        // 原文里的全局位姿可能落后于存档覆盖后的局部值。独立根按列一次写好，
        // 随后的换原点会给两列施加相同平移。子节点仍须按激活后的父链定位。
        for arch in staged.archetypes.iter_mut() {
            if !arch.columns.contains_key(&Parent::ID) {
                if let (Some(locals), Some(globals)) = arch.columns.root_transforms() {
                    for (local, global) in locals.iter().zip(globals) {
                        *global = GlobalTransform::from_local(local);
                    }
                }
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
        let mut ids =
            Vec::with_capacity(remove.len() + add.iter().map(|c| c.staged.len()).sum::<usize>());
        for &(id, key) in remove {
            ids.push(id);
            if self.entity(key) != Some(id) {
                return Err(format!("待卸载的实体已更换或重复 {id}"));
            }
        }
        // 重读同一邻域允许替换本次明确卸载的实体。两侧各自必须唯一。
        ids.sort_unstable();
        if let Some(pair) = ids.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(format!("分区重复卸载实体 {}", pair[0]));
        }
        let mut mounts = Vec::new();
        for cell in &mut add {
            let source = &mut cell.staged;
            for meta in &source.metas {
                ids.push(meta.id);
                if self.key(meta.id).is_some()
                    && ids[..remove.len()].binary_search(&meta.id).is_err()
                {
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
        let ids_to_add = &mut ids[remove.len()..];
        ids_to_add.sort_unstable();
        if let Some(pair) = ids_to_add.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(format!("分区交换重复实体 {}", pair[0]));
        }
        let changes = self.restored_batch_attachments(mounts.into_iter())?;
        drop(ids);
        let checked = Instant::now();
        let shift = self.rebase_coordinates(origin);
        let moved = Instant::now();
        self.unload_cells(remove);
        let removed = Instant::now();
        let added = add
            .into_iter()
            .map(|cell| self.append_cell(*cell.staged))
            .collect();
        self.publish_f32_attachment_changes(changes);
        Ok(CellExchange {
            shift,
            added,
            validate: checked - start,
            rebase: moved - checked,
            unload: removed - moved,
            append: removed.elapsed(),
        })
    }

    fn unload_cells(&mut self, remove: &[(EntityId, EntityKey)]) {
        if remove.is_empty() {
            return;
        }
        // 先依次更新实体行号和代际。后续删除可能再次指向刚被交换进来的行。
        // 所有列按同一行号序列执行，每列只需一次动态分派。
        let mut rows = vec![Vec::new(); self.archetypes.len()];
        self.free.reserve(remove.len());
        for &(_, key) in remove {
            let id = self
                .remove_entity(key, |_, layout, row| rows[layout].push(row))
                .expect("交换前已验证句柄和唯一性");
            self.finish_despawn(id);
        }
        for (arch, rows) in self.archetypes.iter_mut().zip(rows) {
            if !rows.is_empty() {
                for column in arch.columns.values_mut() {
                    column.swap_remove_rows(&rows);
                }
            }
        }
    }

    fn append_cell(&mut self, mut source: World) -> Vec<(EntityId, EntityKey)> {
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
        let mut added = Vec::with_capacity(source.metas.len());
        for entry in source.metas {
            let key = self.alloc_key();
            self.by_id.insert(entry.id, key);
            added.push((entry.id, key));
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
        added
    }
}
