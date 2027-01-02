use xgc_base::EntityKey;

use crate::{Component, GlobalTransform, Parent, Transform, World};

#[derive(Default)]
pub(crate) struct RootTransforms {
    epoch: Option<u64>,
    // 持久 ID 递增、元数据槽位顺排或倒排的闭区间。层级拓扑变化时重新生成。
    order: Vec<(u32, u32)>,
    versions: Vec<u64>,
}

impl World {
    /// 只访问带全局变换的 archetype，局部变换和父节点可以缺省。
    ///
    /// archetype 行只保存存活实体；调用方若需要持久 ID，只在拓扑变化时通过 [`World::entity`]
    /// 按 key 查询，稳态不必逐行读取实体元数据。
    #[doc(hidden)]
    #[inline]
    pub fn for_each_hierarchy_input(
        &self,
        mut visit: impl FnMut(EntityKey, Option<&Parent>, Option<&Transform>),
    ) {
        for archetype in self.archetypes.iter() {
            let Some(globals) = archetype.columns.get(&GlobalTransform::ID) else {
                continue;
            };
            if globals
                .as_any()
                .downcast_ref::<Vec<GlobalTransform>>()
                .is_none()
            {
                continue;
            }
            let parents = archetype
                .columns
                .get(&Parent::ID)
                .and_then(|column| column.as_any().downcast_ref::<Vec<Parent>>());
            let locals = archetype
                .columns
                .get(&Transform::ID)
                .and_then(|column| column.as_any().downcast_ref::<Vec<Transform>>());
            // 同一 archetype 的列长度恒等，整列拉链遍历可省掉逐行 `.get(row)` 的边界检查与 Option 包装。
            match (parents, locals) {
                (Some(parents), Some(locals)) => {
                    for ((&key, parent), local) in
                        archetype.entities.iter().zip(parents).zip(locals)
                    {
                        visit(key, Some(parent), Some(local));
                    }
                }
                (Some(parents), None) => {
                    for (&key, parent) in archetype.entities.iter().zip(parents) {
                        visit(key, Some(parent), None);
                    }
                }
                (None, Some(locals)) => {
                    for (&key, local) in archetype.entities.iter().zip(locals) {
                        visit(key, None, Some(local));
                    }
                }
                (None, None) => {
                    for &key in &archetype.entities {
                        visit(key, None, None);
                    }
                }
            }
        }
    }

    /// 层级拓扑未变时只遍历局部变换列，不读取实体 key 与 Parent 列。
    ///
    /// `for_each_hierarchy_input` 会为每行拉取 key / parent 供拓扑比较；调用方持有
    /// `hierarchy_epoch` 证明拓扑和 key 均未变化时，这里按同一 archetype / 行顺序
    /// 只访问派生的全局变换与局部变换，省掉稳态下的拓扑内存流量。
    #[doc(hidden)]
    pub fn for_each_hierarchy_local(&self, mut visit: impl FnMut(Option<&Transform>)) {
        for archetype in self.archetypes.iter() {
            let Some(globals) = archetype
                .columns
                .get(&GlobalTransform::ID)
                .and_then(|column| column.as_any().downcast_ref::<Vec<GlobalTransform>>())
            else {
                continue;
            };
            let locals = archetype
                .columns
                .get(&Transform::ID)
                .and_then(|column| column.as_any().downcast_ref::<Vec<Transform>>());
            match locals {
                Some(locals) => {
                    for local in locals {
                        visit(Some(local));
                    }
                }
                None => {
                    for _ in 0..globals.len() {
                        visit(None);
                    }
                }
            }
        }
    }

