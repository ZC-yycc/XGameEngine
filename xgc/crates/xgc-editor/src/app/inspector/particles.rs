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

mod snapshot;

pub(super) fn label(id: u32, path: &str) -> Option<&'static str> {
    if id != ParticleEmitter::ID.0 {
        return None;
    }
    Some(match path {
        "emitting" => "连续发射",
        "rate" => "每秒发射",
        "max_particles" => "数量上限",
        "lifetime" => "寿命 (s)",
        "speed" => "初速 (m/s)",
        "gravity" => "重力 (m/s²)",
        "start_color" => "起始颜色",
        "seed" => "随机种子",
        "config" => "配置原文",
        _ => return None,
    })
}

pub(super) fn prepare(component: &mut ComponentRow) {
    for field in &mut component.fields {
        let s = &mut field.schema;
        s.group = Some(
            match s.name.as_str() {
                "lifetime" | "speed" | "gravity" => "运动",
                "start_color" => "外观",
                _ => "发射",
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
        .on_hover_text(format!("线性 RGB  {}  {}  {}", rgba[0], rgba[1], rgba[2]))
        .changed()
    {
        for i in 0..3 {
            rgba[i] = rgb[i] * intensity;
        }
        changed = true;
    }
    ui.colored_label(MUTED, "A").on_hover_text("不透明度");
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
    ui.colored_label(MUTED, "至");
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
            .on_hover_text("请输入 0 到 9223372036854775807 的整数");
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
    ("end_color", "结束颜色", "外观"),
    ("start_size", "起始半径 (m)", "外观"),
    ("end_size", "结束半径 (m)", "外观"),
    ("blend", "混合方式", "外观"),
    ("shape", "形状", "发射区域"),
    ("radius", "半径 (m)", "发射区域"),
    ("half_extents", "半边长 (m)", "发射区域"),
    ("direction", "方向", "方向与阻力"),
    ("spread", "扩散半角 (°)", "方向与阻力"),
    ("drag", "阻力", "方向与阻力"),
    ("duration", "持续时间 (s)", "发射周期"),
    ("looping", "循环", "发射周期"),
];

fn visible(key: &str, label: &str, group: &str, query: &str) -> bool {
    key.contains(query)
        || label.to_lowercase().contains(query)
        || group.contains(query)
        || (matches!(key, "radius" | "half_extents") && matches!(query, "shape" | "形状"))
        || (key == "shape"
            && ["radius", "half_extents", "半径", "半边长"]
                .iter()
                .any(|s| s.contains(query)))
        || (key == "duration" && ("looping".contains(query) || "循环".contains(query)))
}

pub(super) fn matches(query: &str) -> bool {
    "config".contains(query)
        || "配置原文".contains(query)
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
                [("alpha", "透明"), ("add", "叠加")].into_iter(),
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
            let current = match c.shape {
                EmissionShape::Point => "point",
                EmissionShape::Sphere { .. } => "sphere",
                EmissionShape::Box { .. } => "box",
            };
            if let Some(Value::String(next)) = choice(
                ui,
                current,
                true,
                [("point", "点"), ("sphere", "球体"), ("box", "盒体")].into_iter(),
            ) {
                c.shape = match next.as_str() {
                    "box" => EmissionShape::Box {
                        half_extents: [0.5; 3],
                    },
                    "sphere" => ParticleConfig::default().shape,
                    _ => EmissionShape::Point,
                };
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
                ui.colored_label(MUTED, "不限");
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
    if let Ok(mut c) = config {
        let mut group = if all || "外观".contains(query) || "颜色".contains(query) {
            "外观"
        } else {
            ""
        };
        let mut changed = false;
        for &(key, label, title) in SETTINGS {
            if !all && !visible(key, label, title, query) {
                continue;
            }
            match key {
                "radius" if !matches!(c.shape, EmissionShape::Sphere { .. }) => continue,
                "half_extents" if !matches!(c.shape, EmissionShape::Box { .. }) => continue,
                "looping" if c.duration <= 0. => continue,
                _ => (),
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
        if changed && controls.editable {
            next = Some(ParticleEmitter::config_ron(&c));
        }
    } else {
        ui.colored_label(GOLD, "请先检查配置原文")
            .on_hover_text("预览沿用模拟器的容错规则，原文已保留");
    }
    if all || "config".contains(query) || "配置原文".contains(query) || config.is_err() {
        if let Some(raw) = snapshot::draw(ui, field, controls, config.is_err()) {
            next = Some(raw);
        }
    }
    next.filter(|text| text != raw).map(|text| FieldEdit {
        path: "config".into(),
        value: Value::String(text),
    })
}
