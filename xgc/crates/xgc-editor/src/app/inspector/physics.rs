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
        "kind" => "Type",
        "shape" => "Shape",
        "half_extents" => "Half extents (m)",
        "radius" => "Radius (m)",
        "half_height" => "Half height (m)",
        "mass" => "Mass (kg)",
        "gravity_scale" => "Gravity scale",
        "friction" => "Friction",
        "restitution" => "Restitution",
        "is_sensor" => "Trigger",
        _ => return None,
    })
}

pub(super) fn inactive_reason(body: &PhysicsBody, path: &str) -> Option<&'static str> {
    use BodyShape::*;
    match path {
        "half_extents" if body.shape() != Cuboid => {
            Some("Select box colliders with explicit dimensions.")
        }
        "radius" if !matches!(body.shape(), Ball | Capsule | Cylinder) => {
            Some("Select spheres, capsules or cylinders.")
        }
        "half_height" if !matches!(body.shape(), Capsule | Cylinder) => {
            Some("Select capsules or cylinders.")
        }
        "mass" | "gravity_scale" if !body.is_dynamic() => Some("Select dynamic bodies."),
        "friction" | "restitution" if body.is_sensor => Some("Select non-trigger colliders."),
        _ => None,
    }
}

pub(super) fn prepare(component: &mut ComponentRow, body: &PhysicsBody) {
    component
        .fields
        .retain(|field| inactive_reason(body, &field.schema.name).is_none());
    configure(component);
}

// 单选只展示生效的参数。多选仍可对照各自保存的值，两种入口共用步进、限幅和选项。
pub(super) fn configure(component: &mut ComponentRow) {
    for field in &mut component.fields {
        let s = &mut field.schema;
        let path = s.name.as_str();
        s.group = Some(
            match path {
                "kind" | "mass" | "gravity_scale" => "Rigid body",
                "friction" | "restitution" => "Physics material",
                _ => "Collider",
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
    }
}

// 先在各自的副本上试写。切换形状、类型或触发器可能启用不同的旧参数。
// 任意一个对象失败时返回错误，整组选区都不产生编辑命令。
pub(super) fn checked_value(
    body: &PhysicsBody,
    path: &str,
    value: &Value,
) -> Result<Value, &'static str> {
    if let Some(reason) = inactive_reason(body, path) {
        return Err(reason);
    }
    let mut next = body.clone();
    next.set_field(path, value)
        .map_err(|_| "Invalid rigid body value")?;
    if path == "kind" && !BodyKind::OPTIONS.iter().any(|(_, k)| *k == next.kind) {
        return Err("Choose a known body type");
    }
    if path == "shape" && !BodyShape::OPTIONS.iter().any(|(_, k)| *k == next.shape) {
        return Err("Choose a known shape");
    }
    if matches!(path, "shape" | "radius" | "half_height" | "half_extents") {
        next.validate_dimensions()?;
    }
    if next.is_dynamic() {
        if matches!(path, "mass" | "kind") && (!next.mass.is_finite() || next.mass < 0.) {
            return Err("Mass must be finite and non-negative");
        }
        if matches!(path, "gravity_scale" | "kind") && !next.gravity_scale.is_finite() {
            return Err("Gravity scale must be finite");
        }
    }
    if !next.is_sensor {
        if matches!(path, "friction" | "is_sensor")
            && (!next.friction.is_finite() || next.friction < 0.)
        {
            return Err("Friction must be finite and non-negative");
        }
        if matches!(path, "restitution" | "is_sensor") && !(0.0..=1.0).contains(&next.restitution) {
            return Err("Restitution must be between 0 and 1");
        }
    }
    // 只把实际可存储的精度交给撤销历史，避免数值舍入产生空编辑。
    next.get_field(path).ok_or("Unknown rigid body field")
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
                        BodyKind::Static => "Static",
                        BodyKind::Dynamic => "Dynamic",
                        BodyKind::Kinematic => "Kinematic",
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
                        BodyShape::Auto => "Auto box",
                        BodyShape::Cuboid => "Box",
                        BodyShape::Ball => "Sphere",
                        BodyShape::Capsule => "Capsule",
                        BodyShape::Cylinder => "Cylinder",
                    },
                )
            }),
        ),
        ("is_sensor", Value::Bool(sensor)) => {
            let mut next = *sensor;
            ui.add_enabled_ui(editable, |ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                    ui.checkbox(&mut next, "Overlap only")
                        .on_hover_text("Detect overlaps without pushing other bodies");
                });
            });
            (editable && next != *sensor).then_some(Value::Bool(next))
        }
        _ if editable => {
            let edited = value_editor(ui, value, schema);
            if schema.name == "mass" && value.as_f32().is_some_and(|m| m <= 0.) {
                ui.colored_label(MUTED, "From density");
            }
            edited
        }
        _ => {
            ui.colored_label(MUTED, describe(value));
            None
        }
    }
}

pub(super) fn affects_shape(path: &str) -> bool {
    matches!(
        path,
        "shape" | "is_sensor" | "radius" | "half_height" | "half_extents"
    )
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
        ui: &egui::Ui,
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
                .ok_or("Missing rigid body")?;
            // 不把 0 截成肉眼看不出的极小正数。已有多处错误仍允许逐个改正。
            if body.validate_dimensions().is_ok() {
                let mut candidate = body.clone();
                candidate.set_field(&field.path, &field.value)?;
                candidate.validate_dimensions()?;
            }
        }
        let show = affects_shape(&field.path);
        super::gesture::field(ui, &mut self.state, entity, PhysicsBody::ID.0, field)?;
        if show && self.state.selected() == Some(entity) {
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
            ui.colored_label(GOLD, "Unknown type. Using dynamic.")
                .on_hover_text(&body.kind);
        }
        if !BodyShape::OPTIONS
            .iter()
            .any(|(_, token)| *token == body.shape)
        {
            ui.colored_label(GOLD, "Unknown shape. Using auto box.")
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
                        if !world.has::<Transform>(key)
                            && ui.button("Add Local Transform").clicked()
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
            "Box size uses world scale at creation, independent of mesh bounds."
        } else {
            "Local dimensions including capsule ends. Explicit values ignore scale."
        };
        ui.horizontal(|ui| {
            ui.colored_label(MUTED, "Actual size");
            ui.add(egui::Label::new(&size).truncate())
                .on_hover_text(format!("{x} × {y} × {z} m\n{hint}"));
        });
        ui.horizontal(|ui| {
            let color = if snapshot.sensor { GOLD } else { GREEN };
            if tool(ui, Icon::Cube, "Show Collider", color, self.show_collision)
                .on_hover_text("Selected body only. Green for solids, yellow for triggers.")
                .clicked()
            {
                self.show_collision = !self.show_collision;
            }
            if tool(ui, Icon::Focus, "Frame Collider", MUTED, false)
                .on_hover_text("Frame the collider. Press Home to reset the view.")
                .clicked()
            {
                self.show_collision = true;
                self.orbit.focus_bounds(entity, snapshot.bounds());
            }
        });
        None
    }
}
