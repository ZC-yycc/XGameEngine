//! 编辑器变换操作：位置 / 缩放 / 旋转，以及 Inspector 单字段变换。
//!
//! 为什么不再直接改 `Transform`/`GlobalTransform`：视口 Gizmo 拖动与 Inspector 数值框
//! 必须是同一套「改局部变换 + 按父链与子树重算全局变换」语义，而且要和 MCP/JSON-RPC
//! `edit.plan` 的 `transform` 落出同一份命令、同一份保存字节。父节点移动/旋转/缩放后
//! 子节点的 `GlobalTransform` 若留在旧值，视口画的是旧位置、无头保存的却是新位置——
//! 重算只实现一次，放在 `xgc_world::plan_transform`；这里只负责把意图交给它并应用计划。
//!
//! Gizmo 在拖动起手时调用 `checkpoint()`，后续帧并入同一步。数值框通过
//! `apply_edit_plan` 按计划命令数决定快照粒度。

use xgc_base::EntityId;
use xgc_reflect::Value;
use xgc_world::{plan_transform, GlobalTransform, Transform, TransformIntent};

use crate::EditorState;

impl EditorState {
    pub fn entity_position(&self, id: EntityId) -> Option<[f32; 3]> {
        let world = self.world();
        let key = world.key(id)?;
        if let Some(transform) = world.get::<GlobalTransform>(key) {
            return Some(transform.position);
        }
        world
            .get::<Transform>(key)
            .map(|transform| transform.position)
    }

    /// 把实体移到世界空间目标位置；有父链时按当前父全局变换反解成局部位置。
    pub fn set_entity_position(&mut self, id: EntityId, position: [f32; 3]) -> Result<(), String> {
        self.apply_transform(TransformIntent::new(id).position(position))
    }

    pub fn entity_scale(&self, id: EntityId) -> Option<[f32; 3]> {
        let world = self.world();
        let key = world.key(id)?;
        world.get::<Transform>(key).map(|transform| transform.scale)
    }

    pub fn set_entity_scale(&mut self, id: EntityId, scale: [f32; 3]) -> Result<(), String> {
        self.apply_transform(TransformIntent::new(id).scale(scale))
    }

    pub fn entity_rotation(&self, id: EntityId) -> Option<[f32; 4]> {
        let world = self.world();
        let key = world.key(id)?;
        world
            .get::<Transform>(key)
            .map(|transform| transform.rotation)
    }

    /// 直接写局部四元数（Inspector 数值框语义）；父链与子树全局变换随计划重算。
    pub fn set_entity_rotation(&mut self, id: EntityId, rotation: [f32; 4]) -> Result<(), String> {
        self.apply_transform(TransformIntent::new(id).rotation(rotation))
    }

    /// 绕世界轴旋转增量；根节点等价于本地四元数左乘轴角（与旧实现逐位一致），
    /// 子节点先换算到父旋转空间再落局部。
    pub fn rotate_entity(
        &mut self,
        id: EntityId,
        axis: [f32; 3],
        degrees: f32,
    ) -> Result<(), String> {
        self.apply_transform(TransformIntent::new(id).rotate(axis, degrees))
    }

    fn apply_transform(&mut self, intent: TransformIntent) -> Result<(), String> {
        if self.play.is_some() {
            return Err("Play 期间不能编辑变换".to_string());
        }
        let commands = plan_transform(self.world(), &intent)?;
        let plan = self.world.plan(commands);
        let before = self.prepare_untracked_edit();
        self.apply_plan(&plan)?;
        if let Some(before) = before {
            self.record_undo(before);
        }
        Ok(())
    }
}

/// Inspector / `edit_field` 的单字段值 → 共享变换意图。
///
/// `Transform.position` 是局部值，所以 `position` 字段落成 `local_position`；`rotation`
/// 是局部四元数。非 Transform 字段或值类型不符时返回 `None`，让 `edit_field` 走普通
/// `SetField` 路径并沿用原有报错（类型不符由反射写入报错，不在这里吞掉）。
pub(crate) fn intent_from_field(
    entity: EntityId,
    field: &str,
    value: &Value,
) -> Option<TransformIntent> {
    let vec3 = |v: &[f64; 3]| [v[0] as f32, v[1] as f32, v[2] as f32];
    let quat = |v: &[f64; 4]| [v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32];
    match (field, value) {
        ("position", Value::Vec3(v)) => Some(TransformIntent::new(entity).local_position(vec3(v))),
        ("rotation", Value::Quat(v)) => Some(TransformIntent::new(entity).rotation(quat(v))),
        ("scale", Value::Vec3(v)) => Some(TransformIntent::new(entity).scale(vec3(v))),
        _ => None,
    }
}

/// 吸附到最近的 step 倍数；step <= 0 时原样返回。
pub fn snap(value: f32, step: f32) -> f32 {
    if !step.is_finite() || step <= 0.0 {
        return value;
    }
    (value / step).round() * step
}
