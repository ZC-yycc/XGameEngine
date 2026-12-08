//! Inspector 只按反射 schema 绘制字段，遍历结束后才提交命令。

use std::cell::Cell;

use eframe::egui;
use xgc_reflect::{FieldSchema, Value};

use super::EditorApp;

mod containers;

#[cfg(test)]
mod tests;

struct FieldEdit {
    path: String,
    value: Value,
}

enum InspectorAction {
    Add(String),
    Remove { component: u32, name: String },
    Edit { component: u32, field: FieldEdit },
    Revert { component: u32, path: String },
}

#[derive(Clone, Copy)]
struct FieldControls<'a> {
    editable: bool,
    revert_path: Option<&'a Cell<Option<String>>>,
}

impl EditorApp<'_> {
    pub(super) fn inspector(&mut self, ui: &mut egui::Ui) {
        ui.heading("Inspector");
        let Some(entity) = self.state.selected() else {
            ui.label("未选择实体");
            return;
        };
        ui.label(format!("Entity {}", entity.raw()));
        let editable = !self.state.is_playing();
        let can_revert = self.state.can_revert_prefab();
        let mut action = None;
        ui.add_enabled_ui(editable, |ui| {
            egui::ComboBox::from_id_salt("xgc-add-component")
                .selected_text("Add Component")
                .show_ui(ui, |ui| {
                    for name in self.state.component_names() {
                        if ui.selectable_label(false, &name).clicked() {
                            action.get_or_insert(InspectorAction::Add(name));
                        }
                    }
                });
        });
        egui::ScrollArea::vertical().show(ui, |ui| {
            for component in self.state.inspector() {
                ui.push_id((entity.raw(), component.id), |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(&component.name);
                        if ui
                            .add_enabled(editable, egui::Button::new("Remove").small())
                            .clicked()
                        {
                            action.get_or_insert(InspectorAction::Remove {
                                component: component.id,
                                name: component.name.clone(),
                            });
                        }
                    });
                    let fields = component
                        .fields
                        .iter()
                        .map(|field| (&field.schema, &field.value));
                    let revert_path = Cell::new(None);
                    let controls = FieldControls {
                        editable,
                        revert_path: can_revert.then_some(&revert_path),
                    };
                    if let Some(field) = field_rows(ui, fields, "", controls) {
                        action.get_or_insert(InspectorAction::Edit {
                            component: component.id,
                            field,
                        });
                    }
                    if let Some(path) = revert_path.into_inner() {
                        action.get_or_insert(InspectorAction::Revert {
                            component: component.id,
                            path,
                        });
                    }
                    ui.separator();
                });
            }
        });
        // 所有控件看同一份快照，容器结构改动等遍历结束再提交。
        if let Some(action) = action {
            self.status = match action {
                InspectorAction::Add(name) => Some(match self.state.add_component(entity, &name) {
                    Ok(()) => format!("已添加 {name}"),
                    Err(err) => err,
                }),
                InspectorAction::Remove { component, name } => {
                    Some(match self.state.remove_component(entity, component) {
                        Ok(()) => format!("已移除 {name}"),
                        Err(err) => err,
                    })
                }
                InspectorAction::Edit { component, field } => self
                    .state
                    .edit_field(entity, component, &field.path, field.value)
                    .err(),
                InspectorAction::Revert { component, path } => Some(
                    match self.state.revert_prefab_field(entity, component, &path) {
                        Ok(true) => format!("已还原 {path}"),
                        Ok(false) => format!("{path} 已与预制体来源一致"),
                        Err(err) => err,
                    },
                ),
            };
            ui.ctx().request_repaint();
        }
    }
}

fn field_rows<'a>(
    ui: &mut egui::Ui,
    fields: impl Iterator<Item = (&'a FieldSchema, &'a Value)>,
    parent: &str,
    controls: FieldControls<'_>,
) -> Option<FieldEdit> {
    let fields: Vec<_> = fields.collect();
    let mut shown = std::collections::BTreeSet::new();
    let mut edit = None;
    let mut draw = |ui: &mut egui::Ui, (schema, value): &(&FieldSchema, &Value)| {
        let name = &schema.name;
        let qualified;
        let path = if parent.is_empty() {
            name.as_str()
        } else {
            qualified = format!("{parent}.{name}");
            &qualified
        };
        if let Some(next) = field_row(ui, schema, value, name, path, controls) {
            edit.get_or_insert(next);
        }
    };
    for field @ (schema, _) in &fields {
        // 同名组只在首次出现的位置绘制，组内保留声明顺序和原字段路径。
        if let Some(group) = schema.group.as_deref() {
            if shown.insert(group) {
                ui.strong(group);
                for member in fields
                    .iter()
                    .filter(|(schema, _)| schema.group.as_deref() == Some(group))
                {
                    draw(ui, member);
                }
            }
        } else {
            draw(ui, field);
        }
    }
    edit
}

