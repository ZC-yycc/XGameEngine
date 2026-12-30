//! 常用参数照常提交反射字段。其余参数仅在明确修改时生成一次 config 命令。
use super::{
    details, egui, leaf_row, value_editor,
    values::{bounded, choice},
    Component, ComponentRow, FieldControls, FieldEdit, FieldSchema, Value,
};
use crate::app::theme::*;
use egui::Ui;
use xgc_world::{
    EmissionShape, ParticleBlend, ParticleConfig, ParticleEmitter, MAX_PARTICLES_LIMIT,
};

pub(super) mod group;
mod snapshot;
pub(in crate::app) use snapshot::Draft;

pub(super) fn label(id: u32, path: &str) -> Option<&'static str> {
    if id != ParticleEmitter::ID.0 {
        return None;
    }
    Some(match path {
        "emitting" => "Continuous",
        "rate" => "Rate per second",
        "max_particles" => "Max particles",
        "lifetime" => "Lifetime (s)",
        "speed" => "Speed (m/s)",
        "gravity" => "Gravity (m/s²)",
        "start_color" => "Start color",
        "seed" => "Random seed",
        "config" => "Raw configuration",
        _ => return None,
    })
}

pub(super) fn independent(path: &str) -> bool {
    path != "config" && label(ParticleEmitter::ID.0, path).is_some()
}

// 完整候选值由多选入口逐个合成。只检查这个独立字段，不解析或改写各对象的原文。
// 使用运行时的限幅和区间排序判断能否原样生效，避免移动一个端点时悄悄交换另一端。
pub(super) fn checked_value(path: &str, value: &Value) -> Result<Value, &'static str> {
    if !independent(path) {
        return Err("Select one emitter to edit its configuration");
    }
    let mut probe = ParticleEmitter::default();
    probe
        .set_field(path, value)
        .map_err(|_| "Invalid particle value")?;
    let effective = probe.resolved();
    match path {
        "rate" if effective.rate != probe.rate => return Err("Rate must be between 0 and 100000"),
        "max_particles" if effective.max_particles != probe.max_particles => {
            return Err("Max particles exceeds the simulation limit")
        }
        "lifetime" if effective.lifetime != probe.lifetime => {
            return Err("Lifetime must be ordered within 0.001 to 10000 seconds")
        }
        "speed" if effective.speed != probe.speed => {
            return Err("Speed must be ordered within 0 to 10000 m/s")
        }
        "gravity" if effective.gravity != probe.gravity => {
            return Err("Gravity must be within -10000 to 10000 on each axis")
        }
        "start_color" if effective.start_color != probe.start_color => {
            return Err("Use RGB from 0 to 64 and opacity from 0 to 1")
        }
        _ => (),
    }
    probe.get_field(path).ok_or("Unknown particle field")
}

pub(super) fn prepare(component: &mut ComponentRow) {
    for field in &mut component.fields {
        let s = &mut field.schema;
        s.group = Some(
            match s.name.as_str() {
                "lifetime" | "speed" | "gravity" => "Motion",
                "start_color" => "Appearance",
                _ => "Emission",
            }
            .into(),
        );
        let limits = match s.name.as_str() {
            "rate" => Some((0., 1e5, 0.1)),
            "max_particles" => Some((0., f64::from(MAX_PARTICLES_LIMIT), 1.)),
            "gravity" => Some((-1e4, 1e4, 0.01)),
            _ => None,
        };
        if let Some((min, max, step)) = limits {
            s.min = Some(min);
            s.max = Some(max);
            s.step = Some(step);
        }
    }
}

// 颜色按线性 RGB 交给拾色器，保留原来的 HDR 倍率。透明度单独提交，完全透明仍能调色。
fn color(ui: &mut Ui, rgba: &mut [f32; 4]) -> bool {
    let mut changed = false;
    let intensity = rgba[..3].iter().copied().fold(1., f32::max);
    let mut rgb = std::array::from_fn(|i| rgba[i] / intensity);
    if ui
        .color_edit_button_rgb(&mut rgb)
        .on_hover_text(format!("Linear RGB  {}  {}  {}", rgba[0], rgba[1], rgba[2]))
        .changed()
    {
        for i in 0..3 {
            rgba[i] = rgb[i] * intensity;
        }
        changed = true;
    }
    ui.colored_label(MUTED, "A").on_hover_text("Opacity");
    changed | bounded(ui, &mut rgba[3], 0.01, 0., 1.)
}

