//! 刚体运动状态查询与读档恢复：存档读写要看到求解器里的真实速度，也要把
//! 读档位姿送回求解器（ECS 的 Transform 在动态体上每步会被回写覆盖）。

use std::sync::{Arc, Mutex};

use rapier3d::na::Vector3;
use xgc_base::EntityId;
use xgc_world::World;
use xgc_world::{BodyMotionProvider, BodyMotionState};

use super::bodies::isometry;
use super::RapierWorld;

impl RapierWorld {
    pub(super) fn body_motion_of(&self, entity: EntityId) -> Option<BodyMotionState> {
        let signatures = self.built_signature.as_deref()?;
        let index = signatures
            .binary_search_by_key(&entity.raw(), |signature| signature.0)
            .ok()?;
        let link = self.links.get(index)?;
        if link.entity != entity {
            return None;
        }
        let body = self.bodies.get(link.body)?;
        let linear = body.linvel();
        let angular = body.angvel();
        Some(BodyMotionState {
            linear: [linear.x, linear.y, linear.z],
            angular: [angular.x, angular.y, angular.z],
        })
    }

    /// 物理步在求解前排空读档恢复队列：用套档时算好的存档世界位姿传送刚体，
    /// 再写回存档速度。句柄换代或已删除的请求直接丢弃，不能落到新刚体上。
    pub(super) fn restore_bodies(&mut self, world: &mut World) {
        let restores: Vec<_> = world.drain_body_restores().collect();
        if restores.is_empty() {
            return;
        }
        let signatures = self.built_signature.as_deref().unwrap_or_default();
        for restore in restores {
            let Ok(index) =
                signatures.binary_search_by_key(&restore.entity.raw(), |signature| signature.0)
            else {
                continue;
            };
            let link = self.links[index];
            if link.key != restore.key {
                continue;
            }
            if let Some(body) = self.bodies.get_mut(link.body) {
                body.set_position(isometry(&restore.transform), true);
                body.set_linvel(Vector3::from(restore.linear), true);
                body.set_angvel(Vector3::from(restore.angular), true);
            }
        }
    }
}

pub(super) struct RapierMotionProvider {
    world: Arc<Mutex<RapierWorld>>,
}

impl RapierMotionProvider {
    pub(super) fn new(world: Arc<Mutex<RapierWorld>>) -> Self {
        Self { world }
    }
}

impl BodyMotionProvider for RapierMotionProvider {
    fn body_motion(&self, entity: EntityId) -> Option<BodyMotionState> {
        let guard = self
            .world
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.body_motion_of(entity)
    }
}
