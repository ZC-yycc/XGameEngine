//! 变换首次写入时在已访问的实体元数据上记录轮次。
//! 换代会清标记，队列保留两代各自的完整键和首次写入顺序。

use super::EntityMeta;
use xgc_base::EntityKey;

#[derive(Default)]
pub(super) struct TransformDirty {
    round: u16,
    keys: Vec<EntityKey>,
}

impl TransformDirty {
    // 调用方已核对代际，过期键不能占住新实体的标记。零表示未登记。
    #[inline]
    pub(super) fn mark(&mut self, key: EntityKey, meta: &mut EntityMeta) {
        let stamp = self.round + 1;
        if meta.transform_stamp != stamp {
            meta.transform_stamp = stamp;
            self.keys.push(key);
        }
    }

    pub(super) fn take(&mut self, metas: &mut [EntityMeta], out: &mut Vec<EntityKey>) {
        out.clear();
        if self.keys.is_empty() {
            return;
        }
        std::mem::swap(out, &mut self.keys);
        // 标记有 65,535 个非零值。每轮结束清同一余数的槽位，任意连续
        // 65,535 轮内每个槽位至少清一次，旧标记不可能在回绕时误中。
        // 17.5 万实体每轮仅触及 2 或 3 个槽位，不需要在回绕帧遍历整个世界。
        const PERIOD: usize = u16::MAX as usize;
        let mut i = self.round as usize;
        while i < metas.len() {
            metas[i].transform_stamp = 0;
            i += PERIOD;
        }
        self.round = (self.round + 1) % u16::MAX;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Transform, World};

    #[test]
    fn sparse_touch_survives_all_marker_values() {
        assert_eq!(std::mem::size_of::<EntityMeta>(), 32);
        let mut world = World::new();
        let active = world.spawn((Transform::default(),));
        let rare = world.spawn((Transform::default(),));
        let mut dirty = Vec::new();
        for round in 0..=u16::MAX {
            for _ in 0..2 {
                world.get_mut::<Transform>(active).unwrap();
                if round == 0 || round == u16::MAX {
                    world.get_mut::<Transform>(rare).unwrap();
                }
            }
            assert!(!world.take_hierarchy_transform_dirty(&mut dirty));
            if round == 0 || round == u16::MAX {
                assert_eq!(dirty, [active, rare]);
            } else {
                assert_eq!(dirty, [active]);
            }
            assert!(!world.take_hierarchy_transform_dirty(&mut dirty));
            assert!(dirty.is_empty());
        }
    }
}
