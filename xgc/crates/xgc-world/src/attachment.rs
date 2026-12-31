//! F32 挂载身份只给当前运行宿主，不进入值模型、快照或状态哈希。

use std::collections::{btree_map::Entry, BTreeMap};

use xgc_base::{EntityId, EntityKey};
use xgc_reflect::ComponentId;

use crate::{Command, ComponentData, ComponentFactory, EntityData, EntitySnapshot, World};

/// 同一个 `World` 实例内的 F32 挂载标记。值编辑和行移动不换标记。
/// 替换整个 `World` 对象时，宿主必须丢弃旧对象的标记。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttachmentStamp(u64);

#[derive(Default)]
pub(super) struct Attachments {
    last: u64,
    live: BTreeMap<EntityId, BTreeMap<ComponentId, AttachmentStamp>>,
}

#[derive(Default)]
pub(super) struct AttachmentChanges(Vec<Change>);

enum Change {
    Attach(EntityId, ComponentId),
    Detach(EntityId, ComponentId),
    Despawn(EntityId),
}

impl Attachments {
    fn check_available(&self, count: usize) -> Result<(), String> {
        u64::try_from(count)
            .ok()
            .and_then(|count| self.last.checked_add(count))
            .map(|_| ())
            .ok_or_else(|| "F32 挂载标记已耗尽".into())
    }

    /// 调用方已为本批全部 Attach 检查剩余标记，提交时不会用尽或绕回。
    fn attach(&mut self, entity: EntityId, component: ComponentId) {
        self.last += 1;
        let old = self
            .live
            .entry(entity)
            .or_default()
            .insert(component, AttachmentStamp(self.last));
        debug_assert!(old.is_none(), "没有移除旧的 F32 挂载");
    }

    fn detach(&mut self, entity: EntityId, component: ComponentId) {
        if let Entry::Occupied(mut entity) = self.live.entry(entity) {
            entity.get_mut().remove(&component);
            if entity.get().is_empty() {
                entity.remove();
            }
        }
    }
}

