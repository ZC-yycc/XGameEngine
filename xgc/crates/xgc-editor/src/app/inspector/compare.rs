//! 暂停对照的控件与剪贴板。
use super::{describe, egui, search, ComponentRow, Value, GOLD, GREEN, INK, MUTED};
use crate::{
    properties::compare::{copy_value, Comparison, Origin},
    EditorState,
};

impl Comparison {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, state: &EditorState, live: &[ComponentRow]) {
        let Some(snapshot) = self.snapshot(state, live) else {
            return;
        };
        let original = snapshot.origin == Origin::Edit;
        let rows = snapshot.rows();
        let count = rows.values().filter(|[a, b]| a != b).count();
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(GOLD, "Read-only snapshot");
            ui.colored_label(INK, format!("Step {}", snapshot.step));
        });
        if !original {
            ui.colored_label(
                GOLD,
                if snapshot.origin == Origin::OtherScene {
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
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt((
                "play-compare",
                state.inspected(),
                state.play_scene_generation(),
            ))
            .auto_shrink([false, false]);
        if changed || filter.changed() {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut shown = false;
            for ((component, path), [before, now]) in self.visible(rows, snapshot.origin) {
                let differs = before != now;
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
                    if original && self.query.trim().is_empty() && self.changed_only {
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
            ui.ctx().copy_text(copy_value(value));
        }
        ui.add(
            egui::Label::new(egui::RichText::new(display).color(color))
                .wrap()
                .selectable(true),
        );
    });
}
