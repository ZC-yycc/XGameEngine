//! 刚体后端使用 rapier3d 0.22 和 `simd-stable`。
//!
//! 普通刚体和坡面的接触事件从同一次物理步的窄相收集，触发依赖真实形状，固体依赖
//! 活跃接触。角色有皮肤间隙，需要自己的扫掠和传感器查询，见 `character_kcc` 模块。

use std::sync::{Arc, Mutex};

use rapier3d::na::Vector3;
use rapier3d::prelude::*;

use xgc_base::{EntityId, EntityKey};
use xgc_world::{
    BodyMotionHandle, CharacterController, CollisionLayer, Component, Parent, PhysicsBody,
    PhysicsInput, RaycastHandle, RaycastHit, RaycastProvider, RaycastQuery, Slope, Transform,
    Velocity, World,
};

use crate::{System, SystemAccess};

mod bodies;
mod characters;
mod contacts;
mod explain;
mod groups;
mod inspection;
mod motion;
mod outline;
mod raycast;
mod slopes;
mod writeback;
use bodies::{isometry, world_transform, BodyLink, BodySignature};
use characters::CharacterLink;
use contacts::ContactEvents;
pub use explain::{ColliderOverlap, OverlapBody};
pub use inspection::CollisionSample;
use motion::RapierMotionProvider;
pub use outline::ColliderSnapshot;
use slopes::{SlopeEntry, SlopeLink, SlopeSignature};
use writeback::BodyWriteback;

/// 物理求解与 `Simulation` 共用固定步长。
pub const FIXED_DT: f32 = 1.0 / 60.0;

/// 一套 rapier 世界 + 实体映射。
pub struct RapierWorld {
    bodies: RigidBodySet,
    colliders: ColliderSet,
    integration: IntegrationParameters,
    pipeline: PhysicsPipeline,
    islands: IslandManager,
    broad_phase: DefaultBroadPhase,
    narrow_phase: NarrowPhase,
    query: QueryPipeline,
    ccd: CCDSolver,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    contacts: ContactEvents,
    links: Vec<BodyLink>,
    /// 是否曾见到显式 `core.layer` 组件。无层的旗舰场景不必每帧逐刚体查询默认层 0。
    layers_present: bool,
    filtered: bool,
    /// 建体时的输入签名（按 ID 排序）；第一次建表整份重建，之后按 ID 差量修补。
    ///
    /// 必须带 `EntityKey` 而不是只比数量：`Replace` / 组件增删 / 快照恢复只换代不换 ID，
    /// 数量判据不会触发重建，`BodyLink.key` 就停在过期代际——`World::get` 拒绝过期句柄，
    /// 动态体的 Transform / Velocity 回写会静默冻结（角色表 `character_signature` 同款）。
    /// 还必须带上 `PhysicsBody` 的构建参数：只比身份会让"运行期改形状 / 质量 /
    /// 传感器"静默不生效（见 [`BodySignature`]）。
    built_signature: Option<Vec<BodySignature>>,
    /// `ensure_built` 的每帧探针，跨帧复用避免热路径分配。
    body_probe: Vec<BodySignature>,
    /// 建体和运动学同步串行复用父链缓冲，深度增大时才扩容。
    body_transform_chain: Vec<Transform>,
    body_writeback: BodyWriteback,
    /// 建体表整份重建的次数（诊断口径）：同一份世界稳态下应恒为 1。
    rebuilds: u64,
    /// 建体表被增量修补的次数（诊断口径）：每次修补各算一次（同帧多处增删合并为一次）。
    body_patches: u64,
    /// 世界修订号可由快照回拨，实体行和刚体列的代际才反映建体输入是否仍然有效。
    built_epochs: (u64, u64),
    /// Rapier 的睡眠体不会自行感知世界重力改变。
    last_gravity: [f32; 3],
    characters: Vec<CharacterLink>,
    /// 角色集合的签名：变了才重建角色刚体。
    ///
    /// 必须带 `EntityKey`（index + generation）：`Replace` / 组件增删 / 快照恢复都会
    /// 让 `EntityKey` 换代而实体 ID 不变（`xgc-world` 的 `alloc_key`）。只看 ID 的话
    /// 签名不变 → 提前返回 → 角色仍指向过期句柄：`World::get` 拒绝过期代际，水平位移
    /// 会静默冻结，而旧胶囊作为幽灵碰撞体留在 rapier 里挡住别人。
    character_signature: Option<Vec<(u64, EntityKey, [u32; 4])>>,
    /// `ensure_characters` 的每帧探针，跨帧复用避免热路径分配（与 `body_probe` 同口径）。
    character_probe: Vec<(u64, EntityKey, [u32; 4])>,
    /// 角色收集阶段的临时表，跨帧复用（同样是为了热路径零分配）。
    character_entries: Vec<(u64, EntityKey, CharacterController)>,
    /// 角色阶段每帧复用的接触法线缓冲：`move_shape` 的事件回调往里写，判"陡坡当墙"用。
    wall_normals: Vec<Vector3<f32>>,
    /// 脚本本批登记的一次性角色位移；角色阶段开头一次性排空，按句柄代际匹配。
    pending_character_moves: Vec<(EntityId, EntityKey, [f32; 3])>,
    slopes: Vec<SlopeLink>,
    /// 坡面集合的签名：变了才重建坡面碰撞体（同样必须带 `EntityKey` 代际）。
    slope_signature: Option<SlopeSignature>,
    /// `ensure_slopes` 的每帧探针，跨帧复用。
    slope_probe: SlopeSignature,
    /// 坡面收集阶段的临时表，跨帧复用。
    slope_entries: Vec<SlopeEntry>,
    /// 角色 vs 传感器的上一帧接触对（`(角色, 传感器)`，按 ID 排序）。
    sensor_previous: Vec<(u64, u64)>,
    /// 角色 vs 传感器的本帧接触对；跨帧复用，避免每帧分配。
    sensor_current: Vec<(u64, u64)>,
    /// 物理管线至少成功跑过一次。静止世界可以跳过后续 Rapier 宽相扫描，但新建 / 换代
    /// 的碰撞体必须先跑一帧以发布初始接触边沿。
    pipeline_initialized: bool,
    /// 诊断口径：真正调用 Rapier `PhysicsPipeline::step` 的次数。
    pipeline_steps: u64,
    /// 诊断口径：静止刚体快路径跳过管线的次数。
    pipeline_skips: u64,
    /// 真实接触且低速的连续帧数；留出求解器把初始穿透逐步推出的窗口。
    settled_frames: u8,
}