fn field_row(
    ui: &mut egui::Ui,
    schema: &FieldSchema,
    value: &Value,
    label: &str,
    path: &str,
    mut controls: FieldControls<'_>,
) -> Option<FieldEdit> {
    controls.editable &= !schema.read_only;
    ui.push_id(path, |ui| match value {
        Value::Struct(fields) => {
            let response = egui::CollapsingHeader::new(label)
                .default_open(true)
                .show(ui, |ui| {
                    let fields = schema
                        .fields
                        .iter()
                        .filter_map(|child| fields.get(&child.name).map(|value| (child, value)));
                    field_rows(ui, fields, path, controls)
                });
            field_menu(response.header_response, schema, path, controls);
            response.body_returned.flatten()
        }
        Value::List(items) => list_rows(ui, schema, items, label, path, controls),
        Value::Map(entries) => containers::map_rows(ui, schema, entries, label, path, controls),
        Value::Enum { variant, payload } => {
            containers::enum_rows(ui, schema, (variant, payload), label, path, controls)
        }
        leaf => {
            ui.horizontal(|ui| {
                let label = match &schema.unit {
                    Some(unit) => format!("{label} ({}, {unit})", schema.ty),
                    None => format!("{label} ({})", schema.ty),
                };
                let response = ui.add(egui::Label::new(label).sense(field_label_sense(controls)));
                field_menu(response, schema, path, controls);
                ui.add_enabled_ui(controls.editable, |ui| value_editor(ui, leaf, schema))
                    .inner
                    .filter(|_| controls.editable)
                    .map(|value| FieldEdit {
                        path: path.to_string(),
                        value,
                    })
            })
            .inner
        }
    })
    .inner
}

fn list_rows(
    ui: &mut egui::Ui,
    schema: &FieldSchema,
    items: &[Value],
    label: &str,
    path: &str,
    controls: FieldControls<'_>,
) -> Option<FieldEdit> {
    let response = egui::CollapsingHeader::new(format!("{label} ({})", items.len()))
        .id_salt("list")
        .default_open(true)
        .show(ui, |ui| {
            let element = schema.element.as_deref()?;
            let mut edit = None;
            for (index, value) in items.iter().enumerate() {
                let index_label = format!("[{index}]");
                let item_path = format!("{path}{index_label}");
                if let Some(item_edit) =
                    field_row(ui, element, value, &index_label, &item_path, controls)
                {
                    edit.get_or_insert(item_edit);
                }
                if ui
                    .add_enabled(
                        controls.editable,
                        egui::Button::new(format!("Remove {index_label}")).small(),
                    )
                    .clicked()
                {
                    let mut next = items.to_vec();
                    next.remove(index);
                    edit.get_or_insert(FieldEdit {
                        path: path.to_string(),
                        value: Value::List(next),
                    });
                }
            }
            if ui
                .add_enabled(controls.editable, egui::Button::new("Add item").small())
                .clicked()
            {
                let mut next = items.to_vec();
                next.push(element.default.clone());
                edit.get_or_insert(FieldEdit {
                    path: path.to_string(),
                    value: Value::List(next),
                });
            }
            edit
        });
    field_menu(response.header_response, schema, path, controls);
    response.body_returned.flatten()
}

fn field_label_sense(controls: FieldControls<'_>) -> egui::Sense {
    if controls.editable && controls.revert_path.is_some() {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    }
}

fn field_menu(
    response: egui::Response,
    schema: &FieldSchema,
    path: &str,
    controls: FieldControls<'_>,
) {
    if let Some(revert_path) = controls.revert_path.filter(|_| controls.editable) {
        response.context_menu(|ui| {
            if ui.button("Revert field").clicked() {
                revert_path.set(Some(path.to_owned()));
                ui.close_menu();
            }
        });
    }
    show_metadata(response, schema);
}

fn show_metadata(response: egui::Response, schema: &FieldSchema) {
    let mut details = schema.doc.clone();
    if let (Some(min), Some(max)) = (schema.min, schema.max) {
        if !details.is_empty() {
            details.push('\n');
        }
        details.push_str(&format!("Range {min}–{max}"));
    }
    if let Some(step) = schema.step {
        if !details.is_empty() {
            details.push('\n');
        }
        details.push_str(&format!("Step {step}"));
    }
    if schema.read_only {
        if !details.is_empty() {
            details.push('\n');
        }
        details.push_str("Read only");
    }
    if !details.is_empty() {
        response.on_hover_text(details);
    }
}

fn value_editor(ui: &mut egui::Ui, value: &Value, schema: &FieldSchema) -> Option<Value> {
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
            ui.add(egui::TextEdit::singleline(&mut edited).desired_width(ui.available_width()))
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
    for value in values {
        changed |= edit_number(ui, value, schema, 0.01);
    }
    changed
}