fn interval(ui: &mut Ui, [mut start, mut end]: [f32; 2], lower: f32) -> Option<Value> {
    if start > end {
        std::mem::swap(&mut start, &mut end);
    }
    start = start.clamp(lower, 1e4);
    end = end.clamp(lower, 1e4);
    ui.spacing_mut().item_spacing.x = 3.;
    ui.spacing_mut().button_padding.x = 4.;
    let left = bounded(ui, &mut start, 0.01, lower, end);
    ui.colored_label(MUTED, "to");
    let right = bounded(ui, &mut end, 0.01, start, 1e4);
    (left || right).then(|| Value::Vec2([start.into(), end.into()]))
}

fn seed(ui: &mut Ui, current: i64) -> Option<Value> {
    // 不经 DragValue 的 f64 中间值，超过 2^53 的相邻种子仍可准确输入。
    let id = ui.make_persistent_id(("seed", current));
    let mut input = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| current.to_string());
    let field = ui.add(egui::TextEdit::singleline(&mut input).desired_width(ui.available_width()));
    let value = input.parse::<i64>().ok().filter(|&v| v >= 0);
    if value.is_none() {
        ui.painter()
            .rect_stroke(field.rect, 2., egui::Stroke::new(1., GOLD));
        field
            .clone()
            .on_hover_text("Enter an integer from 0 to 9223372036854775807");
    }
    if field.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            return value.filter(|v| *v != current).map(Value::I64);
        }
    } else if field.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, input));
    }
    None
}

pub(super) fn draw(
    ui: &mut Ui,
    schema: &FieldSchema,
    value: &Value,
    editable: bool,
) -> Option<Value> {
    ui.add_enabled_ui(editable, |ui| match (schema.name.as_str(), value) {
        ("lifetime", Value::Vec2(pair)) => interval(ui, pair.map(|v| v as f32), 0.001),
        ("speed", Value::Vec2(pair)) => interval(ui, pair.map(|v| v as f32), 0.),
        ("start_color", Value::Vec4(rgba)) => {
            let mut next = rgba.map(|v| v as f32);
            color(ui, &mut next).then(|| Value::Vec4(next.map(f64::from)))
        }
        ("seed", Value::I64(n)) => seed(ui, *n),
        _ => value_editor(ui, value, schema),
    })
    .inner
    .filter(|_| editable)
}

// 这些控件共享配置原文的保存路径和还原入口，不声明虚构的反射字段。
const SETTINGS: &[(&str, &str, &str)] = &[
    ("end_color", "End color", "Appearance"),
    ("start_size", "Start radius (m)", "Appearance"),
    ("end_size", "End radius (m)", "Appearance"),
    ("blend", "Blend mode", "Appearance"),
    ("shape", "Shape", "Emitter shape"),
    ("radius", "Radius (m)", "Emitter shape"),
    ("half_extents", "Half extents (m)", "Emitter shape"),
    ("direction", "Direction", "Direction & drag"),
    ("spread", "Half angle (°)", "Direction & drag"),
    ("drag", "Drag", "Direction & drag"),
    ("duration", "Duration (s)", "Cycle"),
    ("looping", "Loop", "Cycle"),
];

fn visible(key: &str, label: &str, group: &str, query: &str) -> bool {
    query.strip_prefix("config.") == Some(key)
        || key.contains(query)
        || label.to_lowercase().contains(query)
        || group.to_lowercase().contains(query)
        || (matches!(key, "radius" | "half_extents") && query == "shape")
        || (key == "shape"
            && ["radius", "half_extents", "Radius", "Half extents"]
                .iter()
                .any(|s| s.to_lowercase().contains(query)))
        || (key == "duration" && "looping".contains(query))
}

