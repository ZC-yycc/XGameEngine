//! 世界变换计划：把一次「编辑器 / 无头共用的变换意图」编译成唯一的 `SetField` 命令序列。
//!
//! 为什么不把重算逻辑留在编辑器里：视口 Gizmo、Inspector 数值框、MCP/JSON-RPC 的
//! `edit.plan` 必须得到同一份命令、同一份落盘字节。父节点移动 / 旋转 / 缩放后，子节点的
//! `GlobalTransform` 也要和运行时层级系统（`xgc-sim::hierarchy`）同解——否则出片前视口与
//! 无头保存会各说各话。本模块是「改局部变换 + 按父链与子树重算全局变换」的唯一实现。
//!
//! 欧拉角不在本层换算：XGC 唯一的 `YXZ` 换算是 `xgc_script::rotation::euler_to_quat`，
//! 无头入口在协议边界上调用它后把局部四元数交给这里；本层只接收局部四元数或世界轴增量。
//!
//! 视口和无头入口共用以下变换规则。
//! - 世界位置（`position`）按父全局变换的逆换算成局部位置，根节点直接就是局部位置；
//! - 世界轴增量（`rotate`）在根节点上左乘局部四元数，
//!   在子节点上先换算到父旋转空间再落局部；
//! - 只写 `Transform` 与已有 `GlobalTransform` 的字段，不凭空给资产加 `GlobalTransform`。

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use xgc_base::EntityId;
use xgc_reflect::{Component, Value};

use crate::components::{normalize_quat, quat_mul, quat_rotate};
use crate::{Command, ComponentId, GlobalTransform, Parent, Transform, World};

mod reparent;
mod selection;
pub use selection::SelectionTransform;

/// 绕世界坐标轴的旋转增量（度）。`rotate_entity` 与 `edit.plan` 的 `rotate` 共用。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldRotation {
    pub axis: [f32; 3],
    pub degrees: f32,
}

/// 一次变换意图。所有选项都是「绝对目标值」，不是增量；`rotate` 例外，它是世界轴增量。
#[derive(Clone, Debug, PartialEq)]
pub struct TransformIntent {
    pub entity: EntityId,
    /// 世界空间目标位置（视口 Gizmo / `entity_position` 语义）。
    pub position: Option<[f32; 3]>,
    /// 局部空间目标位置（Inspector 数值框语义）。
    pub local_position: Option<[f32; 3]>,
    /// 局部四元数（`[x, y, z, w]`，原样写入）。
    pub rotation: Option<[f32; 4]>,
    /// 绕世界轴的旋转增量（度）。
    pub rotate: Option<WorldRotation>,
    /// 局部逐轴缩放。
    pub scale: Option<[f32; 3]>,
}

impl TransformIntent {
    /// 反射字段始终是局部值。手动编辑和从预制体还原都必须同步刷新派生变换。
    pub fn from_local_field(entity: EntityId, field: &str, value: &Value) -> Option<Self> {
        let intent = Self::new(entity);
        match (field, value) {
            ("position", Value::Vec3(v)) => Some(intent.local_position(v.map(|n| n as f32))),
            ("rotation", Value::Quat(v)) => Some(intent.rotation(v.map(|n| n as f32))),
            ("scale", Value::Vec3(v)) => Some(intent.scale(v.map(|n| n as f32))),
            _ => None,
        }
    }

    pub fn new(entity: EntityId) -> Self {
        Self {
            entity,
            position: None,
            local_position: None,
            rotation: None,
            rotate: None,
            scale: None,
        }
    }

    pub fn position(mut self, position: [f32; 3]) -> Self {
        self.position = Some(position);
        self
    }

    pub fn local_position(mut self, local_position: [f32; 3]) -> Self {
        self.local_position = Some(local_position);
        self
    }

    pub fn rotation(mut self, rotation: [f32; 4]) -> Self {
        self.rotation = Some(rotation);
        self
    }

