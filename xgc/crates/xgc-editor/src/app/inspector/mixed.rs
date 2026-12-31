//! 多选仅展示共有组件。逐字段从当前世界读取，各坐标轴只写本次被修改的分量。
use super::{egui, field_label, value_editor, values, EditorApp, FieldSchema, Value};
use crate::{
    app::theme::*,
    properties::{replaceable, Change},
    EditorState, FieldRow,
};
use xgc_world::ComponentId;

fn summary(schema: &FieldSchema, value: &Value) -> String {
    crate::properties::vector_summary(value)
        .unwrap_or_else(|| values::describe_field(schema, value))
}

fn group_field(
    ui: &mut egui::Ui,
    state: &EditorState,
    component: u32,
    field: &FieldRow,
) -> Option<Change> {
    let schema = &field.schema;
    let path = &schema.name;
    let ids = state.group();
    let get = |id| state.world().get_field(id, ComponentId(component), path);
    let mixed = state.mixed_value(component, path, &field.value);
    let label = field_label(component, path)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            schema
                .unit
                .as_ref()
                .map_or_else(|| path.clone(), |unit| format!("{path} ({unit})"))
        });
    let value = if mixed {
        "Mixed".into()
    } else {
        summary(schema, &field.value)
    };
    let open_id = ui.make_persistent_id("compare");
    let mut open = ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    let toggle = ui
        .horizontal(|ui| {
            let width = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
            let left = ui
                .add_sized(
                    [width, 23.],
                    egui::Button::new(&label)
                        .frame(false)
                        .truncate()
                        .selected(open),
                )
                .on_hover_text(path);
            let color = if mixed { GOLD } else { INK };
            let right = ui
                .add_sized(
                    [width, 23.],
                    egui::Button::new(egui::RichText::new(&value).color(color)).truncate(),
                )
                .on_hover_text(if mixed {
                    "Compare selected objects".into()
                } else {
                    values::describe_field(schema, &field.value)
                });
            left.clicked() || right.clicked()
        })
        .inner;
    if toggle {
        open = !open;
        ui.data_mut(|d| d.insert_temp(open_id, open));
    }
    if !open {
        return None;
    }
    let writable = replaceable(component, schema);
    let mut change = None;
    egui::Frame::none()
        .fill(BAR)
        .inner_margin(6.)
        .rounding(3.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if writable {
                ui.horizontal(|ui| {
                    ui.colored_label(MUTED, format!("Edit from #{}", ids[0]));
                    if ui
                        .button("Reset Field")
                        .on_hover_text(format!(
                            "Default for all   {}",
                            values::describe_field(schema, &schema.default)
                        ))
                        .clicked()
                    {
                        change = Some(Change::Reset);
                    }
                });
                ui.horizontal(|ui| {
                    if let Some(edited) = value_editor(ui, &field.value, schema) {
                        change = Some(Change::Adjust(edited));
                    }
                });
            } else {
                ui.colored_label(MUTED, "Compare only");
            }
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical()
                .id_salt("object-values")
                .max_height(98.)
                .auto_shrink([false, true])
                .show_rows(ui, height, ids.len(), |ui, rows| {
                    for &id in &ids[rows] {
                        let current = get(id);
                        let raw = current.as_ref().map(|v| values::describe_field(schema, v));
                        let display = current
                            .as_ref()
                            .map_or_else(|| "Unavailable".into(), |v| summary(schema, v));
                        ui.horizontal(|ui| {
                            if mixed && writable && current.is_some() {
                                if ui
                                    .button(format!("Use #{id}"))
                                    .on_hover_text(
                                        "Apply this entire value to all selected objects",
                                    )
                                    .clicked()
                                {
                                    change = Some(Change::Use(id));
                                }
                            } else {
                                ui.colored_label(MUTED, format!("#{id}"));
                            }
                            ui.add(egui::Label::new(&display).truncate())
                                .on_hover_text(raw.unwrap_or(display));
                        });
                    }
                });
        });
    change
}

impl EditorApp<'_> {
    pub(super) fn group_inspector(&mut self, ui: &mut egui::Ui) -> bool {
        let ids = self.state.group();
        if ids.is_empty() {
            return false;
        }
        let mut clear = false;
        let area = heading(ui, Icon::Details, "Inspector", |ui| {
            clear = ui
                .button("Clear")
                .on_hover_text("Clear selection")
                .clicked();
        });
        heading_count(ui, area, format!("{} selected", ids.len()));
        let mut choose = None;
        egui::ScrollArea::vertical()
            .id_salt("selected-objects")
            .max_height(78.)
            .auto_shrink([false, true])
            .show_rows(ui, ui.spacing().interact_size.y, ids.len(), |ui, rows| {
                for &id in &ids[rows] {
                    if let Some(key) = self.state.world().key(id) {
                        let row = self.state.entity_row(id, key);
                        let label = format!("#{id}  {}", row.name);
                        if ui
                            .add(egui::Button::new(&label).truncate())
                            .on_hover_text(label)
                            .clicked()
                        {
                            choose = Some(id);
                        }
                    }
                }
            });
        let mut action = None;
        let state = &self.state;
        let scope = ui.make_persistent_id(("shared-fields", state.path(), ids));
        ui.push_id(scope, |ui| {
            let mut query = ui
                .data_mut(|data| data.remove_temp::<String>(scope))
                .unwrap_or_default();
            let changed = search(ui, &mut query, "Search common properties").changed();
            let q = query.trim().to_lowercase();
            ui.data_mut(|data| data.insert_temp(scope, query));
            let mut area = egui::ScrollArea::vertical()
                .id_salt("common-components")
                .auto_shrink([false, true]);
            if changed {
                area = area.vertical_scroll_offset(0.);
            }
            area.show(ui, |ui| {
                let mut any = false;
                for mut row in state.common_properties() {
                    if !row.name.to_lowercase().contains(&q) {
                        row.fields.retain(|f| {
                            f.schema.name.to_lowercase().contains(&q)
                                || field_label(row.id, &f.schema.name)
                                    .is_some_and(|s| s.to_lowercase().contains(&q))
                        });
                    }
                    if row.fields.is_empty() {
                        continue;
                    }
                    any = true;
                    egui::CollapsingHeader::new(&row.name)
                        .default_open(true)
                        .id_salt((row.id, q.is_empty()))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            for field in row.fields {
                                let edit = ui
                                    .push_id(&field.schema.name, |ui| {
                                        group_field(ui, state, row.id, &field)
                                    })
                                    .inner;
                                if let Some(change) = edit {
                                    action = Some((row.id, field.schema.name, change));
                                }
                            }
                        });
                }
                if !any {
                    ui.colored_label(MUTED, "No matching common properties");
                }
            });
        });
        if let Some(id) = choose {
            self.reveal_object(id);
        } else if clear {
            self.state.select(None);
        } else if let Some((component, path, change)) = action {
            self.status = Some(
                match self.commit_property(ui, None, component, &path, change) {
                    Ok(0) => "Values unchanged".into(),
                    Ok(count) => format!(
                        "{path} changed on {count} of {} objects",
                        self.state.group().len()
                    ),
                    Err(error) => error,
                },
            );
            ui.ctx().request_repaint();
        }
        true
    }
}