impl Default for RapierWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl RapierWorld {
    pub fn new() -> Self {
        Self {
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            integration: IntegrationParameters::default(),
            pipeline: PhysicsPipeline::new(),
            islands: IslandManager::new(),
            broad_phase: DefaultBroadPhase::new(),
            narrow_phase: NarrowPhase::new(),
            query: QueryPipeline::new(),
            ccd: CCDSolver::new(),
            impulse_joints: ImpulseJointSet::new(),
            multibody_joints: MultibodyJointSet::new(),
            contacts: ContactEvents::default(),
            links: Vec::new(),
            layers_present: false,
            filtered: false,
            built_signature: None,
            body_probe: Vec::new(),
            body_transform_chain: Vec::new(),
            body_writeback: BodyWriteback::default(),
            rebuilds: 0,
            body_patches: 0,
            built_epochs: (0, 0),
            last_gravity: xgc_world::DEFAULT_GRAVITY,
            characters: Vec::new(),
            character_signature: None,
            character_probe: Vec::new(),
            character_entries: Vec::new(),
            wall_normals: Vec::new(),
            pending_character_moves: Vec::new(),
            slopes: Vec::new(),
            slope_signature: None,
            slope_probe: Vec::new(),
            slope_entries: Vec::new(),
            sensor_previous: Vec::new(),
            sensor_current: Vec::new(),
            pipeline_initialized: false,
            pipeline_steps: 0,
            pipeline_skips: 0,
            settled_frames: 0,
        }
    }

    /// 返回真正调用 Rapier 管线的次数，供性能验收和回归诊断使用。
    pub fn pipeline_step_count(&self) -> u64 {
        self.pipeline_steps
    }

    /// 返回静止刚体快路径跳过 Rapier 管线的次数，供性能验收和回归诊断使用。
    pub fn pipeline_skip_count(&self) -> u64 {
        self.pipeline_skips
    }