    pub fn rotate(mut self, axis: [f32; 3], degrees: f32) -> Self {
        self.rotate = Some(WorldRotation { axis, degrees });
        self
    }

    pub fn scale(mut self, scale: [f32; 3]) -> Self {
        self.scale = Some(scale);
        self
    }

    /// 校验意图本身是否自洽；与实体是否存在 / 是否有 `Transform` 分开由 `plan_transform` 检查。
    pub fn validate(&self) -> Result<(), String> {
        if self.position.is_some() && self.local_position.is_some() {
            return Err(
                "position 与 local_position 不能同时指定：一个是世界目标，一个是局部目标".into(),
            );
        }
        if self.rotation.is_some() && self.rotate.is_some() {
            return Err("rotation 与 rotate 不能同时指定：一个是局部目标，一个是世界轴增量".into());
        }
        if self.position.is_none()
            && self.local_position.is_none()
            && self.rotation.is_none()
            && self.rotate.is_none()
            && self.scale.is_none()
        {
            return Err(
                "变换至少需要 position / local_position / rotation / rotate / scale 之一".into(),
            );
        }
        if let Some(position) = self.position {
            require_finite(&position, "position")?;
        }
        if let Some(position) = self.local_position {
            require_finite(&position, "local_position")?;
        }
        if let Some(rotation) = self.rotation {
            require_finite(&rotation, "rotation")?;
        }
        if let Some(scale) = self.scale {
            require_finite(&scale, "scale")?;
        }
        if let Some(rotate) = self.rotate {
            require_finite(&rotate.axis, "rotate.axis")?;
            if !rotate.degrees.is_finite() {
                return Err("rotate.degrees 必须是有限数".into());
            }
        }
        Ok(())
    }
}

/// 把变换意图编译成命令；纯只读，不改世界。返回值可直接交 `World::plan`。
///
/// 父链从最高一级节点（父不是层级节点的那个）开始按局部变换重算，再把目标所在子树
/// （含旁支兄弟）全部重算一遍——与运行时 `HierarchySystem` 的传播结果同解：子树里任何
/// 已经过期的 `GlobalTransform` 会顺手被修正，落盘后运行时就无需再补一帧。
pub fn plan_transform(world: &World, intent: &TransformIntent) -> Result<Vec<Command>, String> {
    intent.validate()?;
    let key = world
        .key(intent.entity)
        .ok_or_else(|| format!("实体 {} 不存在", intent.entity))?;
    let current_local = world
        .get::<Transform>(key)
        .copied()
        .ok_or_else(|| format!("实体 {} 没有 Transform", intent.entity))?;

    // 运行时层级系统只传播带 GlobalTransform 的实体；父节点不在节点集里就当作根。
    let mut nodes = hierarchy_nodes(world);

    // 目标的有效父链（目标 → 父 → … → 顶）；遇到父不是层级节点就停，环直接拒绝。
    let mut chain: Vec<EntityId> = Vec::new();
    let mut seen: BTreeSet<EntityId> = BTreeSet::new();
    if nodes.contains_key(&intent.entity) {
        chain.push(intent.entity);
        seen.insert(intent.entity);
        let mut cursor = intent.entity;
        while let Some(parent) = nodes.get(&cursor).and_then(|node| node.parent) {
            if !nodes.contains_key(&parent) {
                break;
            }
            if !seen.insert(parent) {
                return Err(format!(
                    "层级存在循环：实体 {parent} 同时是自己的祖先，无法重算全局变换"
                ));
            }
            chain.push(parent);
            cursor = parent;
        }
    }

    // 父链从顶到底的全局变换。只信局部变换重算出的值：落盘的 GlobalTransform 可能已经过期。
    let mut parent_globals: BTreeMap<EntityId, GlobalTransform> = BTreeMap::new();
    let mut running: Option<GlobalTransform> = None;
    for id in chain.iter().rev() {
        let global = match running {
            None => GlobalTransform::from_local(&nodes[id].local),
            Some(parent) => GlobalTransform::compose(&parent, &nodes[id].local),
        };
        running = Some(global);
        parent_globals.insert(*id, global);
    }
    let target_parent_global = chain
        .get(1)
        .and_then(|parent| parent_globals.get(parent).copied());

    let is_node = nodes.contains_key(&intent.entity);
    let local = resolve_local(current_local, intent, target_parent_global)?;

    // 目标没有 GlobalTransform（或不在层级节点集里）：层级系统不会传播它的子树，只改局部。
    if !is_node {
        return Ok(local_commands(intent.entity, &current_local, &local));
    }

    // 从最高祖先开始，按「父先于子」重算整棵子树；旁支兄弟也一起修正，避免保存后留下过期全局值。
    let top = *chain
        .last()
        .ok_or_else(|| format!("实体 {} 不在层级节点集里", intent.entity))?;
    nodes
        .get_mut(&intent.entity)
        .expect("Checked transform node")
        .local = local;
    let Propagation { globals, order } = propagate(&nodes, [top])?;
    // 命令按实体 ID 升序（与运行时 write_order 一致）：目标先局部后全局，其余只写全局变化字段。
    let mut commands = Vec::new();
    for id in &order {
        if *id == intent.entity {
            commands.extend(local_commands(*id, &current_local, &local));
        }
        global_commands(&mut commands, *id, nodes[id].global, globals[id]);
    }
    Ok(commands)
}

