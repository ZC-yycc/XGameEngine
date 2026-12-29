//! 形状和刚体类型决定哪些参数参与建体。只筛选检查器快照，切换回来仍保留原参数。
use super::{
    egui, value_editor, values::choice, ComponentRow, FieldEdit, FieldSchema, InspectorAction,
    Value,
};
use crate::app::{theme::*, EditorApp};
use xgc_base::EntityId;
use xgc_sim::ColliderSnapshot;
use xgc_world::{BodyKind, BodyShape, Component, PhysicsBody, Transform};

pub(super) fn label(id: u32, path: &str) -> Option<&'static str> {
    if id != PhysicsBody::ID.0 {
        return None;
    }
    Some(match path {
        "kind" => "类型",
        "shape" => "形状",
        "half_extents" => "半边长 (m)",
        "radius" => "半径 (m)",
        "half_height" => "柱段半高 (m)",
        "mass" => "质量 (kg)",
        "gravity_scale" => "重力倍率",
        "friction" => "摩擦系数",
        "restitution" => "弹性系数",
        "is_sensor" => "触发器",
        _ => return None,
    })
}

pub(super) fn prepare(component: &mut ComponentRow, body: &PhysicsBody) {
    use BodyShape::*;
    let shape = body.shape();
    component.fields.retain_mut(|field| {
        let s = &mut field.schema;
        let path = s.name.as_str();
        let visible = match path {
            "half_extents" => shape == Cuboid,
            "radius" => matches!(shape, Ball | Capsule | Cylinder),
            "half_height" => matches!(shape, Capsule | Cylinder),
            "mass" | "gravity_scale" => body.is_dynamic(),
            "friction" | "restitution" => !body.is_sensor,
            _ => true,
        };
        s.group = Some(
            match path {
                "kind" | "mass" | "gravity_scale" => "刚体",
                "friction" | "restitution" => "物理材质",
                _ => "碰撞形状",
            }
            .into(),
        );
        // 限制后续编辑，不在打开旧场景时偷偷改值。零质量由物理后端按密度推算。
        // 方向键需要保留完整步进精度，避免 0.01 加一步仍被取整成 0。
        if matches!(field.value, Value::F64(_) | Value::Vec3(_)) {
            s.step = Some(0.01);
        }
        let max = f64::from(f32::MAX);
        let bounds = match path {
            "mass" | "friction" => Some((0., max)),
            "restitution" => Some((0., 1.)),
            _ => None,
        };
        if let Some((min, max)) = bounds {
            s.min = Some(min);
            s.max = Some(max);
        }
        visible
    });
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    schema: &FieldSchema,
    value: &Value,
    editable: bool,
) -> Option<Value> {
    match (schema.name.as_str(), value) {
        ("kind", Value::String(current)) => choice(
            ui,
            current,
            editable,
            BodyKind::OPTIONS.into_iter().map(|(kind, key)| {
                (
                    key,
                    match kind {
                        BodyKind::Static => "静态",
                        BodyKind::Dynamic => "动态",
                        BodyKind::Kinematic => "运动学",
                    },
                )
            }),
        ),
        ("shape", Value::String(current)) => choice(
            ui,
            current,
            editable,
            BodyShape::OPTIONS.into_iter().map(|(shape, key)| {
                (
                    key,
                    match shape {
                        BodyShape::Auto => "自动盒体",
                        BodyShape::Cuboid => "盒体",
                        BodyShape::Ball => "球体",
                        BodyShape::Capsule => "胶囊",
                        BodyShape::Cylinder => "圆柱",
                    },
                )
            }),
        ),
        ("is_sensor", Value::Bool(sensor)) => {
            let mut next = *sensor;
            ui.add_enabled_ui(editable, |ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                    ui.checkbox(&mut next, "仅检测重叠")
                        .on_hover_text("勾选后检测重叠，不推开接触的刚体");
                });
            });
            (editable && next != *sensor).then_some(Value::Bool(next))
        }
        _ if editable => {
            let edited = value_editor(ui, value, schema);
            if schema.name == "mass" && value.as_f32().is_some_and(|m| m <= 0.) {
                ui.colored_label(MUTED, "按密度计算");
            }
            edited
        }
        _ => {
            ui.colored_label(MUTED, describe(value));
            None
        }
    }
}