    /// 推进一个固定步，并把动态体结果写回世界。
    pub fn step(&mut self, world: &mut World, dt: f32) {
        self.ensure_built(world);
        // 坡面几何要先于角色推进：`sync_character_poses` 与 `move_shape` 都要能看到坡。
        self.ensure_slopes(world);
        self.ensure_characters(world);
        let collision_groups_changed = self.sync_collision_groups(world);
        self.sync_character_poses(world);
        // 运动学体每步都要把脚本设置的位姿同步到物理后端。
        for link in &self.links {
            if !link.kinematic {
                continue;
            }
            // 子实体必须使用合成后的世界变换，否则会被移回父节点的局部坐标系。
            let Some(transform) = world_transform(world, link.key, &mut self.body_transform_chain)
            else {
                continue;
            };
            if let Some(body) = self.bodies.get_mut(link.body) {
                body.set_position(isometry(&transform), true);
            }
        }
        // 读档恢复要在运动学推送之后、显式速度指令之前：同一帧脚本再写速度时，
        // 后面的队列覆盖存档速度，与「读档先套状态、本帧后续指令继续生效」一致。
        self.restore_bodies(world);

        // 只结算显式脚本指令。Velocity 是上一步的写回结果，不应每帧重新注入。
        let signatures = self.built_signature.as_deref().unwrap_or_default();
        for (entity, key, linear) in world.drain_body_velocities() {
            let Ok(index) = signatures.binary_search_by_key(&entity.raw(), |signature| signature.0)
            else {
                continue;
            };
            let link = &self.links[index];
            if link.key != key {
                continue;
            }
            if let Some(body) = self.bodies.get_mut(link.body) {
                body.set_linvel(Vector3::from(linear), true);
            }
        }
        // 脚本登记的力 / 冲量 / 力矩同样只认同代实体；旧句柄在换代后丢弃。
        for (entity, key, input) in world.drain_physics_inputs() {
            let Ok(index) = signatures.binary_search_by_key(&entity.raw(), |signature| signature.0)
            else {
                continue;
            };
            let link = &self.links[index];
            if link.key != key {
                continue;
            }
            if let Some(body) = self.bodies.get_mut(link.body) {
                match input {
                    PhysicsInput::Force(force) => {
                        body.add_force(Vector3::from(force), true);
                    }
                    PhysicsInput::Impulse(impulse) => {
                        body.apply_impulse(Vector3::from(impulse), true);
                    }
                    PhysicsInput::Torque(torque) => {
                        body.add_torque(Vector3::from(torque), true);
                    }
                }
            }
        }

        self.integration.dt = if dt.is_finite() && dt > 0.0 {
            dt
        } else {
            FIXED_DT
        };
        let gravity = world.physics_gravity();
        if gravity != self.last_gravity {
            self.last_gravity = gravity;
            self.settled_frames = 0;
            // 变更方向后，原本支撑刚体的接触面未必还能承重。只唤醒睡眠体，
            // 不能覆盖同一步已经提交的显式速度、冲量或读档运动状态。
            for link in self.links.iter().filter(|link| link.dynamic) {
                if self.bodies[link.body].is_sleeping() {
                    self.bodies[link.body].wake_up(true);
                }
            }
        }
        let can_skip = self.pipeline_initialized
            && !collision_groups_changed
            && self.characters.is_empty()
            && !self.links.iter().any(|link| link.kinematic)
            && self.all_dynamic_bodies_sleeping();
        if can_skip {
            // 所有动态体都已由 Rapier 标记为睡眠，且没有运动学体 / 角色会改变几何。
            // 保留事件发布与 ECS 写回顺序，让显式队列在下一帧仍能唤醒刚体。
            self.pipeline_skips += 1;
        } else {
            let gravity = Vector3::from(gravity);
            self.pipeline.step(
                &gravity,
                &self.integration,
                &mut self.islands,
                &mut self.broad_phase,
                &mut self.narrow_phase,
                &mut self.bodies,
                &mut self.colliders,
                &mut self.impulse_joints,
                &mut self.multibody_joints,
                &mut self.ccd,
                Some(&mut self.query),
                &(),
                &self.contacts,
            );
            self.pipeline_initialized = true;
            self.pipeline_steps += 1;
            self.sleep_settled_dynamic_bodies();
        }

        // 保持普通刚体与角色边沿的发布顺序。角色父节点的脚底位置也要参与本步写回。
        self.contacts.publish(world);
        self.move_characters(world);
        self.pull_dynamic_bodies(world, can_skip);
        if !can_skip {
            self.publish_sleeping_bodies(world);
        }
    }