pub(super) fn matches(query: &str) -> bool {
    "config".contains(query)
        || "raw configuration".contains(query)
        || SETTINGS.iter().any(|&(k, l, g)| visible(k, l, g, query))
}

fn vector(ui: &mut Ui, values: &mut [f32; 3], min: f32) -> bool {
    let cell = ((ui.available_width() - 6.) / 3.).max(26.);
    ui.spacing_mut().item_spacing.x = 3.;
    let mut edited = false;
    for (axis, v) in values.iter_mut().enumerate() {
        ui.allocate_ui(egui::vec2(cell, 22.), |ui| {
            ui.set_width(cell);
            ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
            ui.spacing_mut().interact_size.x = cell;
            ui.spacing_mut().button_padding.x = 2.;
            edited |= bounded(ui, v, 0.01, min, 1e4);
        })
        .response
        .on_hover_text(format!("{}  {v}", ["X", "Y", "Z"][axis]));
    }
    edited
}

const DEFAULT_EXTENTS: [f32; 3] = [0.5; 3];

fn shape_name(shape: EmissionShape) -> &'static str {
    match shape {
        EmissionShape::Point => "Point",
        EmissionShape::Sphere { .. } => "Sphere",
        EmissionShape::Box { .. } => "Box",
    }
}

fn shape_defaults(name: &str) -> EmissionShape {
    match name {
        "Sphere" => ParticleConfig::default().shape,
        "Box" => EmissionShape::Box {
            half_extents: DEFAULT_EXTENTS,
        },
        _ => EmissionShape::Point,
    }
}

fn inactive(key: &str, c: &ParticleConfig) -> Option<&'static str> {
    match key {
        "radius" if !matches!(c.shape, EmissionShape::Sphere { .. }) => {
            Some("Choose Sphere for all emitters first.")
        }
        "half_extents" if !matches!(c.shape, EmissionShape::Box { .. }) => {
            Some("Choose Box for all emitters first.")
        }
        "looping" if c.duration <= 0. => Some("Set a positive duration first."),
        _ => None,
    }
}

fn direction_valid(c: &ParticleConfig) -> bool {
    let squared = c.direction.iter().map(|v| v * v).sum::<f32>();
    squared.is_finite() && squared.sqrt() >= 1e-6
}

fn setting(ui: &mut Ui, key: &str, c: &mut ParticleConfig) -> bool {
    match key {
        "end_color" => color(ui, &mut c.end_color),
        "start_size" => bounded(ui, &mut c.start_size, 0.01, 0., 1e4),
        "end_size" => bounded(ui, &mut c.end_size, 0.01, 0., 1e4),
        "blend" => {
            let current = if c.blend == ParticleBlend::Alpha {
                "alpha"
            } else {
                "add"
            };
            if let Some(Value::String(next)) = choice(
                ui,
                current,
                true,
                [("alpha", "Alpha"), ("add", "Additive")].into_iter(),
            ) {
                c.blend = if next == "alpha" {
                    ParticleBlend::Alpha
                } else {
                    ParticleBlend::Additive
                };
                return true;
            }
            false
        }
        "shape" => {
            if let Some(Value::String(next)) = choice(
                ui,
                shape_name(c.shape),
                true,
                ["Point", "Sphere", "Box"]
                    .into_iter()
                    .map(|name| (name, name)),
            ) {
                c.shape = shape_defaults(&next);
                return true;
            }
            false
        }
        "radius" => {
            if let EmissionShape::Sphere { radius } = &mut c.shape {
                bounded(ui, radius, 0.01, 0., 1e4)
            } else {
                false
            }
        }
        "half_extents" => {
            if let EmissionShape::Box { half_extents } = &mut c.shape {
                vector(ui, half_extents, 0.)
            } else {
                false
            }
        }
        "direction" => vector(ui, &mut c.direction, -1e4),
        "spread" => bounded(ui, &mut c.spread, 0.1, 0., 180.),
        "drag" => bounded(ui, &mut c.drag, 0.01, 0., 1e3),
        "duration" => {
            let edited = bounded(ui, &mut c.duration, 0.01, 0., 1e5);
            if c.duration == 0. {
                ui.colored_label(MUTED, "Unlimited");
            }
            edited
        }
        "looping" => ui.checkbox(&mut c.looping, "").changed(),
        _ => unreachable!(),
    }
}

