//! 列表、映射与枚举沿用字段编辑事务，容器结构改动由整值替换表达。

use std::collections::BTreeMap;

use eframe::egui;
use xgc_reflect::{FieldPath, FieldSchema, Value};

use super::{field_label_sense, field_menu, field_row, FieldControls, FieldEdit};

pub(super) fn list_rows(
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

pub(super) fn map_rows(
    ui: &mut egui::Ui,
    schema: &FieldSchema,
    entries: &BTreeMap<String, Value>,
    label: &str,
    path: &str,
    controls: FieldControls<'_>,
) -> Option<FieldEdit> {
    let response = egui::CollapsingHeader::new(format!("{label} ({})", entries.len()))
        .id_salt("map")
        .default_open(true)
        .show(ui, |ui| {
            let element = schema.element.as_deref()?;
            let mut edit = None;
            for (key, value) in entries {
                let segment = FieldPath::key_segment(key);
                let entry_path = format!("{path}{segment}");
                if let Some(entry_edit) =
                    field_row(ui, element, value, &segment, &entry_path, controls)
                {
                    edit.get_or_insert(entry_edit);
                }
                let remove = ui
                    .push_id(("remove-entry", key), |ui| {
                        ui.add_enabled(
                            controls.editable,
                            egui::Button::new(format!("Remove {segment}")).small(),
                        )
                        .clicked()
                    })
                    .inner;
                if remove {
                    let mut next = entries.clone();
                    next.remove(key);
                    edit.get_or_insert(FieldEdit {
                        path: path.to_string(),
                        value: Value::Map(next),
                    });
                }
            }
            let key = ui
                .add_enabled_ui(controls.editable, |ui| map_key_input(ui, entries))
                .inner;
            if let Some(key) = key {
                let mut next = entries.clone();
                next.insert(key, element.default.clone());
                edit.get_or_insert(FieldEdit {
                    path: path.to_string(),
                    value: Value::Map(next),
                });
            }
            edit
        });
    field_menu(response.header_response, schema, path, controls);
    response.body_returned.flatten()
}

fn map_key_input(ui: &mut egui::Ui, entries: &BTreeMap<String, Value>) -> Option<String> {
    // 键草稿跨帧保留，只有点添加才提交字段事务。
    let id = ui.make_persistent_id("map-key");
    let mut key = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_default();
    let changed = ui
        .add(
            egui::TextEdit::singleline(&mut key)
                .id(id)
                .hint_text("Key")
                .desired_width(ui.available_width()),
        )
        .changed();
    // 键按原文比较，重复的键只允许通过对应行修改其值。
    if ui
        .add_enabled(
            !entries.contains_key(&key),
            egui::Button::new("Add entry").small(),
        )
        .clicked()
    {
        ui.data_mut(|data| data.remove::<String>(id));
        return Some(key);
    }
    if changed {
        ui.data_mut(|data| data.insert_temp(id, key));
    }
    None
}

pub(super) fn enum_rows(
    ui: &mut egui::Ui,
    schema: &FieldSchema,
    (variant, payload): (&str, &Value),
    label: &str,
    path: &str,
    controls: FieldControls<'_>,
) -> Option<FieldEdit> {
    let switch = ui
        .horizontal(|ui| {
            let response = ui.add(egui::Label::new(label).sense(field_label_sense(controls)));
            field_menu(response, schema, path, controls);
            ui.add_enabled_ui(controls.editable, |ui| {
                egui::ComboBox::from_id_salt("variant")
                    .selected_text(variant)
                    .show_ui(ui, |ui| {
                        if !controls.editable {
                            ui.disable();
                        }
                        let mut switch = None;
                        for option in &schema.variants {
                            let selected = option.name == variant;
                            if ui.selectable_label(selected, &option.name).clicked() && !selected {
                                switch = Some(option);
                            }
                        }
                        switch
                    })
                    .inner
                    .flatten()
            })
            .inner
        })
        .inner;
    if let Some(next) = switch {
        // 变体名和缺省载荷同一次提交，避免中间状态把旧载荷写给新变体。
        return Some(FieldEdit {
            path: path.to_string(),
            value: Value::Enum {
                variant: next.name.clone(),
                payload: Box::new(next.default.clone()),
            },
        });
    }
    let active = schema.variant(variant)?;
    if matches!(payload, Value::Struct(fields) if fields.is_empty()) {
        return None;
    }
    let payload_path = format!("{path}.{variant}");
    field_row(ui, active, payload, variant, &payload_path, controls)
}
