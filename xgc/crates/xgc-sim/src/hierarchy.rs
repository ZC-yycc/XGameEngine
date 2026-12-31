use std::collections::HashMap;

use xgc_base::{EntityId, EntityKey};
use xgc_world::{Component, GlobalTransform, Parent, Transform, World};

use crate::{System, SystemAccess};

/// 按父链合成全局变换。父实体没有全局变换时按根处理，环和依赖环的实体保留原值。
#[derive(Default)]
pub struct HierarchySystem {
    #[cfg(test)]
    rebuild_count: usize,
    nodes: Vec<HierarchyNode>,
    node_ids: Vec<EntityId>,
    /// 分开缓存位置与旋转 / 缩放：稳态只移动位置时传播不必把每个节点的旋转缩放也读进缓存。
    positions: Vec<[f32; 3]>,
    rotation_scales: Vec<RotationScale>,
    indices: HashMap<EntityId, usize>,
    children: Vec<Children>,
    /// 紧凑的父索引表：`(节点下标, 父下标)`；父下标 `u32::MAX` 表示根。
    parent_first: Vec<(u32, u32)>,
    write_order: Vec<(EntityKey, u32)>,
    globals: Vec<GlobalTransform>,
    /// 每个节点本轮是否需要重算世界旋转 / 缩放。只移动位置时子树可跳过四元数复合与归一化。
    rotation_scale_dirty: Vec<bool>,
    /// 上次完整收集时的世界层级代际；相同即可走只读局部变换的稳态路径。
    hierarchy_epoch: Option<u64>,
    /// 复用世界侧脏 key 列表的缓冲，避免每帧分配。
    transform_dirty_keys: Vec<EntityKey>,
}

#[derive(PartialEq, Eq)]
struct HierarchyNode {
    key: EntityKey,
    /// `u64::MAX` 是坏数据哨兵，合法持久 ID 不会取到，避免父节点字段膨胀成 16 字节。
    parent: EntityId,
}

const NO_PARENT: EntityId = EntityId::from_raw(u64::MAX);
const NO_PARENT_INDEX: u32 = u32::MAX;

#[derive(Clone, Copy, Default)]
struct RotationScale {
    rotation: [f32; 4],
    scale: [f32; 3],
}

#[derive(Default)]
struct Children {
    first: Option<usize>,
    next: Option<usize>,
}

impl HierarchySystem {
    fn gather(&mut self, world: &World) -> bool {
        let mut topology_changed = false;
        let nodes = &mut self.nodes;
        let node_ids = &mut self.node_ids;
        let positions = &mut self.positions;
        let rotation_scales = &mut self.rotation_scales;
        let dirty = &mut self.rotation_scale_dirty;
        let mut gathered = 0;
        world.for_each_hierarchy_input(|key, parent, local| {
            let topology = HierarchyNode {
                key,
                parent: parent.map_or(NO_PARENT, |parent| parent.entity),
            };
            let index = gathered;
            gathered += 1;
            let local = local.copied().unwrap_or_default();
            // 类型化可变访问不会推进 revision，必须读取当帧 Parent 才能确认拓扑可复用。
            let topology_changed_here = match nodes.get_mut(index) {
                Some(node) if *node == topology => false,
                Some(node) => {
                    *node = topology;
                    topology_changed = true;
                    true
                }
                None => {
                    nodes.push(topology);
                    topology_changed = true;
                    true
                }
            };
            if topology_changed_here {
                // archetype 行一定存活；只有拓扑变化才查持久 ID，稳态 gather 不碰实体元数据。
                let id = world
                    .entity(key)
                    .expect("archetype 中的实体必须存活且 key 与元数据一致");
                match node_ids.get_mut(index) {
                    Some(slot) => *slot = id,
                    None => node_ids.push(id),
                }
            }
            // 位置每帧都参与位置传播；只在位模式变化时刷新缓存，稳态不产生写流量。
            match positions.get_mut(index) {
                Some(previous) => {
                    if bits_differ3(*previous, local.position) {
                        *previous = local.position;
                    }
                }
                None => positions.push(local.position),
            }
            // 旋转 / 缩放用位模式比较，NaN 与负零也必须被识别为变化才能保持写回位模式。
            let rotation_scale_changed = match rotation_scales.get_mut(index) {
                Some(previous) => {
                    let changed = bits_differ4(previous.rotation, local.rotation)
                        || bits_differ3(previous.scale, local.scale);
                    if changed {
                        previous.rotation = local.rotation;
                        previous.scale = local.scale;
                    }
                    changed
                }
                None => {
                    rotation_scales.push(RotationScale {
                        rotation: local.rotation,
                        scale: local.scale,
                    });
                    true
                }
            };
            if let Some(slot) = dirty.get_mut(index) {
                *slot = rotation_scale_changed;
            } else {
                dirty.push(rotation_scale_changed);
            }
        });
        topology_changed |= nodes.len() != gathered;
        nodes.truncate(gathered);
        node_ids.truncate(gathered);
        positions.truncate(gathered);
        rotation_scales.truncate(gathered);
        dirty.truncate(gathered);
        topology_changed
    }