    /// 静止场景中 Rapier 默认要等 2 秒才睡眠，旗舰基准的 18 帧预热会因此每帧重扫
    /// 25,000 个碰撞体。沿用 Rapier 的速度阈值，只在所有动态体都低于阈值、没有用户
    /// 持续力时一次性睡眠整组。显式速度 / 冲量 / 力会调用 `wake_up(true)`，下一帧仍会
    /// 完整求解，因此不会把可见的唤醒语义吞掉。
    fn sleep_settled_dynamic_bodies(&mut self) {
        let linear_limit = RigidBodyActivation::default_normalized_linear_threshold()
            * self.integration.length_unit;
        let angular_limit = RigidBodyActivation::default_angular_threshold();
        let linear_limit_sq = linear_limit * linear_limit;
        let angular_limit_sq = angular_limit * angular_limit;
        let settled = self.links.iter().filter(|link| link.dynamic).all(|link| {
            let Some(body) = self.bodies.get(link.body) else {
                return false;
            };
            body.linvel().norm_squared() <= linear_limit_sq
                && body.angvel().norm_squared() <= angular_limit_sq
                && body.user_force().norm_squared() == 0.0
                && body.user_torque().norm_squared() == 0.0
                // 没有接触支撑的物体可能只是刚好经过速度阈值，不能被提前冻结在半空。
                // 还要确认接触已推出初始穿透，才应用这条基准快路径。
                && supported_contact(&self.narrow_phase, link.collider)
        });
        if !settled {
            self.settled_frames = 0;
            return;
        }
        self.settled_frames = self.settled_frames.saturating_add(1);
        if self.settled_frames < 2 {
            return;
        }
        for link in &self.links {
            if let Some(body) = self.bodies.get_mut(link.body).filter(|_| link.dynamic) {
                body.sleep();
            }
        }
    }

    fn all_dynamic_bodies_sleeping(&self) -> bool {
        self.links.iter().filter(|link| link.dynamic).all(|link| {
            self.bodies
                .get(link.body)
                .is_some_and(RigidBody::is_sleeping)
        })
    }

    fn publish_sleeping_bodies(&self, world: &mut World) {
        world.set_physics_sleeping(self.links.iter().filter_map(|link| {
            (link.dynamic
                && self
                    .bodies
                    .get(link.body)
                    .is_some_and(RigidBody::is_sleeping))
            .then_some(link.key)
        }));
    }
}

/// 只把已经推出初始穿透的接触当作静止支撑。Rapier 的接触修正是渐进的，刚碰到地面
/// 时速度可能已经低于睡眠阈值，但深穿透仍会在后续几帧继续改变位姿。
fn supported_contact(narrow_phase: &NarrowPhase, collider: ColliderHandle) -> bool {
    const MAX_PENETRATION: f32 = 0.02;
    let mut supported = false;
    for pair in narrow_phase.contact_pairs_with(collider) {
        if !pair.has_any_active_contact {
            continue;
        }
        for manifold in &pair.manifolds {
            for contact in &manifold.data.solver_contacts {
                if contact.dist < -MAX_PENETRATION {
                    return false;
                }
                supported = true;
            }
        }
    }
    supported
}

/// 把 [`RapierWorld`] 接进固定步调度。
///
/// 物理求解与射线查询共享同一个 `RapierWorld`：固定步在系统内加锁推进，步末把
/// 已构造好的只读句柄装到世界瞬态字段里，宿主阶段的脚本无需再取写锁或等待。
pub struct RapierPhysicsSystem {
    world: Arc<Mutex<RapierWorld>>,
    provider: RaycastHandle,
    motion: BodyMotionHandle,
}

impl crate::Simulation {
    /// 原子切换驻留集合。返回时新区域已能射线查询，不额外推进一次物理。
    pub fn exchange_cells(
        &mut self,
        next: xgc_world::WorldCell,
        remove: &[(EntityId, EntityKey)],
        add: Vec<xgc_world::PreparedCell>,
    ) -> Result<(xgc_world::CellExchange, std::time::Duration), String> {
        let system = self
            .schedule
            .system::<RapierPhysicsSystem>()
            .expect("默认调度必须包含物理系统");
        let mut backend = system.world.lock().unwrap_or_else(|p| p.into_inner());
        let exchange = self.world.exchange_cells(next, remove, add)?;
        let physics = std::time::Instant::now();
        if exchange.shift != [0.; 3] {
            backend.translate_frame(exchange.shift);
        }
        backend.refresh_cell_queries(&self.world);
        self.world.set_raycast_handle(system.provider.clone());
        self.world.set_body_motion_handle(system.motion.clone());
        Ok((exchange, physics.elapsed()))
    }

