//! 脚本宿主与刚体固定步之间的瞬态输入，不进世界数据、快照或状态哈希。

use xgc_base::{EntityId, EntityKey};

use crate::World;

/// 未配置项目重力时的默认值；物理求解与脚本 `gravity()` 读同一份常量。
pub const DEFAULT_GRAVITY: [f32; 3] = [0.0, -9.81, 0.0];

/// 脚本登记的刚体冲量类操作，按调用顺序在下一物理固定步求解前消费。
///
/// 和速度写入一样记录实体句柄代际：实体在提交前被销毁或槽位换代时，
/// 旧操作不会落到新接过槽位的刚体上。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PhysicsInput {
    Force([f32; 3]),
    Impulse([f32; 3]),
    Torque([f32; 3]),
}

impl World {
    /// 脚本批次提交后按调用顺序交给下一固定步。记录句柄代际，避免已换代的刚体收到旧输入。
    pub fn queue_body_velocity(&mut self, entity: EntityId, linear: [f32; 3]) {
        if let Some(key) = self.key(entity) {
            self.body_velocities.push((entity, key, linear));
        }
    }

    /// 物理后端在求解前取走本批输入，保留缓冲供之后的步骤复用。
    pub fn drain_body_velocities(
        &mut self,
    ) -> impl Iterator<Item = (EntityId, EntityKey, [f32; 3])> + '_ {
        self.body_velocities.drain(..)
    }

    /// 登记一次性力 / 冲量 / 力矩；没有刚体的实体不接收，句柄代际随队列保存。
    pub fn queue_physics_input(&mut self, entity: EntityId, input: PhysicsInput) {
        if let Some(key) = self.key(entity) {
            self.physics_inputs.push((entity, key, input));
        }
    }

    /// 物理后端在求解前取走本批输入，保留缓冲供之后的步骤复用。
    pub fn drain_physics_inputs(
        &mut self,
    ) -> impl Iterator<Item = (EntityId, EntityKey, PhysicsInput)> + '_ {
        self.physics_inputs.drain(..)
    }

    /// 脚本登记的一次性角色位移；下一物理固定步由 KCC 消费，不经过速度积分。
    ///
    /// 旧脚本 `character_move` 语义是「按米位移、不加重力」，若改写成速度会在
    /// 腾空时多出重力加速度、向下位移被着地清掉。这里保存与速度/力同级的瞬态
    /// 输入，同样带实体句柄代际，换代后的实体不接收旧位移。
    pub fn queue_character_move(&mut self, entity: EntityId, displacement: [f32; 3]) {
        if let Some(key) = self.key(entity) {
            self.character_moves.push((entity, key, displacement));
        }
    }

    /// 物理后端在角色推进前取走本批位移，保留缓冲供之后的步骤复用。
    pub fn drain_character_moves(
        &mut self,
    ) -> impl Iterator<Item = (EntityId, EntityKey, [f32; 3])> + '_ {
        self.character_moves.drain(..)
    }

    /// 当前播放会话的重力。它不是场景组件，切换场景 / 恢复快照会回到默认值。
    pub fn physics_gravity(&self) -> [f32; 3] {
        self.physics_gravity
    }

    pub fn set_physics_gravity(&mut self, gravity: [f32; 3]) {
        self.physics_gravity = gravity;
    }
}