    /// 只刷新被 `get_mut` / 反射写入登记过的实体局部变换，其余节点缓存直接复用。
    fn gather_dirty(&mut self, world: &World, keys: &[EntityKey]) {
        self.rotation_scale_dirty.fill(false);
        for &key in keys {
            let Some(id) = world.entity(key) else {
                continue;
            };
            let Some(&index) = self.indices.get(&id) else {
                continue;
            };
            if index >= self.nodes.len() {
                continue;
            }
            let local = world.get::<Transform>(key).copied().unwrap_or_default();
            if bits_differ3(self.positions[index], local.position) {
                self.positions[index] = local.position;
            }
            let rotation_scale_changed =
                bits_differ4(self.rotation_scales[index].rotation, local.rotation)
                    || bits_differ3(self.rotation_scales[index].scale, local.scale);
            if rotation_scale_changed {
                self.rotation_scales[index] = RotationScale {
                    rotation: local.rotation,
                    scale: local.scale,
                };
                self.rotation_scale_dirty[index] = true;
            }
        }
    }

    /// 拓扑 / Parent 均未变时只比较局部变换缓存；数量不一致返回 false 交给完整收集。
    fn gather_fast(&mut self, world: &World) -> bool {
        let nodes_len = self.nodes.len();
        let mut gathered = 0usize;
        let mut overflow = false;
        let positions = &mut self.positions;
        let rotation_scales = &mut self.rotation_scales;
        let dirty = &mut self.rotation_scale_dirty;
        world.for_each_hierarchy_local(|local| {
            if overflow {
                return;
            }
            let index = gathered;
            if index >= nodes_len {
                overflow = true;
                return;
            }
            gathered += 1;
            let local = local.copied().unwrap_or_default();
            match positions.get_mut(index) {
                Some(previous) => {
                    if bits_differ3(*previous, local.position) {
                        *previous = local.position;
                    }
                }
                None => {
                    overflow = true;
                    return;
                }
            }
            let rotation_scale_changed = match rotation_scales.get_mut(index) {
                Some(previous) => {
                    let changed = bits_differ4(previous.rotation, local.rotation)
                        || bits_differ3(previous.scale, local.scale);
                    if changed {
                        previous.rotation = local.rotation;
                        previous.scale = local.scale;
                    }
                    changed
                }
                None => {
                    overflow = true;
                    return;
                }
            };
            match dirty.get_mut(index) {
                Some(slot) => *slot = rotation_scale_changed,
                None => overflow = true,
            }
        });
        !overflow && gathered == nodes_len
    }

    fn rebuild_topology(&mut self) {
        #[cfg(test)]
        {
            self.rebuild_count += 1;
        }
        self.parent_first.clear();
        self.globals
            .resize(self.nodes.len(), GlobalTransform::default());
        self.rotation_scale_dirty.resize(self.nodes.len(), true);
        self.rotation_scale_dirty.fill(true);
        if self.nodes.is_empty() {
            return;
        }

        self.indices.clear();
        self.indices.extend(
            self.node_ids
                .iter()
                .enumerate()
                .map(|(index, &id)| (id, index)),
        );
        self.children.clear();
        self.children
            .resize_with(self.nodes.len(), Children::default);
        for (index, node) in self.nodes.iter().enumerate() {
            if let Some(&parent) = self.indices.get(&node.parent) {
                self.children[index].next = self.children[parent].first;
                self.children[parent].first = Some(index);
            } else {
                // 父节点缺全局变换 / 不在本系统中时按根处理。
                self.parent_first.push((index as u32, NO_PARENT_INDEX));
            }
        }

        // 以同一缓冲作为队列和传播顺序，从根出发不会进入环或依赖环的分支。
        let mut cursor = 0;
        while let Some(&(parent, _)) = self.parent_first.get(cursor) {
            let mut child = self.children[parent as usize].first;
            while let Some(index) = child {
                self.parent_first.push((index as u32, parent));
                child = self.children[index].next;
            }
            cursor += 1;
        }
    }

    fn prepare_write_order(&mut self) {
        self.write_order.clear();
        self.write_order.extend(
            self.parent_first
                .iter()
                .map(|&(index, _)| (self.nodes[index as usize].key, index)),
        );
        // 每次写入都会推进修订号，按持久 ID 写回才能让完整快照可重放。
        self.write_order
            .sort_unstable_by_key(|&(_, index)| self.node_ids[index as usize]);
    }