    /// 没有父链时，局部值和派生值都在同一原型。版本没变就不碰这两列。
    /// 借列、外部改写全局值、换世界都会使版本失配。修订号仍按持久 ID 顺序推进。
    #[doc(hidden)]
    pub fn try_write_root_globals(&mut self) -> bool {
        if self.count::<Parent>() != 0 {
            return false;
        }
        if self.roots.epoch != Some(self.hierarchy_epoch) {
            let order = &mut self.roots.order;
            order.clear();
            for arch in self.archetypes.iter() {
                if arch
                    .columns
                    .get(&GlobalTransform::ID)
                    .is_some_and(|column| column.as_any().is::<Vec<GlobalTransform>>())
                {
                    for &key in &arch.entities {
                        let index = key.index();
                        let meta = &self.metas[index as usize];
                        debug_assert!(meta.alive && meta.generation == key.generation());
                        // 两个编号必须同时相邻。仅凭槽位连续，另一个原型的持久 ID 可能夹在中间。
                        if let Some((_, last)) = order.last_mut() {
                            // 每个活槽位只出现一次，邻接序列不可能中途折返。
                            if last.abs_diff(index) == 1
                                && self.metas[*last as usize].id.raw().checked_add(1)
                                    == Some(meta.id.raw())
                            {
                                *last = index;
                                continue;
                            }
                        }
                        order.push((index, index));
                    }
                }
            }
            order.sort_unstable_by_key(|&(first, _)| self.metas[first as usize].id);
            self.roots.epoch = Some(self.hierarchy_epoch);
            self.roots.versions.resize(self.archetypes.len(), 0);
        }
        for (index, last) in self.roots.versions.iter_mut().enumerate() {
            let arch = &self.archetypes[index];
            if arch.entities.is_empty() || !arch.columns.contains_key(&GlobalTransform::ID) {
                continue;
            }
            // 换区后渲染器已经看到当步的新原型。若派生值逐位一致，保留该次观察的版本。
            // 常规动态更新先使版本失效，直接写回，不额外读一遍全局变换。
            if let Some(seen) = arch.columns.observed_stamp() {
                if seen == *last {
                    continue;
                }
                if roots_match(&arch.columns) {
                    *last = seen;
                    continue;
                }
            }
            let columns = &mut self.archetypes[index].columns;
            let (locals, globals) = columns.root_transforms();
            let Some(globals) = globals else { continue };
            if let Some(locals) = locals {
                for (global, local) in globals.iter_mut().zip(locals) {
                    *global = reflected_global(&GlobalTransform::from_local(local));
                }
            } else {
                globals.fill(GlobalTransform::default());
            }
            *last = columns.stamp();
        }
        let mut write_revision = |meta: &mut crate::EntityMeta| {
            self.revision += 3;
            meta.revision = self.revision;
        };
        for &(first, last) in &self.roots.order {
            if first <= last {
                self.metas[first as usize..=last as usize]
                    .iter_mut()
                    .for_each(&mut write_revision);
            } else {
                // 释放列表后进先出，换区重新分配常产生一整段逆序槽位。
                self.metas[last as usize..=first as usize]
                    .iter_mut()
                    .rev()
                    .for_each(&mut write_revision);
            }
        }
        true
    }

    /// 按调用方提供的持久 ID 顺序写回全局变换。每份变换仍等价于三次字段写入的修订号推进。
    #[doc(hidden)]
    pub fn write_hierarchy_globals<'a>(
        &mut self,
        values: impl IntoIterator<Item = (EntityKey, &'a GlobalTransform)>,
    ) {
        let mut column = None;
        let mut current_archetype = None;
        for (key, value) in values {
            let Some(meta) = self.metas.get_mut(key.index() as usize) else {
                continue;
            };
            if !meta.alive || meta.generation != key.generation() {
                continue;
            }
            if current_archetype != Some(meta.archetype) {
                current_archetype = Some(meta.archetype);
                column = self.archetypes[meta.archetype as usize]
                    .columns
                    .get_mut(&GlobalTransform::ID)
                    .and_then(|column| column.as_any_mut().downcast_mut::<Vec<GlobalTransform>>());
            }
            let Some(global) = column
                .as_deref_mut()
                .and_then(|column| column.get_mut(meta.row as usize))
            else {
                continue;
            };
            // 一次变换包含 position / rotation / scale 三次反射字段写入。这里没有交错写入，
            // 把三次修订号推进合并到字段写完之后等价，避免每行做三次全局计数与元数据落写。
            *global = reflected_global(value);
            self.revision += 3;
            meta.revision = self.revision;
        }
    }
}

