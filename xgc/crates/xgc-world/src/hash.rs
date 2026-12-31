//! 世界状态哈希：回放 / 交易回滚 / 确定性测试的最小判据。
//!
//! 只要求“同输入同输出”，不做密码学。实体按 `EntityId` 排序，组件 ID 升序、
//! 字段声明序；因此 `swap_remove` 的行序变化不会影响哈希。

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

use xgc_reflect::ComponentSchema;

use super::{Archetype, World};

/// 实体增删、换行和所有组件写入都要独占访问列存储。把失效放在交出可变
/// 引用之前，避免各查询入口重复记账。类型化访问和并行写入都不推进 revision。
#[derive(Default)]
pub(super) struct Archetypes {
    storage: Vec<Archetype>,
    clean_hash: OnceLock<u64>,
}

impl Deref for Archetypes {
    type Target = Vec<Archetype>;

    fn deref(&self) -> &Self::Target {
        &self.storage
    }
}

impl DerefMut for Archetypes {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.clean_hash.take();
        &mut self.storage
    }
}

pub(super) enum HashFields {
    Typed(Vec<&'static str>),
    F32(Arc<ComponentSchema>),
}

thread_local! {
    /// 按 `EntityId` 排序的实体行号缓存。`state_hash` 每帧都跑，稳态帧要为这点
    /// 排序再申请一条向量的话，热路径分配门禁就永远过不去；复用同一条 scratch
    /// 不改变输出（排序后才消费）。
    static SORTED_ROWS: std::cell::RefCell<Vec<(u64, u32, u32)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

impl Archetype {
    pub(super) fn hash_layout(&self) -> &[(super::ComponentId, HashFields)] {
        let layout = self.hash_layout.get_or_init(|| {
            self.columns
                .iter()
                .map(|(component, column)| {
                    let fields = match column.f32_schema() {
                        Some(schema) => HashFields::F32(Arc::clone(schema)),
                        None => HashFields::Typed(column.state_field_names()),
                    };
                    (*component, fields)
                })
                .collect()
        });
        // 并行写视图可暂时取走部分列。提取前已记下完整布局，归还后无需重建。
        debug_assert!(layout.len() >= self.columns.len());
        layout
    }
}

impl World {
    pub fn state_hash(&self) -> u64 {
        if let Some(&hash) = self.archetypes.clean_hash.get() {
            return hash;
        }
        // 外部列允许通过共享引用改变值。只凭组件 ID 或字段名无法证明列由世界独占。
        // 对这类世界每次重算，并保留并发只读调用各自的观察结果。
        let cacheable = self.archetypes.iter().all(|arch| {
            arch.entities.is_empty()
                || arch
                    .columns
                    .values()
                    .all(|column| super::registry::is_value_column(column.as_ref().type_id()))
        });
        if cacheable {
            *self
                .archetypes
                .clean_hash
                .get_or_init(|| self.compute_state_hash())
        } else {
            self.compute_state_hash()
        }
    }

    fn compute_state_hash(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        // 相同局部场景置于不同分区会命中不同的持久对象。空偏移没有额外状态。
        if self.origin != crate::WorldCell::ZERO {
            mix(&mut hash, 0x58474343454c4c);
            mix(&mut hash, self.origin.x as u64);
            mix(&mut hash, self.origin.z as u64);
        }
        // 以下持着 `SORTED_ROWS` 的借用，禁止在哈希路径里回调 `state_hash`
        // （树内没有任何组件实现会在 `get_field` / `hash_into` 里碰 `World`）。
        SORTED_ROWS.with(|slot| {
            let mut entities = slot.borrow_mut();
            entities.clear();
            entities.extend(
                self.metas
                    .iter()
                    .filter(|meta| meta.alive)
                    .map(|meta| (meta.id.raw(), meta.archetype, meta.row)),
            );
            // 实体 ID 唯一，无需为相同键保序或申请稳定排序的临时缓冲。
            entities.sort_unstable_by_key(|(id, _, _)| *id);

            for &(id, archetype, row) in entities.iter() {
                mix(&mut hash, id);
                let Some(arch) = self.archetypes.get(archetype as usize) else {
                    continue;
                };
                for (component, names) in arch.hash_layout() {
                    let Some(column) = arch.columns.get(component) else {
                        continue;
                    };
                    mix(&mut hash, u64::from(component.0));
                    let mut mix_field = |name: &str| {
                        mix_str(&mut hash, name);
                        column.hash_field_into(row as usize, name, &mut hash);
                    };
                    match names {
                        HashFields::Typed(names) => names.iter().for_each(|name| mix_field(name)),
                        HashFields::F32(schema) => {
                            schema
                                .fields
                                .iter()
                                .for_each(|field| mix_field(&field.name));
                        }
                    }
                }
            }
        });
        hash
    }
}

fn mix(hash: &mut u64, value: u64) {
    *hash ^= value;
    *hash = hash.wrapping_mul(0x100_0000_01b3);
}

fn mix_str(hash: &mut u64, value: &str) {
    mix(hash, value.len() as u64);
    for byte in value.bytes() {
        mix(hash, u64::from(byte));
    }
}