    /// 读档或激活带速度的分区后，在下一固定步之前恢复运动和查询，无需推进时间。
    pub fn restore_body_queries(&mut self) {
        let system = self
            .schedule
            .system::<RapierPhysicsSystem>()
            .expect("默认调度必须包含物理系统");
        let mut backend = system.world.lock().unwrap_or_else(|p| p.into_inner());
        backend.ensure_built(&self.world);
        backend.restore_bodies(&mut self.world);
        backend.bodies_to_queries();
    }

    /// 在两次固定步之间切换水平坐标原点。地面高度、局部亲子关系、速度和碰撞身份不变。
    /// 返回旧坐标转新坐标的平移，供宿主同步其他空间数据。
    pub fn rebase(&mut self, next: xgc_world::WorldCell) -> [f32; 3] {
        if self.world.origin() == next {
            return [0.; 3];
        }
        let system = self
            .schedule
            .system::<RapierPhysicsSystem>()
            .expect("默认调度必须包含物理系统");
        let mut backend = system.world.lock().unwrap_or_else(|p| p.into_inner());
        let shift = self.world.rebase_coordinates(next);
        backend.translate_frame(shift);
        shift
    }
}

impl RapierWorld {
    fn refresh_cell_queries(&mut self, world: &World) {
        self.ensure_built(world);
        self.ensure_slopes(world);
        self.ensure_characters(world);
        self.sync_collision_groups(world);
        self.bodies
            .propagate_modified_body_positions_to_colliders(&mut self.colliders);
        self.bodies_to_queries();
    }

    fn bodies_to_queries(&mut self) {
        self.query.update(&self.colliders);
    }

    fn translate_frame(&mut self, shift: [f32; 3]) {
        if self.bodies.is_empty() {
            return;
        }
        let delta = Vector3::from(shift);
        for (_, body) in self.bodies.iter_mut() {
            body.set_translation(body.translation() + delta, false);
        }
        // 坡面签名存的是局部原点。只平移已建碰撞体的签名，仍让实际几何编辑触发重建。
        if let Some(signature) = &mut self.slope_signature {
            for (_, _, bits) in signature {
                for axis in [0, 2] {
                    bits[axis] = (f32::from_bits(bits[axis]) + shift[axis]).to_bits();
                }
            }
        }
        // 当步的查询句柄仍在外部持有，不能等下次物理步才刷新碰撞体和查询树。
        self.bodies
            .propagate_modified_body_positions_to_colliders(&mut self.colliders);
        self.query.update(&self.colliders);
        // 统一平移不改变接触对，静止世界仍可跳步。Rapier 保留修改队列，下一次唤醒、
        // 创建或运动时同步宽相，沿用原有速度、睡眠和接触边沿。
    }
}

impl Default for RapierPhysicsSystem {
    fn default() -> Self {
        let world = Arc::new(Mutex::new(RapierWorld::new()));
        let provider = RaycastHandle::new(Arc::new(RapierProvider {
            world: world.clone(),
        }));
        let motion = BodyMotionHandle::new(Arc::new(RapierMotionProvider::new(world.clone())));
        Self {
            world,
            provider,
            motion,
        }
    }
}

struct RapierProvider {
    world: Arc<Mutex<RapierWorld>>,
}

impl RaycastProvider for RapierProvider {
    fn raycast(&self, query: &RaycastQuery) -> Option<RaycastHit> {
        let guard = self
            .world
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.raycast(query)
    }
}