// 普通浮点比较不能区分带符号零，也不能判断反射后 NaN 的有效位是否需要写回。
fn roots_match(columns: &crate::ColumnMap) -> bool {
    let Some(globals) = columns
        .get(&GlobalTransform::ID)
        .and_then(|c| c.as_any().downcast_ref::<Vec<GlobalTransform>>())
    else {
        return false;
    };
    let same = |current: &GlobalTransform, expected: GlobalTransform| {
        current.position.map(f32::to_bits) == expected.position.map(f32::to_bits)
            && current.rotation.map(f32::to_bits) == expected.rotation.map(f32::to_bits)
            && current.scale.map(f32::to_bits) == expected.scale.map(f32::to_bits)
    };
    match columns
        .get(&Transform::ID)
        .and_then(|c| c.as_any().downcast_ref::<Vec<Transform>>())
    {
        Some(locals) => {
            globals.len() == locals.len()
                && globals.iter().zip(locals).all(|(global, local)| {
                    same(
                        global,
                        reflected_global(&GlobalTransform::from_local(local)),
                    )
                })
        }
        None => globals
            .iter()
            .all(|global| same(global, GlobalTransform::default())),
    }
}

/// 无 NaN 时逐字段 `reflected_float` 与整体保留位模式等价，批量判断避免每份变换做十次分支。
#[inline(always)]
fn reflected_global(value: &GlobalTransform) -> GlobalTransform {
    let values = [
        value.position[0],
        value.position[1],
        value.position[2],
        value.rotation[0],
        value.rotation[1],
        value.rotation[2],
        value.rotation[3],
        value.scale[0],
        value.scale[1],
        value.scale[2],
    ];
    let mut has_nan = false;
    for value in values {
        let bits = value.to_bits() & 0x7fff_ffff;
        has_nan |= bits > 0x7f80_0000;
    }
    if has_nan {
        GlobalTransform {
            position: value.position.map(reflected_float),
            rotation: value.rotation.map(reflected_float),
            scale: value.scale.map(reflected_float),
        }
    } else {
        *value
    }
}

#[inline]
fn reflected_float(value: f32) -> f32 {
    if value.is_nan() {
        narrow_reflected_nan(f64::from(value))
    } else {
        value
    }
}

