//! Inspector 只按反射 schema 绘制字段，遍历结束后才提交命令。

use crate::resource_ops::Binding;
use std::cell::Cell;
use xgc_world::{GlobalTransform, MeshRenderer};

use eframe::egui;
use xgc_reflect::{FieldSchema, Value};

use super::{
    resource_picker::{ResourceAction, ResourceField},
    theme::*,
    EditorApp,
};
use xgc_reflect::Component;

mod containers;
mod scripts;

#[cfg(test)]
mod tests;

struct FieldEdit {
    path: String,
    value: Value,
}

enum InspectorAction {
    Resource(Binding, ResourceAction),
    Add(String),
    Remove { component: u32, name: String },
    Edit { component: u32, field: FieldEdit },
    Revert { component: u32, path: String },
}

#[derive(Clone, Copy)]
struct FieldControls<'a> {
    resource: Option<ResourceField<'a>>,
    editable: bool,
    revert_path: Option<&'a Cell<Option<String>>>,
}

impl EditorApp<'_> {
    pub(super) fn inspector(&mut self, ui: &mut egui::Ui) {
        let components = self.state.inspector();
        heading(ui, Icon::Details, "Inspector", components.len());
        let Some(entity) = self.state.selected() else {
            ui.add_space(40.);
            ui.vertical_centered(|ui| {
                icon(ui, Icon::Cube, MUTED);
                ui.colored_label(MUTED, "Select an object to inspect");
            });
            return;
        };
        let editable = !self.state.is_playing();
        let can_revert = self.state.can_revert_prefab();
        let mut action = None;
        ui.horizontal(|ui| {
            icon(ui, Icon::Cube, BLUE);
            let width = (ui.available_width() - 142.).max(40.);
            ui.allocate_ui(egui::vec2(width, 22.), |ui| {
                ui.set_width(width);
                ui.add(egui::Label::new(format!("Entity {}", entity.raw())).truncate());
                if let Some(key) = self.state.world().key(entity) {
                    let name = self.state.entity_row(entity, key).name;
                    ui.add(
                        egui::Label::new(egui::RichText::new(format!("· {name}")).color(MUTED))
                            .truncate(),
                    )
                    .on_hover_text(name);
                }
            });
            ui.add_enabled_ui(editable, |ui| {
                egui::ComboBox::from_id_salt("xgc-add-component")
                    .selected_text("Add Component")
                    .show_ui(ui, |ui| {
                        for name in self.state.component_names() {
                            let available = !components.iter().any(|c| c.name == name);
                            if ui
                                .add_enabled(available, egui::Button::new(&name).frame(false))
                                .clicked()
                            {
                                action.get_or_insert(InspectorAction::Add(name));
                                ui.close_menu();
                            }
                        }
                    });
            });
        });
        let filter = search(ui, &mut self.field_query, "Search properties");
        let query = self.field_query.trim().to_lowercase();
        ui.spacing_mut().item_spacing.y = 3.;
        let mut panel = egui::ScrollArea::vertical()
            .id_salt(("properties", entity))
            .auto_shrink([false, true]);
        let reveal = std::mem::take(&mut self.reveal_field);
        if filter.changed() || reveal.is_some() {
            panel = panel.vertical_scroll_offset(0.);
        }
        panel.show(ui, |ui| {
            let mut any = false;
            let has_global = components.iter().any(|c| c.id == GlobalTransform::ID.0);
            for mut component in components {
                // 先选共享材质，再看逐实体覆盖。只调整属性快照，保留持久化字段次序。
                if component.id == xgc_world::Material::ID.0 && self.state.project_root().is_some()
                {
                    if let Some(index) = component
                        .fields
                        .iter()
                        .position(|f| f.schema.asset == Some(xgc_reflect::AssetKind::Material))
                    {
                        component.fields[..=index].rotate_right(1);
                    }
                }
                let all = query.is_empty() || component.name.to_lowercase().contains(&query);
                let mut fields = component
                    .fields
                    .iter()
                    .filter(|f| {
                        all || f.schema.name.to_lowercase().contains(&query)
                            || f.schema
                                .group
                                .as_ref()
                                .is_some_and(|g| g.to_lowercase().contains(&query))
                    })
                    .map(|field| (&field.schema, &field.value))
                    .peekable();
                if !all && fields.peek().is_none() {
                    continue;
                }
                any = true;
                ui.push_id((entity.raw(), component.id), |ui| {
                    let id = ui.make_persistent_id(("fold", !query.is_empty()));
                    let mut collapsed = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
                    if reveal.is_some_and(|b| component.id == b.component().0) {
                        collapsed = false;
                        ui.data_mut(|d| d.insert_temp(id, false));
                    }
                    egui::Frame::none()
                        .fill(BAR)
                        .rounding(3.)
                        .inner_margin(egui::Margin::symmetric(4., 1.))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (r, res) = ui.allocate_exact_size(
                                    egui::vec2((ui.available_width() - 34.).max(40.), 26.),
                                    egui::Sense::click(),
                                );
                                let mut arrow = res.clone();
                                arrow.rect = egui::Rect::from_center_size(
                                    r.left_center() + egui::vec2(8., 0.),
                                    egui::Vec2::splat(11.),
                                );
                                egui::collapsing_header::paint_default_icon(
                                    ui,
                                    if collapsed { 0. } else { 1. },
                                    &arrow,
                                );
                                let mut job = egui::text::LayoutJob::simple_singleline(
                                    component.name.clone(),
                                    egui::FontId::proportional(13.5),
                                    if res.hovered() { BLUE } else { INK },
                                );
                                job.wrap = egui::text::TextWrapping::truncate_at_width(
                                    (r.width() - 20.).max(10.),
                                );
                                let text = ui.painter().layout_job(job);
                                ui.painter().galley(
                                    r.left_center() + egui::vec2(20., -text.size().y / 2.),
                                    text,
                                    INK,
                                );
                                if res.on_hover_text(&component.name).clicked() {
                                    collapsed = !collapsed;
                                    ui.data_mut(|d| d.insert_temp(id, collapsed));
                                }
                                if ui
                                    .add_enabled_ui(editable, |ui| {
                                        tool(ui, Icon::Delete, "", MUTED, false)
                                    })
                                    .inner
                                    .on_hover_text("移除组件")
                                    .clicked()
                                {
                                    action.get_or_insert(InspectorAction::Remove {
                                        component: component.id,
                                        name: component.name.clone(),
                                    });
                                }
                            });
                        });
                    if collapsed {
                        return;
                    }
                    let revert_path = Cell::new(None);
                    let resource_action = Cell::new(None);
                    let slot = Binding::from_component(component.id)
                        .filter(|_| self.state.project_root().is_some());
                    let resource = slot.and_then(|slot| {
                        self.ensure_resources();
                        self.resources.as_ref().map(|library| ResourceField {
                            slot,
                            library,
                            action: &resource_action,
                            original: self.original_color == Some(entity),
                            reveal,
                        })
                    });
                    let controls = FieldControls {
                        resource,
                        editable,
                        revert_path: can_revert.then_some(&revert_path),
                    };
                    if let Some(field) = field_rows(ui, fields, "", controls) {
                        action.get_or_insert(InspectorAction::Edit {
                            component: component.id,
                            field,
                        });
                    }
                    if let Some((slot, request)) = resource_action.into_inner() {
                        action.get_or_insert(InspectorAction::Resource(slot, request));
                    }
                    // 新实体只有局部变换。渲染和拾取都依赖世界变换，换引用时不能暗中补组件。
                    if component.id == MeshRenderer::ID.0 && !has_global {
                        ui.horizontal(|ui| {
                            ui.colored_label(GOLD, "网格不可见");
                            if ui
                                .add_enabled(editable, egui::Button::new("添加世界变换"))
                                .on_hover_text(
                                    "渲染和拾取需要 core.global_transform。添加后按 F 聚焦模型。",
                                )
                                .clicked()
                            {
                                action.get_or_insert_with(|| {
                                    InspectorAction::Add(GlobalTransform::NAME.into())
                                });
                            }
                        });
                    }
                    if let Some(path) = revert_path.into_inner() {
                        action.get_or_insert(InspectorAction::Revert {
                            component: component.id,
                            path,
                        });
                    }
                    ui.add_space(2.);
                });
            }
            if !any {
                ui.colored_label(MUTED, "No matching properties");
            }
        });
        // 所有控件看同一份快照，容器结构改动等遍历结束再提交。
        if let Some(action) = action {
            self.status = match action {
                InspectorAction::Resource(slot, request) => {
                    self.resource_action(entity, slot, request).err()
                }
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
        Value::List(items) => {
            if let Some(field) = controls.resource.filter(|f| {
                f.slot == Binding::Script(None)
                    && schema.element.as_deref().and_then(|e| e.asset) == Some(f.slot.schema())
            }) {
                return scripts::rows(ui, schema, items, path, controls, field);
            }
            list_rows(ui, schema, items, label, path, controls)
        }
        Value::Map(entries) => containers::map_rows(ui, schema, entries, label, path, controls),
        Value::Enum { variant, payload } => {
            containers::enum_rows(ui, schema, (variant, payload), label, path, controls)
        }
        leaf => {
            // 长文本和极端数值只在值列内滚动，不能把同组件后面的行或整个面板撑宽。
            let (_, rect) = ui.allocate_space(egui::vec2(
                ui.available_width(),
                ui.spacing().interact_size.y,
            ));
            let mut row = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            row.set_clip_rect(ui.clip_rect().intersect(rect.expand(1.)));
            let ui = &mut row;
            let resource = controls
                .resource
                .filter(|f| schema.asset == Some(f.slot.schema()));
            let label = match (&schema.unit, resource) {
                (_, Some(field)) => format!("{label} ({})", field.slot.label()),
                (Some(unit), _) => format!("{label} ({}, {unit})", schema.ty),
                _ => format!("{label} ({})", schema.ty),
            };
            let w = (ui.available_width() * 0.37).clamp(60., 158.);
            let response = ui
                .allocate_ui_with_layout(
                    egui::vec2(w, 21.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(w);
                        ui.add(
                            egui::Label::new(egui::RichText::new(&label).color(MUTED))
                                .truncate()
                                .sense(field_label_sense(controls)),
                        )
                    },
                )
                .inner;
            field_menu(response.on_hover_text(&label), schema, path, controls);
            if let (Some(field), Value::String(reference)) = (resource, leaf) {
                ui.add_enabled_ui(controls.editable, |ui| field.draw(ui, reference));
                return None;
            }
            ui.add_enabled_ui(controls.editable, |ui| value_editor(ui, leaf, schema))
                .inner
                .filter(|_| controls.editable)
                .map(|value| FieldEdit {
                    path: path.to_string(),
                    value,
                })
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
            ui.painter().line_segment(
                [
                    bounds.left_top() + egui::vec2(1., 2.),
                    bounds.left_bottom() + egui::vec2(1., -2.),
                ],
                egui::Stroke::new(2., AXES[i]),
            );
        });
    }
    changed
}
