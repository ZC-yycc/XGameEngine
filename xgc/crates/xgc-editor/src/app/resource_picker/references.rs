//! 反查结果可以跟随到属性或展开来源。返回只恢复浏览条件，绝不能复活此前的替换目标。
use super::*;
use crate::resource_ops::Usage;

#[derive(Clone, Copy, Default, PartialEq, Hash)]
enum Group {
    #[default]
    All,
    Bound,
    Scenes,
    Prefabs,
    Lua,
}

#[derive(Default)]
pub(super) struct Groups {
    group: Group,
    detail: Option<usize>,
}

pub(in crate::app) struct Return {
    slot: Binding,
    path: Option<String>,
    query: String,
    group: Group,
}

impl EditorApp<'_> {
    pub(in crate::app) fn back_to_references(&mut self, ui: &mut Ui) {
        if self.windows.reference_return.is_none()
            || self.state.is_playing()
            || !tool(ui, Icon::Undo, "Back to references", BLUE, false).clicked()
            || !self.model_ready()
        {
            return;
        }
        let Some(back) = self.windows.reference_return.take() else {
            return;
        };
        self.refresh_assets();
        self.reset_asset_renderer();
        let Some(mut picker) = self.make_picker(Target::References(back.slot), back.path.clone())
        else {
            return;
        };
        picker.selection.query = back.query;
        if back.path.is_some() && picker.selection.path().is_none() {
            picker.error = Some("Previous file unavailable. Select a file or refresh.".into());
        } else {
            picker.groups.group = back.group;
        }
        self.windows.picker = Some(picker);
        self.status = None;
        self.open_tab(Tab::Resources);
        ui.ctx().request_repaint();
    }
}

impl Picker {
    pub(super) fn bookmark(&self) -> Return {
        Return {
            slot: if matches!(self.selection.slot(), Binding::Script(_)) {
                Binding::Script(None)
            } else {
                self.selection.slot()
            },
            query: self.selection.query.clone(),
            path: self.selection.path().map(str::to_owned),
            group: self.groups.group,
        }
    }

