//! 数值和向量组件共享反射约束，鼠标和键盘编辑经过同样的限幅。
use super::{egui, FieldSchema, Value};
use crate::app::theme::AXES;

/// 选项保存原始字段值。当前字符串未登记时只提示，等用户明确选择再提交。
pub(super) fn choice<'a>(
    ui: &mut egui::Ui,
    current: &str,
    editable: bool,
    options: impl Clone + Iterator<Item = (&'a str, &'a str)>,
) -> Option<Value> {
    let mut next = current;
    let label = options
        .clone()
        .find(|(value, _)| *value == current)
        .map_or("Unknown value", |(_, label)| label);
    ui.add_enabled_ui(editable, |ui| {
        egui::ComboBox::from_id_salt("field-choice")
            .width(ui.available_width())
            .selected_text(label)
            .show_ui(ui, |ui| {
                for (value, label) in options {
                    ui.selectable_value(&mut next, value, label)
                        .on_hover_text(value);
                }
            })
            .response
            .on_hover_text(current);
    });
    (editable && next != current).then(|| Value::String(next.into()))
}

pub(super) fn value_editor(
    ui: &mut egui::Ui,
    value: &Value,
    schema: &FieldSchema,
) -> Option<Value> {
    match value {
        Value::Bool(current) => {
            let mut edited = *current;
            ui.checkbox(&mut edited, "")
                .changed()
                .then_some(Value::Bool(edited))
        }
        Value::I64(current) => {
            let mut edited = *current;
            edit_number(ui, &mut edited, schema, 1.0).then_some(Value::I64(edited))
        }
        Value::F64(current) => {
            let mut edited = *current;
            edit_number(ui, &mut edited, schema, 0.01).then_some(Value::F64(edited))
        }
        Value::String(current) => {
            let mut edited = current.clone();
            ui.add(
                egui::TextEdit::singleline(&mut edited)
                    .desired_width((ui.available_width() - 10.).max(20.)),
            )
            .changed()
            .then_some(Value::String(edited))
        }
        Value::Entity(current) => {
            ui.label(format!("entity {current}"));
            None
        }
        Value::Vec2(current) => {
            let mut edited = *current;
            edit_vector(ui, &mut edited, schema).then_some(Value::Vec2(edited))
        }
        Value::Vec3(current) => {
            let mut edited = *current;
            edit_vector(ui, &mut edited, schema).then_some(Value::Vec3(edited))
        }
        Value::Vec4(current) => {
            let mut edited = *current;
            edit_vector(ui, &mut edited, schema).then_some(Value::Vec4(edited))
        }
        Value::Quat(current) => {
            let mut edited = *current;
            edit_vector(ui, &mut edited, schema).then_some(Value::Quat(edited))
        }
        Value::List(_) | Value::Struct(_) | Value::Map(_) | Value::Enum { .. } => {
            unreachable!("Nested fields already expanded")
        }
    }
}

// 插件标量以 f32 声明，反射统一扩展到 f64。按原精度显示，同时保留更高精度的约束。
pub(super) fn number(schema: &FieldSchema, v: f64) -> String {
    if schema.ty == "f32" && f64::from(v as f32) == v {
        (v as f32).to_string()
    } else {
        v.to_string()
    }
}

pub(super) fn describe_field(schema: &FieldSchema, value: &Value) -> String {
    match value {
        Value::F64(v) => number(schema, *v),
        _ => crate::app::theme::describe(value),
    }
}

fn edit_number<N: egui::emath::Numeric + PartialEq>(
    ui: &mut egui::Ui,
    value: &mut N,
    schema: &FieldSchema,
    default_step: f64,
) -> bool {
    let step = schema.step.unwrap_or(default_step);
    let precision = schema.step.map(|v| number(schema, v));
    drag(
        ui,
        value,
        step,
        precision.as_deref(),
        schema.min.zip(schema.max),
    )
}

pub(super) fn bounded(ui: &mut egui::Ui, value: &mut f32, step: f64, min: f32, max: f32) -> bool {
    drag(
        ui,
        value,
        step,
        Some(&step.to_string()),
        Some((min.into(), max.into())),
    )
}

fn drag<N: egui::emath::Numeric + PartialEq>(
    ui: &mut egui::Ui,
    value: &mut N,
    step: f64,
    precision: Option<&str>,
    bounds: Option<(f64, f64)>,
) -> bool {
    let before = *value;
    let mut drag = egui::DragValue::new(value).speed(step);
    if let Some(step) = precision.filter(|_| !N::INTEGRAL) {
        // 保留方向键步进所需的小数位，拖动仍使用 egui 的智能取整。
        drag = drag.min_decimals(
            step.split_once('.')
                .map_or(0, |(_, digits)| digits.len().min(15)),
        );
    }
    if let Some((min, max)) = bounds {
        // 快照只在用户操作后修改，单纯显示时保留原值。
        drag = drag.range(min..=max).clamp_existing_to_range(false);
    }
    let response = ui.add(drag);
    if response.gained_focus() {
        // 点击后再排一次文本输入态，让紧随点击的首个方向键只调数值，不跳到相邻字段。
        ui.ctx().request_discard("Numeric input focus");
    }
    if !response.changed() {
        return false;
    }
    if let Some((min, max)) = bounds {
        // egui 0.30 的方向键步进发生在控件内部限幅之后。
        let number = value.to_f64();
        if number < min || number > max {
            *value = N::from_f64(number.clamp(min, max));
        }
    }
    *value != before
}

fn edit_vector(ui: &mut egui::Ui, values: &mut [f64], schema: &FieldSchema) -> bool {
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = 3.;
    let cell = ((ui.available_width() + 3.) / values.len() as f32 - 3.).max(24.);
    for (i, value) in values.iter_mut().enumerate() {
        ui.allocate_ui(egui::vec2(cell, 21.), |ui| {
            ui.set_width(cell);
            let mut bounds = ui.max_rect();
            bounds.set_width(cell);
            ui.set_clip_rect(ui.clip_rect().intersect(bounds));
            ui.spacing_mut().interact_size.x = cell;
            ui.spacing_mut().button_padding.x = 2.;
            changed |= edit_number(ui, value, schema, 0.01);
        })
        .response
        .on_hover_ui(|ui| {
            ui.colored_label(AXES[i], format!("{}  {}", ["X", "Y", "Z", "W"][i], value));
        });
    }
    changed
}