fn resolve_local(
    current_local: Transform,
    intent: &TransformIntent,
    target_parent_global: Option<GlobalTransform>,
) -> Result<Transform, String> {
    let mut local = current_local;
    if let Some(world_position) = intent.position {
        local.position = match target_parent_global {
            // 根节点（或父不在层级节点集里）：世界位置就是局部位置。
            None => world_position,
            Some(parent) => world_to_local_position(&parent, world_position, intent.entity)?,
        };
    }
    if let Some(local_position) = intent.local_position {
        local.position = local_position;
    }
    if let Some(rotation) = intent.rotation {
        local.rotation = rotation;
    }
    if let Some(rotate) = intent.rotate {
        let delta = axis_angle(rotate.axis, rotate.degrees);
        // 零轴对应单位四元数，可直接跳过，避免无意义地重写局部旋转。
        if delta[3] != 1.0 || delta[0] != 0.0 || delta[1] != 0.0 || delta[2] != 0.0 {
            local.rotation = match target_parent_global {
                None => quat_mul(delta, local.rotation),
                Some(parent) => {
                    let parent_rotation = normalize_quat(parent.rotation);
                    // 世界轴增量：world_new = delta ∘ world_old；local_new = parent_rot⁻¹ ∘ world_new。
                    let world = quat_mul(delta, quat_mul(parent_rotation, local.rotation));
                    normalize_quat(quat_mul(conj(parent_rotation), world))
                }
            };
        }
    }
    if let Some(scale) = intent.scale {
        local.scale = scale;
    }

    require_finite(&local.position, "Transform.position")?;
    require_finite(&local.rotation, "Transform.rotation")?;
    require_finite(&local.scale, "Transform.scale")?;

    Ok(local)
}

