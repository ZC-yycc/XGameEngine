//! 按原型跟踪列的可写借用。世界修订号不覆盖类型化写入，整世界失效又会把
//! 只移动相机误当成重写所有可绘制实体。列的移出、恢复和批量写也必须经过同一入口。

use super::{Column, Component, ComponentId, GlobalTransform, Transform, World};
use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

// 原型通常只有少量列。短有序节点直接比较组件编号，逐实体访问无需重复散列。
pub type ColumnMap = BTreeMap<ComponentId, Box<dyn Column>>;

pub(super) struct Columns {
    data: ColumnMap,
    stamp: OnceLock<u64>,
    non_transform: OnceLock<u64>,
}

impl Columns {
    pub(super) fn new(data: ColumnMap) -> Self {
        Self {
            data,
            stamp: OnceLock::new(),
            non_transform: OnceLock::new(),
        }
    }

    pub(super) fn stamp(&self) -> u64 {
        version(&self.stamp)
    }

    // 尚无读者取过新版本时，派生写回无需先分配一个即将失效的版本。
    pub(super) fn observed_stamp(&self) -> Option<u64> {
        self.stamp.get().copied()
    }

    /// 只返回已核对类型的切片。移动、增删行和未分类的写入仍经 DerefMut 同时失效。
    pub(super) fn component_slice_mut<T: Component>(&mut self) -> Option<&mut [T]> {
        // 查询通常会经过不含 T 的原型。确认能交出可写切片后再使对应版本失效。
        let values = self
            .data
            .get_mut(&T::ID)?
            .as_any_mut()
            .downcast_mut::<Vec<T>>()?;
        self.stamp.take();
        if T::ID != Transform::ID && T::ID != GlobalTransform::ID {
            self.non_transform.take();
        }
        Some(values.as_mut_slice())
    }

    pub(super) fn root_transforms(
        &mut self,
    ) -> (Option<&[Transform]>, Option<&mut [GlobalTransform]>) {
        self.stamp.take();
        let mut locals = None;
        let mut globals = None;
        // 同时借两列，禁止从这个入口更改其他列或原型内的行序。
        for (&id, column) in &mut self.data {
            if id == Transform::ID {
                locals = column
                    .as_any()
                    .downcast_ref::<Vec<Transform>>()
                    .map(Vec::as_slice);
            } else if id == GlobalTransform::ID {
                globals = column
                    .as_any_mut()
                    .downcast_mut::<Vec<GlobalTransform>>()
                    .map(Vec::as_mut_slice);
            }
        }
        (locals, globals)
    }
}

fn version(stamp: &OnceLock<u64>) -> u64 {
    // 只在写后第一次观察时取号。不同世界和还原出的原型不能碰巧同号。
    static NEXT: AtomicU64 = AtomicU64::new(1);
    *stamp.get_or_init(|| NEXT.fetch_add(1, Ordering::Relaxed))
}

impl Deref for Columns {
    type Target = ColumnMap;

    fn deref(&self) -> &ColumnMap {
        &self.data
    }
}

impl DerefMut for Columns {
    fn deref_mut(&mut self) -> &mut ColumnMap {
        self.stamp.take();
        self.non_transform.take();
        &mut self.data
    }
}

impl World {
    /// 按反射 ID 判断组件是否挂载。编辑器筛选无需为每个候选实体导出字段快照。
    pub fn has_component(&self, key: xgc_base::EntityKey, component: ComponentId) -> bool {
        self.meta(key)
            .and_then(|meta| self.archetypes.get(meta.archetype as usize))
            .is_some_and(|arch| arch.columns.contains_key(&component))
    }

    /// 含 T 的非空原型的列版本，按查询顺序逐一比较。任一列可写借用都可能
    /// 改变该原型的查询结果。版本只供进程内派生缓存使用，不参与世界哈希和存盘。
    pub fn archetype_versions<T: Component>(&self) -> impl Iterator<Item = u64> + '_ {
        self.archetypes
            .iter()
            .filter(|arch| !arch.entities.is_empty() && arch.columns.contains_key(&T::ID))
            .map(|arch| arch.columns.stamp())
    }

    /// 和 archetype_versions 的顺序一致。相同表示行和非变换列可复用，
    /// 仍须重读全局变换。无法证明只写变换的批量操作会保守失效。
    pub fn non_transform_versions<T: Component>(&self) -> impl Iterator<Item = u64> + '_ {
        self.archetypes
            .iter()
            .filter(|arch| !arch.entities.is_empty() && arch.columns.contains_key(&T::ID))
            .map(|arch| version(&arch.columns.non_transform))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Animator, Material, MeshRenderer};

    #[test]
    fn extracting_other_components_does_not_rebuild_static_meshes() {
        let mut world = World::new();
        world.spawn((MeshRenderer::default(),));
        let animator = world.spawn((Animator::default(),));
        let before = world.archetype_versions::<MeshRenderer>().next().unwrap();
        let other = world.archetype_versions::<Animator>().next().unwrap();
        let mut writes = world.extract_writes(&[Animator::ID]);
        writes.get_mut::<Animator>(animator).unwrap().time = 1.;
        world.restore_writes(writes);
        assert_ne!(
            world.archetype_versions::<Animator>().next().unwrap(),
            other
        );
        assert_eq!(
            world.archetype_versions::<MeshRenderer>().next().unwrap(),
            before
        );
    }

    #[test]
    fn unmatched_writes_leave_unrelated_mesh_columns_unchanged() {
        let mut world = World::new();
        let mesh = world.spawn((
            MeshRenderer::default(),
            Transform::default(),
            Material::default(),
        ));
        world.spawn((Animator::default(),));
        let stamps = |world: &World| {
            (
                world.archetype_versions::<MeshRenderer>().next().unwrap(),
                world
                    .non_transform_versions::<MeshRenderer>()
                    .next()
                    .unwrap(),
            )
        };
        let initial = stamps(&world);
        world.for_each_mut::<Animator>(|_, animator| animator.time += 1.);
        assert_eq!(stamps(&world), initial);
        assert!(world.get_mut::<Animator>(mesh).is_none());
        assert_eq!(stamps(&world), initial);
        world.get_mut::<Transform>(mesh).unwrap().position[0] = 2.;
        let moved = stamps(&world);
        assert_ne!(moved.0, initial.0);
        assert_eq!(moved.1, initial.1);
        world.for_each_mut::<Material>(|_, mat| mat.metallic = 0.5);
        let changed = stamps(&world);
        assert_ne!(changed.0, moved.0);
        assert_ne!(changed.1, moved.1);
    }
}
