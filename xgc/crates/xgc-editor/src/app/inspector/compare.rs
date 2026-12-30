//! 暂停时读同一对象的两份反射快照。切场可能复用编号，不能再关联开始试玩时的编辑世界。
use super::{describe, egui, search, ComponentRow, Value, GOLD, GREEN, INK, MUTED};
use crate::EditorState;
use std::collections::BTreeMap;
use xgc_base::EntityId;
use xgc_reflect::FieldPath;

pub(in crate::app) struct Comparison {
    entity: EntityId,
    generation: u64,
    query: String,
    changed_only: bool,
}

type Rows<'a> = BTreeMap<(u32, String), [Option<&'a Value>; 2]>;

fn leaves<'a>(rows: &mut Rows<'a>, side: usize, component: u32, path: String, v: &'a Value) {
    let mut add = |segment: String, child: &'a Value| {
        leaves(rows, side, component, format!("{path}{segment}"), child)
    };
    match v {
        Value::List(items) if !items.is_empty() => {
            for (index, value) in items.iter().enumerate() {
                add(format!("[{index}]"), value);
            }
        }
        Value::Struct(items) | Value::Map(items) if !items.is_empty() => {
            for (name, value) in items {
                let key = if matches!(v, Value::Map(_)) {
                    FieldPath::key_segment(name)
                } else {
                    format!(".{name}")
                };
                add(key, value);
            }
        }
        Value::Enum { variant, payload } => add(format!(".{variant}"), payload),
        _ => rows.entry((component, path)).or_default()[side] = Some(v),
    }
}

fn collect<'a>(edit: &'a [ComponentRow], play: &'a [ComponentRow]) -> Rows<'a> {
    let mut rows = BTreeMap::new();
    for (side, source) in [edit, play].into_iter().enumerate() {
        for c in source {
            for field in &c.fields {
                leaves(
                    &mut rows,
                    side,
                    c.id,
                    format!("{}.{}", c.name, field.schema.name),
                    &field.value,
                );
            }
        }
    }
    rows
}

impl Comparison {
    pub(super) fn new(entity: EntityId, state: &EditorState) -> Self {
        let generation = state.play_scene_generation().unwrap();
        Self {
            entity,
            generation,
            query: String::new(),
            changed_only: true,
        }
    }

    pub(in crate::app) fn active(&self, state: &EditorState) -> bool {
        state.is_paused()
            && state.inspected() == Some(self.entity)
            && state.play_scene_generation() == Some(self.generation)
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, state: &EditorState, live: &[ComponentRow]) {
        let original = self.generation == 0 && state.world.key(self.entity).is_some();
        let edit = if original {
            state.inspector_rows(&state.world, self.entity)
        } else {
            vec![]
        };
        let rows = collect(&edit, live);
        let count = rows.values().filter(|[a, b]| a != b).count();
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(GOLD, "Read-only snapshot");
            ui.colored_label(INK, format!("Step {}", state.play_log.step));
        });
        if !original {
            ui.colored_label(
                GOLD,
                if self.generation != 0 {
                    "Scene changed during Play"
                } else {
                    "Created during Play"
                },
            );
            ui.colored_label(
                MUTED,
                format!("{} Play fields   No matching edit object", rows.len()),
            );
        } else {
            ui.colored_label(MUTED, "Stop discards Play values");
        }
        let filter = search(ui, &mut self.query, "Find field");
        let changed = original
            && ui
                .horizontal_wrapped(|ui| {
                    let response = ui.checkbox(&mut self.changed_only, "Changed only");
                    ui.colored_label(MUTED, format!("{count} / {} fields", rows.len()));
                    response.changed()
                })
                .inner;
        let query = self.query.trim().to_lowercase();
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("play-compare", self.entity, self.generation))
            .auto_shrink([false, false]);
        if changed || filter.changed() {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut shown = false;
            for ((component, path), [before, now]) in rows {
                let differs = before != now;
                if (original && self.changed_only && !differs)
                    || (!query.is_empty() && !path.to_lowercase().contains(&query))
                {
                    continue;
                }
                shown = true;
                ui.push_id((component, &path), |ui| {
                    ui.separator();
                    let color = if differs { GOLD } else { INK };
                    ui.add(
                        egui::Label::new(egui::RichText::new(&path).color(color).strong())
                            .wrap()
                            .selectable(true),
                    );
                    if original {
                        show_value(ui, "Copy Edit", before, "Absent in Edit", INK);
                    }
                    show_value(ui, "Copy Play", now, "Removed in Play", GREEN);
                });
            }
            if !shown {
                ui.colored_label(
                    MUTED,
                    if original && query.is_empty() && self.changed_only {
                        "No fields changed"
                    } else {
                        "No matching fields"
                    },
                );
            }
        });
    }
}

fn show_value(
    ui: &mut egui::Ui,
    label: &str,
    value: Option<&Value>,
    missing: &str,
    color: egui::Color32,
) {
    ui.horizontal_top(|ui| {
        let Some(value) = value else {
            ui.colored_label(MUTED, missing);
            return;
        };
        let display = describe(value);
        let copy = ui
            .add_sized([85., 22.], egui::Button::new(label))
            .on_hover_text("Copy the full value without modifying the scene");
        if copy.clicked() {
            ui.ctx().copy_text(match value {
                Value::String(raw) => raw.clone(),
                _ => display.clone(),
            });
        }
        ui.add(
            egui::Label::new(egui::RichText::new(display).color(color))
                .wrap()
                .selectable(true),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_fields_keep_map_keys_distinct_from_list_and_variant_paths() {
        let values = Value::Map(BTreeMap::from([
            (
                "a.b".to_string(),
                Value::List(vec![Value::Enum {
                    variant: "Ready".to_owned(),
                    payload: Box::new(Value::String("起点".into())),
                }]),
            ),
            ("b".to_string(), Value::List(vec![])),
        ]));
        let changed = Value::Map(BTreeMap::from([
            (
                "a.b".to_string(),
                Value::List(vec![Value::Enum {
                    variant: "Done".to_owned(),
                    payload: Box::new(Value::String("終点".into())),
                }]),
            ),
            ("b".to_string(), Value::List(vec![])),
        ]));
        let mut table = Rows::new();
        leaves(&mut table, 0, 42, "items".into(), &values);
        leaves(&mut table, 1, 42, "items".into(), &changed);
        assert_eq!(table.len(), 3);
        let key = FieldPath::key_segment("a.b");
        for (variant, side, raw) in [("Ready", 0, "起点"), ("Done", 1, "終点")] {
            let both = table[&(42, format!("items{key}[0].{variant}"))];
            assert_eq!(both[side], Some(&Value::String(raw.into())));
            assert!(both[1 - side].is_none());
        }
        assert_eq!(table.values().filter(|[a, b]| a == b).count(), 1);
    }
}