impl World {
    /// 同时设置多个对象的同一局部字段。先替换所有局部值，再从共同祖先传播一次。
    /// 分别合并单对象计划会让父项和子项生成互相覆盖的旧世界姿态。
    pub fn plan_local_transform_field(
        &self,
        field: &str,
        edits: &[(EntityId, Value)],
    ) -> Result<Vec<Command>, String> {
        let ids = edits.iter().map(|(id, _)| *id).collect::<Vec<_>>();
        self.selection_roots(&ids)?;
        let mut seen = BTreeSet::new();
        let mut nodes = hierarchy_nodes(self);
        let mut changes = Vec::new();
        for (id, value) in edits {
            if !seen.insert(*id) {
                return Err(format!("Duplicate object #{id}"));
            }
            let intent = TransformIntent::from_local_field(*id, field, value)
                .ok_or("Invalid local transform field")?;
            let old = self
                .key(*id)
                .and_then(|key| self.get::<Transform>(key))
                .ok_or_else(|| format!("Missing transform on #{id}"))?;
            let new =
                resolve_local(*old, &intent, None).map_err(|_| "Invalid local transform value")?;
            changes.extend(local_commands(*id, old, &new));
            if let Some(node) = nodes.get_mut(id) {
                node.local = new;
            }
        }
        let next = propagate(&nodes, reparent::tops(&nodes, ids))
            .map_err(|_| "Resulting world transform out of range")?;
        for id in next.order {
            global_commands(&mut changes, id, nodes[&id].global, next.globals[&id]);
        }
        Ok(changes)
    }
}

fn hierarchy_nodes(world: &World) -> BTreeMap<EntityId, Node> {
    let mut nodes: BTreeMap<EntityId, Node> = BTreeMap::new();
    world.for_each::<GlobalTransform>(|key, global| {
        let Some(id) = world.entity(key) else {
            return;
        };
        let local = world.get::<Transform>(key).copied().unwrap_or_default();
        let parent = world.get::<Parent>(key).map(|parent| parent.entity);
        nodes.insert(
            id,
            Node {
                local,
                parent,
                global: *global,
            },
        );
    });

    nodes
}

struct Propagation {
    order: Vec<EntityId>,
    globals: BTreeMap<EntityId, GlobalTransform>,
}

// 变换编辑和改父级共用同一套父先子后传播。根之间不能相互包含。
fn propagate(
    nodes: &BTreeMap<EntityId, Node>,
    roots: impl IntoIterator<Item = EntityId>,
) -> Result<Propagation, String> {
    let mut children: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
    for (id, node) in nodes {
        if let Some(parent) = node.parent {
            if nodes.contains_key(&parent) {
                children.entry(parent).or_default().push(*id);
            }
        }
    }
    let mut globals: BTreeMap<EntityId, GlobalTransform> = BTreeMap::new();
    let mut order: Vec<EntityId> = Vec::new();
    let mut queue: VecDeque<EntityId> = VecDeque::new();
    let mut visited: BTreeSet<EntityId> = BTreeSet::new();
    for top in roots {
        if visited.insert(top) {
            queue.push_back(top);
        }
    }
    while let Some(id) = queue.pop_front() {
        let node = &nodes[&id];
        let local_for_node = &node.local;
        let global = match node.parent.and_then(|parent| globals.get(&parent).copied()) {
            None => GlobalTransform::from_local(local_for_node),
            Some(parent) => GlobalTransform::compose(&parent, local_for_node),
        };
        globals.insert(id, global);
        order.push(id);
        if let Some(kids) = children.get(&id) {
            for kid in kids {
                // 子树里若出现环，已访问节点直接跳过；不阻断不相关分支。
                if visited.insert(*kid) {
                    queue.push_back(*kid);
                }
            }
        }
    }
    for id in &order {
        let global = globals[id];
        if !finite(&global.position) || !finite(&global.rotation) || !finite(&global.scale) {
            return Err(format!(
                "实体 {id} 的全局变换超出有限范围，拒绝写入 NaN / Infinity"
            ));
        }
    }

    Ok(Propagation { order, globals })
}

fn global_commands(
    commands: &mut Vec<Command>,
    id: EntityId,
    old: GlobalTransform,
    new: GlobalTransform,
) {
    if old.position != new.position {
        commands.push(set_field(
            id,
            GlobalTransform::ID,
            "position",
            vec3_value(new.position),
        ));
    }
    if old.rotation != new.rotation {
        commands.push(set_field(
            id,
            GlobalTransform::ID,
            "rotation",
            quat_value(new.rotation),
        ));
    }
    if old.scale != new.scale {
        commands.push(set_field(
            id,
            GlobalTransform::ID,
            "scale",
            vec3_value(new.scale),
        ));
    }
}