impl System for RapierPhysicsSystem {
    fn name(&self) -> &'static str {
        "rapier"
    }

    fn prepare(&mut self, world: &World) {
        // 新刚体按场景位姿建体。父节点可能由速度系统驱动，等到 run
        // 才组装世界矩阵会把父节点本步的位移算进初始位置。
        self.world
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ensure_built(world);
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            reads: vec![
                PhysicsBody::ID,
                CollisionLayer::ID,
                Parent::ID,
                // `step` 会在 `ensure_slopes` 里读坡面组件建静态碰撞体；漏声明会让
                // 访问契约与实际读写不符，等 `Schedule` 按声明分批时就会和写者撞车。
                Slope::ID,
            ],
            writes: vec![Transform::ID, Velocity::ID, CharacterController::ID],
        }
    }

    fn run(&mut self, world: &mut World, dt: f32) {
        {
            let mut guard = self
                .world
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.step(world, dt);
        }
        // 步末装句柄：查询读到的是刚推进完的碰撞体状态与加速结构。
        world.set_raycast_handle(self.provider.clone());
        world.set_body_motion_handle(self.motion.clone());
    }
}

/// 按与物理建体相同的父链合成 / 分解口径，计算实体的世界位姿。
///
/// 读档套用局部 Transform 后要用它提前固定刚体恢复的目标位姿；若等下一物理步
/// 重置算，默认调度里的 `VelocitySystem` 会先用存档速度推进 ECS 位姿。
pub fn body_world_transform(world: &World, key: EntityKey) -> Option<Transform> {
    world_transform(world, key, &mut Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgc_base::layer::{CollisionLayers, LayerIndex};
    use xgc_world::GlobalTransform;
    use xgc_world::{CollisionLayer, World};

    #[test]
    fn translation_keeps_slope_contact_handles_until_geometry_changes() {
        let mut world = World::new();
        let key = world.spawn((xgc_world::Slope {
            rise: 2.,
            ..Default::default()
        },));
        let mut physics = RapierWorld::new();
        physics.step(&mut world, FIXED_DT);
        let first = physics.slopes[0].collider;
        for cell in [
            xgc_world::WorldCell { x: -1, z: 1 },
            xgc_world::WorldCell::ZERO,
        ] {
            physics.translate_frame(world.rebase_coordinates(cell));
            physics.step(&mut world, FIXED_DT);
            assert_eq!(physics.slopes[0].collider, first);
        }
        world.get_mut::<xgc_world::Slope>(key).unwrap().rise = 3.;
        physics.step(&mut world, FIXED_DT);
        assert_ne!(physics.slopes[0].collider, first);
    }

    fn body(kind: &str) -> PhysicsBody {
        PhysicsBody {
            kind: kind.to_string(),
            shape: "auto".to_string(),
            ..PhysicsBody::default()
        }
    }

    fn spawn(world: &mut World, position: [f32; 3], scale: [f32; 3], kind: &str) -> EntityKey {
        world.spawn((
            Transform {
                position,
                scale,
                ..Transform::default()
            },
            GlobalTransform {
                position,
                scale,
                ..GlobalTransform::default()
            },
            Velocity::default(),
            body(kind),
        ))
    }

    /// 动态立方体在静态地面上停稳后，中心高度应为半高，速度应归零。
    #[test]
    fn dynamic_cube_lands_on_static_ground() {
        let mut world = World::new();
        spawn(&mut world, [0.0, -0.5, 0.0], [20.0, 1.0, 20.0], "static");
        let cube = spawn(&mut world, [0.0, 5.0, 0.0], [1.0; 3], "dynamic");
        let mut physics = RapierWorld::new();
        for _ in 0..240 {
            physics.step(&mut world, FIXED_DT);
        }
        let transform = *world.get::<Transform>(cube).unwrap();
        assert!(
            (transform.position[1] - 0.5).abs() < 0.02,
            "立方体应停在 y = 0.5，实际 {}",
            transform.position[1]
        );
        let velocity = *world.get::<Velocity>(cube).unwrap();
        assert!(velocity.linear[1].abs() < 0.01, "落地后竖直速度应归零");
    }

    #[test]
    fn kinematic_body_velocity_moves_the_collider_after_scene_pose_sync() {
        let mut world = World::new();
        let platform = spawn(&mut world, [0.0, 3.0, 0.0], [1.0; 3], "kinematic");
        let id = world.entity(platform).unwrap();
        let mut physics = RapierWorld::new();
        physics.step(&mut world, FIXED_DT);
        assert!(physics.ground_under(2.0, 0.0, 4.0).is_none());

        world.queue_body_velocity(id, [120.0, 0.0, 0.0]);
        physics.step(&mut world, FIXED_DT);
        assert_eq!(physics.ground_under(2.0, 0.0, 4.0), Some(3.5));
        assert!(physics.ground_under(0.0, 0.0, 4.0).is_none());
        assert_eq!(world.get::<Transform>(platform).unwrap().position[0], 0.0);
    }

    #[test]
    fn changing_a_body_layer_keeps_its_handle_and_solved_velocity() {
        let mut world = World::new();
        world.set_collision_layers(&CollisionLayers {
            masks: [(31, 0)].into(),
            ..CollisionLayers::default()
        });
        let cube = world.spawn((
            Transform::default(),
            Velocity::default(),
            body("dynamic"),
            CollisionLayer::default(),
        ));
        let mut physics = RapierWorld::new();
        world.queue_body_velocity(world.entity(cube).unwrap(), [3.0, 0.0, 0.0]);
        physics.step(&mut world, FIXED_DT);
        let link = physics.links[0];

        // 过滤变化只改碰撞体分组，在飞的速度和句柄必须延续。
        world.get_mut::<CollisionLayer>(cube).unwrap().index = LayerIndex::new(31).unwrap();
        physics.step(&mut world, FIXED_DT);
        assert_eq!(physics.links[0].body, link.body);
        assert_eq!(physics.links[0].collider, link.collider);
        assert_eq!(physics.body_patch_count(), 0);
        let groups = physics.colliders[link.collider].collision_groups();
        assert_eq!(groups.memberships.bits(), 1 << 31);
        assert_eq!(groups.filter.bits(), 0);
        let velocity = world.get::<Velocity>(cube).unwrap().linear;
        assert_eq!(velocity[0], 3.0);
        assert!((velocity[1] - 2.0 * xgc_world::DEFAULT_GRAVITY[1] * FIXED_DT).abs() < 1e-5);

        world.set_collision_layers(&CollisionLayers::default());
        physics.step(&mut world, FIXED_DT);
        let groups = physics.colliders[link.collider].collision_groups();
        assert_eq!(groups.memberships.bits(), u32::MAX);
        assert_eq!(groups.filter.bits(), u32::MAX);
    }

    /// 翻滚能力：带初始倾角的动态盒子落地后姿态必须变化（简化 AABB 做不到）。
    #[test]
    fn tilted_cube_tumbles_on_landing() {
        let mut world = World::new();
        spawn(&mut world, [0.0, -0.5, 0.0], [20.0, 1.0, 20.0], "static");
        let angle = 0.35f32;
        let cube = world.spawn((
            Transform {
                position: [0.0, 4.0, 0.0],
                rotation: [angle.sin(), 0.0, 0.0, angle.cos()],
                ..Transform::default()
            },
            GlobalTransform::default(),
            Velocity::default(),
            body("dynamic"),
        ));
        let mut physics = RapierWorld::new();
        for _ in 0..240 {
            physics.step(&mut world, FIXED_DT);
        }
        let rotation = world.get::<Transform>(cube).unwrap().rotation;
        let changed = (rotation[0] - angle.sin()).abs() > 1e-3
            || (rotation[2]).abs() > 1e-3
            || (rotation[3] - angle.cos()).abs() > 1e-3;
        assert!(changed, "落地后姿态应被接触力矩改变：{rotation:?}");
    }

    /// 同一场景两次运行必须逐位一致，才能比较渲染截图。
    #[test]
    fn stepping_is_deterministic() {
        let run = || {
            let mut world = World::new();
            spawn(&mut world, [0.0, -0.5, 0.0], [20.0, 1.0, 20.0], "static");
            spawn(&mut world, [0.0, 5.0, 0.0], [1.0; 3], "dynamic");
            spawn(&mut world, [0.7, 6.0, 0.2], [0.8; 3], "dynamic");
            let mut physics = RapierWorld::new();
            for _ in 0..150 {
                physics.step(&mut world, FIXED_DT);
            }
            world.for_each::<Transform>(|key, transform| {
                let _ = (key, transform);
            });
            for_each_positions(&world)
        };
        assert_eq!(run(), run());
    }

    fn for_each_positions(world: &World) -> Vec<[u32; 3]> {
        let mut out = Vec::new();
        world.for_each::<Transform>(|_, transform| {
            out.push(transform.position.map(f32::to_bits));
        });
        out.sort();
        out
    }
}
