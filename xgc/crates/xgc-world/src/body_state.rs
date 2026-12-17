//! 物理刚体运动状态的瞬态入口与读档恢复队列。
//!
//! 与 `raycast` 同理：`xgc-world` 不依赖 Rapier，具体后端由物理系统注入。存档需要
//! 读回动态体的线速度 / 角速度，也需要在下一物理步前把求解器里的旧位姿与速度
//! 替换成存档值 —— 这些都不进 `WorldData` / 快照 / `state_hash`，恢复世界或快照
//! 时清空句柄与待恢复队列，避免把旧场景的刚体状态带进新场景。

use std::fmt;
use std::sync::Arc;

use xgc_base::{EntityId, EntityKey};

use crate::{Transform, World};

/// 一个刚体当前的线速度与角速度（世界空间）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyMotionState {
    pub linear: [f32; 3],
    pub angular: [f32; 3],
}

/// 物理后端提供的同步只读运动状态查询。
pub trait BodyMotionProvider: Send + Sync {
    /// 没有普通刚体（或没有该实体）时返回 `None`；角色实体由脚本侧从 ECS 速度读取。
    fn body_motion(&self, entity: EntityId) -> Option<BodyMotionState>;
}

/// 可克隆的运动状态查询句柄；未安装后端时为空。
#[derive(Clone, Default)]
pub struct BodyMotionHandle(Option<Arc<dyn BodyMotionProvider>>);

impl BodyMotionHandle {
    pub fn new(provider: Arc<dyn BodyMotionProvider>) -> Self {
        Self(Some(provider))
    }

    pub fn is_available(&self) -> bool {
        self.0.is_some()
    }

    pub fn body_motion(&self, entity: EntityId) -> Option<BodyMotionState> {
        self.0.as_ref()?.body_motion(entity)
    }
}

impl fmt::Debug for BodyMotionHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BodyMotionHandle")
            .field("available", &self.is_available())
            .finish()
    }
}

/// 读档后在下一物理步前要写进求解器的刚体状态。
///
/// 记录实体句柄代际：实体在物理步前被销毁或换代时，旧恢复请求不能落到新刚体上。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyRestore {
    pub entity: EntityId,
    pub key: EntityKey,
    /// 套用存档时已经算好的世界位姿。
    ///
    /// 不能等下一物理步再从 ECS 重算：默认调度里 `VelocitySystem` 在 `RapierPhysicsSystem`
    /// 之前先把 `position += linear * dt` 写进 Transform，动态体的 ECS 位姿会先被
    /// 存档速度推进一帧，恢复到求解器的位置就会多滑一个固定步。
    pub transform: Transform,
    pub linear: [f32; 3],
    pub angular: [f32; 3],
}

impl World {
    /// 物理系统在完成固定步后装入当前运动状态句柄；瞬态，不参与哈希与存档。
    pub fn set_body_motion_handle(&mut self, handle: BodyMotionHandle) {
        self.body_motion_handle = handle;
    }

    pub fn clear_body_motion_handle(&mut self) {
        self.body_motion_handle = BodyMotionHandle::default();
    }

    pub fn body_motion_handle(&self) -> BodyMotionHandle {
        self.body_motion_handle.clone()
    }

    /// 走已安装后端查询刚体速度；没有物理后端时返回 `None`。
    pub fn body_motion(&self, entity: EntityId) -> Option<BodyMotionState> {
        self.body_motion_handle.body_motion(entity)
    }

    /// 宿主套用存档后登记：下一物理步在求解前把求解器刚体传送到存档世界位姿，
    /// 并写入存档的线速度 / 角速度。只对现存实体入队。
    pub fn queue_body_restore(
        &mut self,
        entity: EntityId,
        transform: Transform,
        linear: [f32; 3],
        angular: [f32; 3],
    ) {
        if let Some(key) = self.key(entity) {
            self.body_restores.push(BodyRestore {
                entity,
                key,
                transform,
                linear,
                angular,
            });
        }
    }

    /// 物理后端在求解前取走恢复队列，保留缓冲供之后的步骤复用。
    pub fn drain_body_restores(&mut self) -> impl Iterator<Item = BodyRestore> + '_ {
        self.body_restores.drain(..)
    }
}
