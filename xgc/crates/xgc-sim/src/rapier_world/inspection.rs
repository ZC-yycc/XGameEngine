//! 暂停后从同一个后端读取形状和当前有效对。查询不执行 prepare，不重建物理世界。
use super::{ColliderSnapshot, RapierPhysicsSystem, RapierWorld};
use rapier3d::prelude::{ColliderHandle, RigidBodyHandle};
use std::collections::HashSet;
use xgc_base::{EntityId, EntityKey};
use xgc_world::World;

pub struct CollisionSample {
    pub collider: ColliderSnapshot,
    /// 当前重叠的触发器或有活跃接触的实体，按持久 ID 排序。
    pub peers: Vec<(EntityId, ColliderSnapshot)>,
}

impl crate::Simulation {
    /// 切场会替换整个调度。只查询本场景现有系统，第一步之前不返回虚构的空样本。
    pub fn collision_sample(&self, entity: EntityId) -> Option<CollisionSample> {
        let system = self.schedule().system::<RapierPhysicsSystem>()?;
        let physics = system.world.lock().unwrap_or_else(|p| p.into_inner());
        physics.inspect(self.world(), entity)
    }
}

#[derive(Clone, Copy)]
struct Link {
    id: EntityId,
    key: EntityKey,
    collider: ColliderHandle,
    body: RigidBodyHandle,
    character: bool,
}

impl RapierWorld {
    fn inspect(&self, world: &World, entity: EntityId) -> Option<CollisionSample> {
        if !self.pipeline_initialized {
            return None;
        }
        // 不能只比实体 ID。脚本可以在求解结束后删除实体或换代，旧接触不应指向新句柄。
        let links = || {
            self.links
                .iter()
                .map(|l| Link {
                    id: l.entity,
                    key: l.key,
                    collider: l.collider,
                    body: l.body,
                    character: false,
                })
                .chain(self.slopes.iter().map(|l| Link {
                    id: l.entity,
                    key: l.key,
                    collider: l.collider,
                    body: l.body,
                    character: false,
                }))
                .chain(self.characters.iter().map(|l| Link {
                    id: l.entity,
                    key: l.key,
                    collider: l.collider,
                    body: l.body,
                    character: true,
                }))
        };
        let current = |link: &Link| world.entity(link.key) == Some(link.id);
        let selected = links().find(|l| l.id == entity && current(l))?;
        let snapshot = |link: Link| {
            let collider = &self.colliders[link.collider];
            // 角色移动发生在窄相之后。胶囊按移动后的刚体位姿查询传感器，碰撞器缓存可能仍是上一步的。
            let pose = if link.character {
                *self.bodies[link.body].position()
            } else {
                *collider.position()
            };
            ColliderSnapshot::checked(collider.shared_shape().clone(), pose, collider.is_sensor())
                .ok()
        };
        let mut active = HashSet::new();
        let handle = selected.collider;
        if !selected.character {
            for (a, b, hit) in self.narrow_phase.intersection_pairs_with(handle) {
                if hit {
                    active.insert(if handle == a { b } else { a });
                }
            }
            for pair in self.narrow_phase.contact_pairs_with(handle) {
                if pair.has_any_active_contact {
                    active.insert(if pair.collider1 == handle {
                        pair.collider2
                    } else {
                        pair.collider1
                    });
                }
            }
        }
        // KCC 只发布自己扫掠后的传感器对。不能把角色与地面的探测或移动前窄相混进来。
        let mut peers = Vec::new();
        for other in links().filter(|l| l.id != entity) {
            let matched = if selected.character || other.character {
                let pair = (entity.min(other.id).raw(), entity.max(other.id).raw());
                self.sensor_previous.binary_search(&pair).is_ok()
            } else {
                active.contains(&other.collider)
            };
            if matched && current(&other) {
                peers.push((other.id, snapshot(other)?));
            }
        }
        peers.sort_unstable_by_key(|p| p.0);
        Some(CollisionSample {
            collider: snapshot(selected)?,
            peers,
        })
    }
}