// 反射经过 Value 的 f64；折叠 NaN 的两次转换会改变 sNaN 的写回位模式。
#[cold]
#[inline(never)]
fn narrow_reflected_nan(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MeshRenderer, WorldCell};

    fn stamp(world: &World) -> u64 {
        world.archetype_versions::<MeshRenderer>().next().unwrap()
    }

    #[test]
    fn unchanged_globals_after_cell_exchange_keep_observed_version() {
        let mut world = World::new();
        let spawn = |world: &mut World, x| {
            let local = Transform {
                position: [x, 0., 0.],
                ..Default::default()
            };
            world.spawn((
                MeshRenderer::default(),
                local,
                GlobalTransform::from_local(&local),
            ))
        };
        let old = spawn(&mut world, 8.1);
        let stayed = spawn(&mut world, 192.1);
        assert!(world.try_write_root_globals());
        let initial = stamp(&world);
        world.rebase_coordinates(WorldCell { x: 1, z: 0 });
        assert!(world.despawn(old));
        spawn(&mut world, 200.1);
        let exchanged = stamp(&world);
        assert_ne!(initial, exchanged);
        let revision = world.revision();
        assert!(world.try_write_root_globals());
        assert_eq!(world.revision(), revision + 6);
        assert_eq!(
            world.get::<GlobalTransform>(stayed).unwrap().position[0],
            192.1_f32 - 128.
        );
        assert_eq!(
            stamp(&world),
            exchanged,
            "全局变换未变，前一步已重建的分组仍有效"
        );
    }

    #[test]
    fn observed_versions_change_for_real_root_corrections() {
        let mut world = World::new();
        let keys = [0., 1.].map(|x| {
            let local = Transform {
                position: [x, 0., 0.],
                ..Default::default()
            };
            world.spawn((
                MeshRenderer::default(),
                local,
                GlobalTransform::from_local(&local),
            ))
        });
        assert!(world.try_write_root_globals());
        for value in [-0., 0., 7., f32::from_bits(0x7f80_0001)] {
            world.get_mut::<Transform>(keys[1]).unwrap().position[1] = value;
            let changed = stamp(&world);
            assert!(world.try_write_root_globals());
            assert_ne!(stamp(&world), changed);
            let global = world.get::<GlobalTransform>(keys[1]).unwrap();
            assert_eq!(
                global.position[1].to_bits(),
                reflected_float(value).to_bits()
            );
        }
        world.get_mut::<GlobalTransform>(keys[0]).unwrap().rotation[2] = -0.;
        let first = stamp(&world);
        assert!(world.try_write_root_globals());
        assert_ne!(stamp(&world), first);
        assert_eq!(
            world.get::<GlobalTransform>(keys[0]).unwrap().rotation[2].to_bits(),
            0
        );
    }

    #[test]
    fn adjacent_slots_with_an_intervening_id_must_remain_separate() {
        let mut world = World::new();
        let a = world.spawn((GlobalTransform::default(),));
        let spare = world.spawn((Transform::default(),));
        let b = world.spawn((Transform::default(), GlobalTransform::default()));
        assert!(world.despawn(spare));
        let c = world.spawn((GlobalTransform::default(),));
        assert_eq!(a.index() + 1, c.index());
        assert_eq!(c.index() + 1, b.index());
        let start = world.revision();
        assert!(world.try_write_root_globals());
        for (key, delta) in [(a, 3), (b, 6), (c, 9)] {
            let id = world.entity(key).unwrap();
            assert_eq!(world.entity_revision(id), Some(start + delta));
        }
    }

    #[test]
    fn root_revisions_follow_ids_across_gaps_and_reused_slots() {
        let mut world = World::new();
        let mut keys: Vec<_> = (0..12)
            .map(|i| {
                if i % 3 == 0 {
                    world.spawn((GlobalTransform::default(),))
                } else {
                    world.spawn((Transform::default(), GlobalTransform::default()))
                }
            })
            .collect();
        let verify = |world: &mut World, ordered: &[EntityKey]| {
            let start = world.revision();
            assert!(world.try_write_root_globals());
            for (i, &key) in ordered.iter().enumerate() {
                let id = world.entity(key).unwrap();
                assert_eq!(world.entity_revision(id), Some(start + 3 * (i as u64 + 1)));
            }
            assert_eq!(world.revision(), start + 3 * ordered.len() as u64);
        };
        verify(&mut world, &keys);
        let first = keys.remove(2);
        let second = keys.remove(6);
        let last = keys.pop().unwrap();
        for key in [first, second, last] {
            assert!(world.despawn(key));
        }
        verify(&mut world, &keys);
        let skipped = world.spawn((Transform::default(),));
        let untouched = world.revision();
        assert_eq!(skipped.index(), last.index());
        for old in [second, first] {
            let key = world.spawn((GlobalTransform::default(),));
            assert_eq!(key.index(), old.index());
            assert_ne!(key, old);
            assert!(world.entity(old).is_none());
            keys.push(key);
        }
        verify(&mut world, &keys);
        verify(&mut world, &keys);
        let id = world.entity(skipped).unwrap();
        assert_eq!(world.entity_revision(id), Some(untouched));
    }

    #[test]
    fn missing_local_still_resets_a_stale_global() {
        let mut world = World::new();
        let key = world.spawn((MeshRenderer::default(), GlobalTransform::default()));
        assert!(world.try_write_root_globals());
        world.get_mut::<GlobalTransform>(key).unwrap().scale[1] = 0.;
        let changed = stamp(&world);
        assert!(world.try_write_root_globals());
        assert_eq!(
            *world.get::<GlobalTransform>(key).unwrap(),
            GlobalTransform::default()
        );
        assert_ne!(stamp(&world), changed);
    }
}
