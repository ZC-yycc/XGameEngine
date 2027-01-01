//! 层级增量更新只需要同一轮中每个实体第一次被写入的顺序。
//! 两个代际可以在同一轮复用一个槽位。回收时仅清该位，队列保留各自的完整键。

use xgc_base::EntityKey;

#[derive(Default)]
pub(super) struct TransformDirty {
    words: Vec<u64>,
    keys: Vec<EntityKey>,
}

impl TransformDirty {
    pub(super) fn add_slot(&mut self, index: u32) {
        if index.is_multiple_of(64) {
            self.words.push(0);
        }
    }

    pub(super) fn reuse_slot(&mut self, index: u32) {
        self.words[index as usize / 64] &= !(1u64 << (index % 64));
    }

    // 调用方已核对代际，过期键不能占住新实体的标记。
    #[inline]
    pub(super) fn mark(&mut self, key: EntityKey) {
        let index = key.index();
        let word = &mut self.words[index as usize / 64];
        let mask = 1u64 << (index % 64);
        if *word & mask == 0 {
            *word |= mask;
            self.keys.push(key);
        }
    }

    pub(super) fn take(&mut self, out: &mut Vec<EntityKey>) {
        // 少量改动只清访问过的字。密集移动时一次顺序清空，避免回访每个实体的元数据。
        if self.keys.len() < self.words.len() {
            for key in &self.keys {
                self.words[key.index() as usize / 64] = 0;
            }
        } else {
            self.words.fill(0);
        }
        out.clear();
        std::mem::swap(out, &mut self.keys);
    }
}
