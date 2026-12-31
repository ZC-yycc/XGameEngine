use xgc_base::EntityKey;

use crate::{Component, GlobalTransform, Parent, Transform, World};

#[derive(Default)]
pub(crate) struct RootTransforms {
    epoch: Option<u64>,
    order: Vec<EntityKey>,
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
                    order.extend_from_slice(&arch.entities);
                }
            }
            order.sort_unstable_by_key(|key| self.metas[key.index() as usize].id);
            self.roots.epoch = Some(self.hierarchy_epoch);
            self.roots.versions.resize(self.archetypes.len(), 0);
        }
        for (index, last) in self.roots.versions.iter_mut().enumerate() {
            let arch = &self.archetypes[index];
            if arch.entities.is_empty()
                || !arch.columns.contains_key(&GlobalTransform::ID)
                || arch.columns.stamp() == *last
            {
                continue;
            }
            let columns = &mut self.archetypes[index].columns;
            let mut locals = None;
            let mut globals = None;
            // 一次遍历取得互不重叠的列，无需逐行查表或临时移出组件。
            for (&id, column) in columns.iter_mut() {
                if id == Transform::ID {
                    locals = column.as_any().downcast_ref::<Vec<Transform>>();
                } else if id == GlobalTransform::ID {
                    globals = column.as_any_mut().downcast_mut::<Vec<GlobalTransform>>();
                }
            }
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
        for key in &self.roots.order {
            let meta = &mut self.metas[key.index() as usize];
            debug_assert!(meta.alive && meta.generation == key.generation());
            self.revision += 3;
            meta.revision = self.revision;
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
