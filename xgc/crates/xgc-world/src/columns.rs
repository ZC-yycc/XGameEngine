//! 按原型跟踪列的可写借用。世界修订号不覆盖类型化写入，整世界失效又会把
//! 只移动相机误当成重写所有可绘制实体。列的移出、恢复和批量写也必须经过同一入口。

use super::{Column, Component, ComponentId, World};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

type Map = HashMap<ComponentId, Box<dyn Column>>;

pub(super) struct Columns {
    data: Map,
    stamp: OnceLock<u64>,
}

impl Columns {
    pub(super) fn new(data: Map) -> Self {
        Self {
            data,
            stamp: OnceLock::new(),
        }
    }

    pub(super) fn stamp(&self) -> u64 {
        // 只在写后第一次观察时取号。不同世界和还原出的原型不能碰巧同号。
        static NEXT: AtomicU64 = AtomicU64::new(1);
        *self
            .stamp
            .get_or_init(|| NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Deref for Columns {
    type Target = Map;

    fn deref(&self) -> &Map {
        &self.data
    }
}

impl DerefMut for Columns {
    fn deref_mut(&mut self) -> &mut Map {
        self.stamp.take();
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
}