impl World {
    /// 只访问存活的 F32 挂载，按持久实体 ID、组件 ID 升序迭代。
    pub fn f32_attachments(
        &self,
    ) -> impl Iterator<Item = (EntityId, ComponentId, AttachmentStamp)> + '_ {
        self.attachments
            .iter()
            .flat_map(|index| &index.live)
            .flat_map(|(&entity, components)| {
                components
                    .iter()
                    .map(move |(&component, &stamp)| (entity, component, stamp))
            })
    }

    pub fn f32_attachment_stamp(
        &self,
        entity: EntityId,
        component: ComponentId,
    ) -> Option<AttachmentStamp> {
        self.attachments
            .as_ref()?
            .live
            .get(&entity)?
            .get(&component)
            .copied()
    }

    pub fn despawn(&mut self, key: EntityKey) -> bool {
        let Some(entity) = self.despawn_raw(key) else {
            return false;
        };
        self.finish_despawn(entity);
        true
    }

    pub(super) fn finish_despawn(&mut self, entity: EntityId) {
        if let Some(index) = &mut self.attachments {
            index.live.remove(&entity);
        }
        self.bump_revision();
    }

    fn is_project_attachment(&self, component: ComponentId) -> bool {
        matches!(
            self.factories.get(&component),
            Some(ComponentFactory::F32(_))
        )
    }

    fn f32_ids<'a>(
        &'a self,
        components: &'a [ComponentData],
    ) -> impl Iterator<Item = ComponentId> + 'a {
        components
            .iter()
            .map(|data| data.component)
            .filter(|&id| self.is_project_attachment(id))
    }

    /// 实体整份替换不是两次结构操作：公共组件即使换了行和句柄也仍是同一挂载。
    fn add_replace_changes(
        &self,
        changes: &mut Vec<Change>,
        before: &EntityData,
        after: &EntityData,
    ) {
        // before 从 entity_data 得到，组件已排序；外部命令的 after 未必有序。
        let mut next: Vec<_> = self.f32_ids(&after.components).collect();
        next.sort_unstable();
        changes.extend(
            self.f32_ids(&before.components)
                .filter(|id| next.binary_search(id).is_err())
                .map(|id| Change::Detach(before.id, id)),
        );
        changes.extend(
            next.into_iter()
                .filter(|id| {
                    before
                        .components
                        .binary_search_by_key(id, |data| data.component)
                        .is_err()
                })
                .map(|id| Change::Attach(after.id, id)),
        );
    }

    pub(super) fn replaced_f32_attachments(
        &self,
        before: &EntityData,
        after: &EntityData,
    ) -> Result<AttachmentChanges, String> {
        let mut changes = AttachmentChanges::default();
        if self.attachments.is_some() {
            self.add_replace_changes(&mut changes.0, before, after);
        }
        self.check_attachment_changes(&changes)?;
        Ok(changes)
    }

    pub(super) fn restored_f32_attachments(
        &self,
        snapshot: &EntitySnapshot,
    ) -> Result<AttachmentChanges, String> {
        self.restored_batch_attachments(snapshot_f32_ids(snapshot).map(|id| (snapshot.id(), id)))
    }

    pub(super) fn restored_batch_attachments(
        &self,
        mounts: impl Iterator<Item = (EntityId, ComponentId)>,
    ) -> Result<AttachmentChanges, String> {
        let mut changes = AttachmentChanges::default();
        if self.attachments.is_some() {
            changes
                .0
                .extend(mounts.map(|(entity, id)| Change::Attach(entity, id)));
        }
        self.check_attachment_changes(&changes)?;
        Ok(changes)
    }

    /// 整世界替换是新的挂载时段，不复制来源的标记，也不复用目标曾发出的标记。
    pub(super) fn refreshed_f32_attachments(
        &self,
        snapshots: &[EntitySnapshot],
    ) -> Result<Option<Box<Attachments>>, String> {
        self.fresh_attachments(snapshots.iter().flat_map(|snapshot| {
            snapshot_f32_ids(snapshot).map(|component| (snapshot.id(), component))
        }))
    }

    pub(super) fn fresh_attachments(
        &self,
        rows: impl Iterator<Item = (EntityId, ComponentId)>,
    ) -> Result<Option<Box<Attachments>>, String> {
        let Some(index) = &self.attachments else {
            return Ok(None);
        };
        let mut next = Box::new(Attachments {
            last: index.last,
            ..Attachments::default()
        });
        for (entity, component) in rows {
            next.check_available(1)?;
            next.attach(entity, component);
        }
        Ok(Some(next))
    }

    /// 事务中的原始行读写与回滚从不改标记。仅所有命令成功后，按原顺序推导挂载变化。
    pub(super) fn f32_command_changes(
        &self,
        commands: &[Command],
        inverse: &[Command],
    ) -> Result<AttachmentChanges, String> {
        let mut changes = AttachmentChanges::default();
        for (command, undo) in commands.iter().zip(inverse) {
            match command {
                Command::AddComponent { entity, component }
                    if self.is_project_attachment(component.component) =>
                {
                    changes.0.push(Change::Attach(*entity, component.component));
                }
                Command::RemoveComponent { entity, component }
                    if self.is_project_attachment(*component) =>
                {
                    changes.0.push(Change::Detach(*entity, *component));
                }
                Command::Spawn { data } => changes.0.extend(
                    self.f32_ids(&data.components)
                        .map(|id| Change::Attach(data.id, id)),
                ),
                Command::Despawn { entity } => changes.0.push(Change::Despawn(*entity)),
                Command::Replace { data } => {
                    let Command::Replace { data: before } = undo else {
                        unreachable!("Replace 的逆命令须保留原数据");
                    };
                    self.add_replace_changes(&mut changes.0, before, data);
                }
                Command::SetField { .. }
                | Command::AddComponent { .. }
                | Command::RemoveComponent { .. } => {}
            }
        }
        self.check_attachment_changes(&changes)?;
        Ok(changes)
    }

    fn check_attachment_changes(&self, changes: &AttachmentChanges) -> Result<(), String> {
        if let Some(index) = &self.attachments {
            index.check_available(
                changes
                    .0
                    .iter()
                    .filter(|change| matches!(change, Change::Attach(..)))
                    .count(),
            )?;
        }
        Ok(())
    }

    pub(super) fn publish_f32_attachment_changes(&mut self, changes: AttachmentChanges) {
        let Some(index) = &mut self.attachments else {
            return;
        };
        for change in changes.0 {
            match change {
                Change::Attach(entity, component) => index.attach(entity, component),
                Change::Detach(entity, component) => index.detach(entity, component),
                Change::Despawn(entity) => {
                    index.live.remove(&entity);
                }
            }
        }
    }
}

fn snapshot_f32_ids(snapshot: &EntitySnapshot) -> impl Iterator<Item = ComponentId> + '_ {
    snapshot
        .components
        .iter()
        .filter_map(|(id, column)| column.f32_schema().is_some().then_some(*id))
}
