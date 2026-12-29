//! 数值和向量组件共享反射约束，鼠标和键盘编辑经过同样的限幅。
use super::{egui, FieldSchema, Value};
use crate::app::theme::AXES;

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
            unreachable!("容器字段已递归展开")
        }
    }
}

fn edit_number<N: egui::emath::Numeric + PartialEq>(
    ui: &mut egui::Ui,
    value: &mut N,
    schema: &FieldSchema,
    default_step: f64,
) -> bool {
    let before = *value;
    let step = schema.step.unwrap_or(default_step);
    let mut drag = egui::DragValue::new(value).speed(step);
    if schema.step.is_some() && !N::INTEGRAL {
        // 保留方向键步进所需的小数位，拖动仍使用 egui 的智能取整。
        let precision = step
            .to_string()
            .split_once('.')
            .map_or(0, |(_, digits)| digits.len().min(15));
        drag = drag.min_decimals(precision);
    }
    let bounds = schema.min.zip(schema.max);
    if let Some((min, max)) = bounds {
        // 快照只在用户操作后修改，单纯显示时保留原值。
        drag = drag.range(min..=max).clamp_existing_to_range(false);
    }
    if !ui.add(drag).changed() {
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
