//! 瞬时射线查询入口：物理系统在宿主阶段前装入句柄，脚本在宿主阶段同步查询。
//!
//! 射线查询不属于持久世界状态，也不进 `WorldData` / 快照 / `state_hash`；
//! 句柄只借用当前物理后端的只读查询管道，恢复世界或快照时必须清掉，避免旧场景的
//! 碰撞体句柄漏进新场景。`xgc-world` 不依赖 Rapier，具体实现由物理系统注入。

use std::fmt;
use std::sync::Arc;

use xgc_base::EntityId;

use crate::World;

/// 一条射线查询。方向允许未归一化，由实现归一化并拒绝退化方向。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RaycastQuery {
    pub origin: [f32; 3],
    pub direction: [f32; 3],
    pub max_distance: f32,
    /// 跳过该实体自己的物理刚体（没有刚体时不额外排除）。
    pub exclude_entity: Option<EntityId>,
    /// 只命中这些层位（成员位掩码，不看碰撞矩阵）；`None` 表示不过滤。
    pub layer_mask: Option<u32>,
}

/// 一次命中的世界坐标与所属实体。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RaycastHit {
    pub entity: Option<EntityId>,
    pub distance: f32,
    pub point: [f32; 3],
    pub normal: [f32; 3],
    pub is_sensor: bool,
}

/// 物理后端提供的同步只读射线查询。
pub trait RaycastProvider: Send + Sync {
    fn raycast(&self, query: &RaycastQuery) -> Option<RaycastHit>;
}

/// 可克隆的查询句柄；未安装后端时为空，调用方按未命中处理。
#[derive(Clone, Default)]
pub struct RaycastHandle(Option<Arc<dyn RaycastProvider>>);

impl RaycastHandle {
    pub fn new(provider: Arc<dyn RaycastProvider>) -> Self {
        Self(Some(provider))
    }

    pub fn is_available(&self) -> bool {
        self.0.is_some()
    }

    pub fn raycast(&self, query: &RaycastQuery) -> Option<RaycastHit> {
        self.0.as_ref()?.raycast(query)
    }
}

impl fmt::Debug for RaycastHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RaycastHandle")
            .field("available", &self.is_available())
            .finish()
    }
}

impl World {
    /// 物理系统在完成固定步后装入当前查询句柄；这是瞬态引用，不参与哈希与存档。
    pub fn set_raycast_handle(&mut self, handle: RaycastHandle) {
        self.raycast_handle = handle;
    }

    pub fn clear_raycast_handle(&mut self) {
        self.raycast_handle = RaycastHandle::default();
    }

    pub fn raycast_handle(&self) -> RaycastHandle {
        self.raycast_handle.clone()
    }

    /// 走已安装后端直接查询；没有物理后端时返回 `None`。
    pub fn raycast(&self, query: &RaycastQuery) -> Option<RaycastHit> {
        self.raycast_handle.raycast(query)
    }
}