    fn propagate(&mut self) {
        for &(index, parent) in &self.parent_first {
            let index = index as usize;
            let position = self.positions[index];
            if parent == NO_PARENT_INDEX {
                let rotation_scale = self.rotation_scales[index];
                let local = Transform {
                    position,
                    rotation: rotation_scale.rotation,
                    scale: rotation_scale.scale,
                };
                self.globals[index] = GlobalTransform::from_local(&local);
                continue;
            }
            let parent = parent as usize;
            let recompute = self.rotation_scale_dirty[index] || self.rotation_scale_dirty[parent];
            if recompute {
                self.rotation_scale_dirty[index] = true;
                let rotation_scale = self.rotation_scales[index];
                let local = Transform {
                    position,
                    rotation: rotation_scale.rotation,
                    scale: rotation_scale.scale,
                };
                self.globals[index] = GlobalTransform::compose(&self.globals[parent], &local);
            } else {
                self.globals[index].position =
                    GlobalTransform::compose_position(&self.globals[parent], position);
            }
        }
    }

    /// 从场景文件建立编辑基线时，只按父链重建派生值。不得推进修订号、消费模拟脏标记
    /// 或运行固定步。快照恢复和历史撤销需要保留原值，不走这个入口。
    pub fn refresh_scene_globals(world: &mut World) {
        let mut hierarchy = Self::default();
        hierarchy.gather(world);
        hierarchy.rebuild_topology();
        hierarchy.propagate();
        for &(index, _) in &hierarchy.parent_first {
            let index = index as usize;
            let node = &hierarchy.nodes[index];
            // 独立相机等实体可能只存世界位姿。没有局部变换和层级关系就没有派生依据。
            if node.parent == NO_PARENT
                && hierarchy.children[index].first.is_none()
                && !world.has::<Transform>(node.key)
            {
                continue;
            }
            *world
                .get_mut::<GlobalTransform>(node.key)
                .expect("层级收集后实体布局未变") = hierarchy.globals[index];
        }
    }
}

impl System for HierarchySystem {
    fn name(&self) -> &'static str {
        "hierarchy"
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            reads: vec![Parent::ID, Transform::ID],
            writes: vec![GlobalTransform::ID],
        }
    }

    fn run(&mut self, world: &mut World, _dt: f32) {
        let all_dirty = world.take_hierarchy_transform_dirty(&mut self.transform_dirty_keys);
        if world.try_write_root_globals() {
            // 再进入父链传播时须重读所有局部值，即使两次拓扑恰好相同。
            self.hierarchy_epoch = None;
            return;
        }
        let dirty_keys = std::mem::take(&mut self.transform_dirty_keys);
        let epoch = world.hierarchy_epoch();
        let topology_changed = if self.hierarchy_epoch != Some(epoch) {
            let changed = self.gather(world);
            let rebuild = changed || self.hierarchy_epoch.is_none();
            self.hierarchy_epoch = Some(epoch);
            rebuild
        } else if all_dirty {
            // 快速收集成功说明实体、父链均未变化。慢路径才返回是否需要重建。
            !self.gather_fast(world) && self.gather(world)
        } else {
            self.gather_dirty(world, &dirty_keys);
            false
        };
        self.transform_dirty_keys = dirty_keys;
        if topology_changed {
            self.rebuild_topology();
            self.prepare_write_order();
        }
        self.propagate();
        world.write_hierarchy_globals(
            self.write_order
                .iter()
                .map(|&(key, index)| (key, &self.globals[index as usize])),
        );
    }
}

#[inline]
fn bits_differ3(a: [f32; 3], b: [f32; 3]) -> bool {
    (a[0].to_bits() ^ b[0].to_bits())
        | (a[1].to_bits() ^ b[1].to_bits())
        | (a[2].to_bits() ^ b[2].to_bits())
        != 0
}

#[inline]
fn bits_differ4(a: [f32; 4], b: [f32; 4]) -> bool {
    (a[0].to_bits() ^ b[0].to_bits())
        | (a[1].to_bits() ^ b[1].to_bits())
        | (a[2].to_bits() ^ b[2].to_bits())
        | (a[3].to_bits() ^ b[3].to_bits())
        != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulk_motion_keeps_topology_but_reparenting_rebuilds_it() {
        let mut world = World::new();
        let root = world.spawn((Transform::default(), GlobalTransform::default()));
        let other = world.spawn((Transform::default(), GlobalTransform::default()));
        let child = world.spawn((
            Transform {
                position: [2., 0., 0.],
                ..Default::default()
            },
            GlobalTransform::default(),
            Parent {
                entity: world.entity(root).unwrap(),
            },
        ));
        let mut hierarchy = HierarchySystem::default();
        hierarchy.run(&mut world, 0.);
        assert_eq!(hierarchy.rebuild_count, 1);
        world.for_each_mut::<Transform>(|key, t| {
            if key == root {
                t.position[0] = 4.;
                t.scale[0] = 2.;
            }
        });
        hierarchy.run(&mut world, 0.);
        assert_eq!(world.get::<GlobalTransform>(child).unwrap().position[0], 8.);
        assert_eq!(hierarchy.rebuild_count, 1, "整列移动和缩放无需重建父链");
        world.get_mut::<Parent>(child).unwrap().entity = world.entity(other).unwrap();
        hierarchy.run(&mut world, 0.);
        assert_eq!(world.get::<GlobalTransform>(child).unwrap().position[0], 2.);
        assert_eq!(hierarchy.rebuild_count, 2);
    }
}