pub(super) fn extras(
    ui: &mut Ui,
    component: &ComponentRow,
    controls: FieldControls<'_>,
    query: &str,
    all: bool,
    entity: xgc_base::EntityId,
    draft: &mut Option<Draft>,
) -> Option<FieldEdit> {
    let field = component
        .fields
        .iter()
        .find(|f| f.schema.name == "config")?;
    let Value::String(raw) = &field.value else {
        return None;
    };
    let mut next = None;
    let config = ParticleConfig::parse_for_edit(raw);
    let invalid = config.is_err();
    if let Ok(mut c) = config {
        let mut group = if all || "appearance".contains(query) || "color".contains(query) {
            "Appearance"
        } else {
            ""
        };
        let original_direction = c.direction;
        let mut changed = false;
        for &(key, label, title) in SETTINGS {
            if !all && !visible(key, label, title, query) {
                continue;
            }
            if inactive(key, &c).is_some() {
                continue;
            }
            if group != title {
                ui.strong(title);
                group = title;
            }
            ui.push_id(key, |ui| {
                let mut row = leaf_row(ui);
                let width = details::column_width(&row);
                row.allocate_ui(egui::vec2(width, 22.), |ui| {
                    ui.set_width(width);
                    ui.add(egui::Label::new(egui::RichText::new(label).color(MUTED)).truncate())
                        .on_hover_text(format!("{label}  config  {key}"));
                });
                changed |= row
                    .add_enabled_ui(controls.editable, |ui| setting(ui, key, &mut c))
                    .inner;
            });
        }
        // 方向退化时运行层自动转向 +Y。不能把这个运行回退值当成作者输入。
        let warning = ui.make_persistent_id(("direction-warning", entity, raw));
        if changed && controls.editable {
            let valid = c.direction == original_direction || direction_valid(&c);
            ui.data_mut(|d| d.insert_temp(warning, !valid));
            if valid {
                next = Some(ParticleEmitter::config_ron(&c));
            }
        }
        if (all || visible("direction", "Direction", "Direction & drag", query))
            && ui.data(|d| d.get_temp::<bool>(warning).unwrap_or(false))
        {
            ui.colored_label(GOLD, "Direction must be nonzero. Previous value kept.");
        }
    } else {
        ui.colored_label(GOLD, "Check the raw configuration first")
            .on_hover_text("Preview uses simulation defaults. Source preserved.");
    }
    if all || "config".contains(query) || "raw configuration".contains(query) || invalid {
        if let Some(raw) = snapshot::draw(ui, field, controls, invalid, entity, draft) {
            next = Some(raw);
        }
    }
    next.filter(|text| text != raw).map(|text| FieldEdit {
        path: "config".into(),
        value: Value::String(text),
    })
}
impl super::EditorApp<'_> {
    pub(in crate::app) fn write_curve(
        &mut self,
        ui: &Ui,
        id: xgc_base::EntityId,
        c: &ParticleConfig,
    ) {
        let field = FieldEdit {
            path: "config".into(),
            value: Value::String(ParticleEmitter::config_ron(c)),
        };
        self.status = self.submit_field(ui, id, ParticleEmitter::ID.0, field);
    }

    pub(super) fn submit_field(
        &mut self,
        ui: &Ui,
        entity: xgc_base::EntityId,
        component: u32,
        field: FieldEdit,
    ) -> Option<String> {
        let applied = component == ParticleEmitter::ID.0
            && field.path == "config"
            && self.windows.particle_draft.as_ref().is_some_and(|d| {
                d.entity == entity && matches!(&field.value,Value::String(v) if v==&d.text)
            });
        let error = super::gesture::field(ui, &mut self.state, entity, component, field).err();
        if applied && error.is_none() {
            self.windows.particle_draft = None;
        }
        error
    }
}