struct Node {
    local: Transform,
    parent: Option<EntityId>,
    global: GlobalTransform,
}

fn local_commands(entity: EntityId, old: &Transform, new: &Transform) -> Vec<Command> {
    let mut commands = Vec::new();
    if old.position != new.position {
        commands.push(set_field(
            entity,
            Transform::ID,
            "position",
            vec3_value(new.position),
        ));
    }
    if old.rotation != new.rotation {
        commands.push(set_field(
            entity,
            Transform::ID,
            "rotation",
            quat_value(new.rotation),
        ));
    }
    if old.scale != new.scale {
        commands.push(set_field(
            entity,
            Transform::ID,
            "scale",
            vec3_value(new.scale),
        ));
    }
    commands
}

// 反射值统一用 f64 数组；`f32 as f64 as f32` 对有限值逐位往返，写入时不会改掉低位。
fn vec3_value(v: [f32; 3]) -> Value {
    Value::Vec3([f64::from(v[0]), f64::from(v[1]), f64::from(v[2])])
}

fn quat_value(v: [f32; 4]) -> Value {
    Value::Quat([
        f64::from(v[0]),
        f64::from(v[1]),
        f64::from(v[2]),
        f64::from(v[3]),
    ])
}

fn set_field(entity: EntityId, component: ComponentId, field: &str, value: Value) -> Command {
    Command::SetField {
        entity,
        component,
        field: field.to_string(),
        value,
    }
}

/// 父全局变换的逆：`compose_position` 是 `pos + rotate(q, local * scale)`，这里逐层反解。
/// 非单位四元数按 `q v q* = |q|² · R(v)` 修正，避免父链里有未归一化旋转时偏掉。
fn world_to_local_position(
    parent: &GlobalTransform,
    world: [f32; 3],
    entity: EntityId,
) -> Result<[f32; 3], String> {
    let q = parent.rotation;
    let norm_sq = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if !norm_sq.is_finite() || norm_sq <= f32::EPSILON {
        return Err(format!(
            "实体 {entity} 的父节点旋转退化，无法把世界位置换算成局部位置"
        ));
    }
    let delta = [
        world[0] - parent.position[0],
        world[1] - parent.position[1],
        world[2] - parent.position[2],
    ];
    let unscaled = quat_rotate(conj(q), delta);
    // quat_rotate(conj(q), d) = |q|² · R⁻¹(d)，而 compose 里先乘 |q|²，所以放大回 |q|⁴。
    let factor = norm_sq * norm_sq;
    let mut local = [0.0f32; 3];
    for (axis, value) in local.iter_mut().enumerate() {
        let scaled = unscaled[axis] / factor;
        if parent.scale[axis].abs() <= f32::EPSILON {
            if scaled.abs() > 1e-6 {
                return Err(format!(
                    "实体 {entity} 的父节点在轴 {axis} 上缩放为零，无法把世界位置换算成局部位置"
                ));
            }
            *value = 0.0;
        } else {
            *value = scaled / parent.scale[axis];
        }
    }
    Ok(local)
}

/// 世界轴角转四元数。零轴返回单位四元数。
fn axis_angle(axis: [f32; 3], degrees: f32) -> [f32; 4] {
    let length = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if !length.is_finite() || length <= 1e-8 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let half = degrees.to_radians() * 0.5;
    let sin = half.sin() / length;
    [axis[0] * sin, axis[1] * sin, axis[2] * sin, half.cos()]
}

fn conj(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

fn finite(values: &[f32]) -> bool {
    values.iter().all(|value| value.is_finite())
}

fn require_finite(values: &[f32], field: &str) -> Result<(), String> {
    if finite(values) {
        Ok(())
    } else {
        Err(format!("{field} 必须是有限数，拒绝 NaN / Infinity"))
    }
}
