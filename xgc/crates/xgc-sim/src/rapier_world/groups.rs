//! 已建碰撞体只更新分组，保留正在求解的刚体、速度和句柄。

use rapier3d::prelude::{Group, InteractionGroups};
use xgc_world::World;

use super::RapierWorld;

impl RapierWorld {
    pub(super) fn sync_collision_groups(&mut self, world: &World) -> bool {
        let mut changed = false;
        // 射线层掩码只看实体所属层与调用方掩码，不看碰撞矩阵；因此未启用过滤时
        // 也要把每帧层号同步到映射表。这里只更新普通数值字段，不碰碰撞分组。
        let layers_present = world.count::<xgc_world::CollisionLayer>() != 0;
        if layers_present || self.layers_present {
            for link in &mut self.links {
                link.layer = world.collision_layer(link.key).raw();
            }
            for link in &mut self.characters {
                link.layer = world.collision_layer(link.key).raw();
            }
            for link in &mut self.slopes {
                link.layer = world.collision_layer(link.key).raw();
            }
        }
        self.layers_present = layers_present;
        let masks = world.collision_masks();
        let filtered = !masks.all_enabled();
        if !filtered && !self.filtered {
            return false;
        }
        self.filtered = filtered;
        let handles = self
            .links
            .iter()
            .map(|link| (link.key, link.collider))
            .chain(self.characters.iter().map(|link| (link.key, link.collider)))
            .chain(self.slopes.iter().map(|link| (link.key, link.collider)));
        for (key, handle) in handles {
            let groups = if filtered {
                let layer = world.collision_layer(key);
                InteractionGroups::new(
                    Group::from_bits_truncate(layer.member()),
                    Group::from_bits_truncate(masks.mask(layer)),
                )
            } else {
                InteractionGroups::all()
            };
            // QueryFilter 在查询时读取 collider flags，分组变化无须重建 BVH。
            if self.colliders[handle].collision_groups() != groups {
                self.colliders[handle].set_collision_groups(groups);
                changed = true;
            }
        }
        changed
    }
}