    fn source_chain(&self, ui: &mut Ui, row: &Usage) -> bool {
        let back = ui
            .horizontal(|ui| {
                let back = tool(ui, Icon::Undo, "Back to list", INK, false).clicked();
                ui.strong(self.selection.report.relation(row));
                back
            })
            .inner;
        egui::ScrollArea::vertical()
            .id_salt(("chain", &row.source, row.entity, row.slot))
            .max_height(440.)
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(format!(
                        "{}    #{} {}\n{}",
                        row.source,
                        row.entity.raw(),
                        row.name,
                        row.slot.qualified()
                    ))
                    .wrap()
                    .selectable(true),
                );
                ui.add(
                    egui::Label::new(RichText::new(&row.reference).color(BLUE))
                        .wrap()
                        .selectable(true),
                );
                for (label, value) in self.selection.report.chain(row) {
                    ui.separator();
                    ui.add(egui::Label::new(label).wrap().selectable(true));
                    ui.add(
                        egui::Label::new(RichText::new(value).color(MUTED))
                            .wrap()
                            .selectable(true),
                    );
                }
            });
        back
    }

    pub(super) fn usage(&mut self, ui: &mut Ui, state: &EditorState) -> Option<Action> {
        ui.separator();
        let rows = self.selection.report.rows(self.selection.path());
        if let Some(row) = self.groups.detail.and_then(|index| rows.get(index)) {
            if self.source_chain(ui, row) {
                self.groups.detail = None;
            }
            return None;
        }
        let audio = self.selection.slot() == Binding::Audio;
        let lua = self.selection.report.lua_rows(self.selection.path());
        let scenes = rows.partition_point(|row| !row.prefab);
        let title = match (audio, self.selection.path().is_some()) {
            (true, true) => "Audio source",
            (true, false) => "Broken audio source",
            (false, true) => "References",
            (false, false) => "Broken references",
        };
        let group = &mut self.groups.group;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            if audio {
                ui.selectable_value(group, Group::All, "All");
            }
            let bindings = if audio { Group::Bound } else { Group::All };
            ui.selectable_value(group, bindings, format!("{title} {}", rows.len()))
                .on_hover_text("Current draft, other scenes and indexed prefabs");
            if !audio || rows.len() != scenes {
                ui.selectable_value(group, Group::Scenes, format!("Scenes {scenes}"));
                ui.selectable_value(
                    group,
                    Group::Prefabs,
                    format!("Prefabs {}", rows.len() - scenes),
                );
            }
            if audio {
                let hint = "WAV paths in attached scripts. A literal does not prove playback.";
                ui.selectable_value(group, Group::Lua, format!("Lua literals {}", lua.len()))
                    .on_hover_text(hint);
            }
        });
        let range = match group {
            Group::Bound | Group::All => 0..rows.len(),
            Group::Scenes => 0..scenes,
            Group::Prefabs => scenes..rows.len(),
            Group::Lua => 0..0,
        };
        let literals = if matches!(group, Group::Lua | Group::All) {
            lua
        } else {
            &[]
        };
        let errors = &self.selection.report.errors;
        let count = range.len() + errors.len() + literals.len();
        let mut action = None;
        let limit = (ui.available_height() - if audio { 30. } else { 0. }).clamp(86., 440.);
        if count == 0 {
            ui.colored_label(MUTED, "No indexed matches");
        }
        egui::ScrollArea::vertical()
            .id_salt(("usage", self.selection.path(), *group))
            .max_height(limit)
            .auto_shrink([false, true])
            .show_rows(ui, 23., count, |ui, visible| {
                for i in visible {
                    if let Some(err) = errors.get(i) {
                        ui.add_sized(
                            vec2(ui.available_width(), 23.),
                            egui::Label::new(RichText::new(err).color(GOLD)).truncate(),
                        )
                        .on_hover_text(err);
                        continue;
                    }
                    let i = i - errors.len();
                    if i >= range.len() {
                        let label = format!("Lua    {}", literals[i - range.len()]);
                        ui.add_sized(
                            vec2(ui.available_width(), 23.),
                            egui::Label::new(&label).truncate(),
                        )
                        .on_hover_text(format!(
                            "{label}\nUse Script References to find its owner."
                        ));
                        continue;
                    }
                    let index = i + range.start;
                    let row = &rows[index];
                    // 把决定落点的下标放在名称和路径之前，重复挂载在窄屏也能区分。
                    let label = if matches!(row.slot, Binding::Script(_)) {
                        format!(
                            "#{}  {}    {}    {}",
                            row.entity.raw(),
                            row.slot.field_path(),
                            row.source,
                            row.name
                        )
                    } else {
                        format!("{}    #{} {}", row.source, row.entity.raw(), row.name)
                    };
                    let kind = self.selection.report.relation(row);
                    let color = match kind {
                        "Override" | "Unknown" => GOLD,
                        "Inherited" => BLUE,
                        _ => MUTED,
                    };
                    let hint = format!("{label}\n{}\n{}", row.slot.qualified(), row.reference);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.;
                        if ui
                            .add_sized(
                                vec2(72., 23.),
                                egui::Button::new(RichText::new(kind).color(color)),
                            )
                            .on_hover_text("Show source chain")
                            .clicked()
                        {
                            self.groups.detail = Some(index);
                        }
                        let extra = if row.repeats > 1 { 74. } else { 0. };
                        let width = (ui.available_width() - extra).max(20.);
                        let button =
                            egui::Button::new(RichText::new(&label).color(if row.prefab {
                                GOLD
                            } else {
                                INK
                            }))
                            .truncate();
                        if ui
                            .add_sized(vec2(width, 23.), button)
                            .on_hover_text(hint)
                            .clicked()
                        {
                            if row.prefab || state.is_playing() {
                                self.groups.detail = Some(index);
                            } else {
                                action = Some(Action::Inspect(Box::new(row.clone())));
                            }
                        }
                        if row.repeats > 1 {
                            ui.add_sized(
                                vec2(70., 23.),
                                egui::Label::new(
                                    RichText::new(format!("{} mounts", row.repeats)).color(GOLD),
                                )
                                .truncate(),
                            )
                            .on_hover_text("Matching slots on this object");
                        }
                    });
                }
            });
        if audio {
            ui.colored_label(GOLD, "Dynamic paths unknown. Verify in Play.")
                .on_hover_text("A missing result does not mean the file is safe to delete.");
        }
        action
    }
}