fn dimension(v: f32) -> String {
    if !(0.0001..100000.).contains(&v) {
        return format!("{v:.3e}");
    }
    format!("{v:.4}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

impl EditorApp<'_> {
    pub(super) fn edit_body_field(
        &mut self,
        entity: EntityId,
        field: FieldEdit,
    ) -> Result<(), String> {
        let dimension = matches!(
            field.path.as_str(),
            "radius" | "half_height" | "half_extents"
        );
        if dimension {
            let world = self.state.world();
            let body = world
                .key(entity)
                .and_then(|key| world.get::<PhysicsBody>(key))
                .ok_or("缺少刚体")?;
            // 不把 0 截成肉眼看不出的极小正数。已有多处错误仍允许逐个改正。
            if body.validate_dimensions().is_ok() {
                let mut candidate = body.clone();
                candidate.set_field(&field.path, &field.value)?;
                candidate.validate_dimensions()?;
            }
        }
        self.state
            .edit_field(entity, PhysicsBody::ID.0, &field.path, field.value)?;
        if dimension || matches!(field.path.as_str(), "shape" | "is_sensor") {
            self.show_collision = true;
        }
        Ok(())
    }

    pub(super) fn collider_controls(
        &mut self,
        ui: &mut egui::Ui,
        entity: EntityId,
    ) -> Option<InspectorAction> {
        let world = self.state.world();
        let key = world.key(entity)?;
        let body = world.get::<PhysicsBody>(key)?;
        if !BodyKind::OPTIONS
            .iter()
            .any(|(_, token)| *token == body.kind)
        {
            ui.colored_label(GOLD, "未知类型，按动态处理")
                .on_hover_text(&body.kind);
        }
        if !BodyShape::OPTIONS
            .iter()
            .any(|(_, token)| *token == body.shape)
        {
            ui.colored_label(GOLD, "未知形状，按自动盒体处理")
                .on_hover_text(&body.shape);
        }
        if self.state.is_playing() {
            return None;
        }
        let snapshot = match ColliderSnapshot::read(world, key) {
            Ok(s) => s,
            Err(e) => {
                return ui
                    .horizontal(|ui| {
                        ui.colored_label(GOLD, e);
                        if !world.has::<Transform>(key) && ui.button("添加局部变换").clicked()
                        {
                            return Some(InspectorAction::Add(Transform::NAME.to_owned()));
                        }
                        None
                    })
                    .inner
            }
        };
        let [x, y, z] = snapshot.size();
        let size = format!("{} × {} × {} m", dimension(x), dimension(y), dimension(z));
        let hint = if body.shape() == BodyShape::Auto {
            "按建体时的世界缩放取盒体整边长，不读取模型尺寸"
        } else {
            "沿形状自身的 X、Y、Z 轴测量，包含胶囊两端。显式尺寸不再乘缩放"
        };
        ui.horizontal(|ui| {
            ui.colored_label(MUTED, "实际尺寸");
            ui.add(egui::Label::new(&size).truncate())
                .on_hover_text(format!("{x} × {y} × {z} m\n{hint}"));
        });
        ui.horizontal(|ui| {
            let color = if snapshot.sensor { GOLD } else { GREEN };
            if tool(ui, Icon::Cube, "碰撞范围", color, self.show_collision)
                .on_hover_text("仅显示所选刚体。绿色为实体，黄色为触发器")
                .clicked()
            {
                self.show_collision = !self.show_collision;
            }
            if tool(ui, Icon::Focus, "聚焦范围", MUTED, false)
                .on_hover_text("按碰撞体取景，按 Home 恢复观察机位")
                .clicked()
            {
                self.show_collision = true;
                self.orbit.focus_collider(entity, snapshot.bounds());
            }
        });
        None
    }
}
