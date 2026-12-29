//! 个人偏好与工程清单分开。搜索可直接跳到含匹配字段的分组，不改变用户手动选中的分类。
use super::{EditorApp, Ui};
use crate::app::personal::{ToolAction, Tools};
use crate::app::theme::*;
use eframe::egui::{self, vec2, Align, Layout};

#[derive(Default)]
pub(super) struct Settings {
    query: String,
    group: usize,
}

impl Settings {
    fn show(&mut self, ui: &mut Ui, groups: &[(&str, &[&str])], body: impl FnOnce(&mut Ui, usize)) {
        ui.horizontal_top(|ui| {
            let width = (ui.available_width() * 0.2).clamp(162., 222.);
            let height = ui.available_height();
            let mut visible = None;
            ui.allocate_ui_with_layout(vec2(width, height), Layout::top_down(Align::Min), |ui| {
                search(ui, &mut self.query, "Search settings");
                let query = self.query.trim().to_lowercase();
                ui.add_space(2.);
                egui::ScrollArea::vertical()
                    .id_salt("categories")
                    .show(ui, |ui| {
                        ui.set_min_width(width);
                        let matches = |i: usize| {
                            let (title, fields) = groups[i];
                            query.is_empty()
                                || std::iter::once(&title)
                                    .chain(fields.iter())
                                    .any(|v| v.to_lowercase().contains(&query))
                        };
                        visible = if matches(self.group) {
                            Some(self.group)
                        } else {
                            (0..groups.len()).find(|&i| matches(i))
                        };
                        for (i, (name, _)) in groups.iter().enumerate() {
                            if matches(i)
                                && ui
                                    .add_sized(
                                        [width, 24.],
                                        egui::SelectableLabel::new(visible == Some(i), *name),
                                    )
                                    .clicked()
                            {
                                self.group = i;
                                visible = Some(i);
                            }
                        }
                    });
            });
            ui.separator();
            ui.add_space(5.);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width().min(760.));
                let Some(group) = visible else {
                    ui.colored_label(MUTED, "No matching settings");
                    return;
                };
                egui::ScrollArea::vertical()
                    .id_salt(group)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.strong(groups[group].0);
                        ui.separator();
                        body(ui, group);
                    });
            });
        });
    }
}

fn field(ui: &mut Ui, name: &str, value: impl ToString) {
    let value = value.to_string();
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 24.), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 2., BAR);
    }
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.allocate_ui(vec2(105., 24.), |ui| {
        ui.set_min_width(105.);
        ui.colored_label(MUTED, name);
    });
    row.add(egui::Label::new(&value).truncate().selectable(false));
    if response
        .on_hover_text(format!("{value}\nClick to copy"))
        .clicked()
    {
        ui.ctx().copy_text(value);
    }
}

fn increments(ui: &mut Ui, tools: &mut Tools, navigation: bool) {
    let (steps, range) = if navigation {
        ui.checkbox(&mut tools.invert_y, "Invert Y")
            .on_hover_text("Reverse vertical orbit while dragging with the right mouse button");
        (
            [
                ("Orbit speed", &mut tools.orbit_speed, "×"),
                ("Pan speed", &mut tools.pan_speed, "×"),
                ("Zoom speed", &mut tools.zoom_speed, "×"),
            ],
            Tools::SPEED,
        )
    } else {
        ui.checkbox(&mut tools.snap, "Enable snapping");
        (
            [
                ("Move", &mut tools.grid, " m"),
                ("Rotate", &mut tools.angle_step, "°"),
                ("Scale", &mut tools.scale_step, "×"),
            ],
            Tools::STEP,
        )
    };
    egui::Grid::new("increments")
        .min_col_width(100.)
        .spacing(vec2(8., 5.))
        .show(ui, |ui| {
            for (name, value, suffix) in steps {
                let label = ui.label(name);
                ui.add(
                    egui::DragValue::new(value)
                        .range(range.clone())
                        .speed(0.05)
                        .suffix(suffix),
                )
                .labelled_by(label.id);
                ui.end_row();
            }
        });
}

fn shortcuts(ui: &mut Ui, keys: &mut [char; 4]) {
    let commands = ["Move", "Rotate", "Scale", "Frame Selection"];
    egui::Grid::new("bindings")
        .min_col_width(110.)
        .spacing(vec2(8., 5.))
        .show(ui, |ui| {
            for (index, name) in commands.into_iter().enumerate() {
                let label = ui.label(name);
                egui::ComboBox::from_id_salt(index)
                    .width(88.)
                    .selected_text(keys[index].to_string())
                    .show_ui(ui, |ui| {
                        egui::Grid::new(("keys", index))
                            .min_col_width(24.)
                            .spacing(vec2(2., 2.))
                            .show(ui, |ui| {
                                for (i, c) in ('A'..='Z').enumerate() {
                                    let other = keys
                                        .iter()
                                        .position(|&key| key == c)
                                        .filter(|&j| j != index);
                                    let response = ui
                                        .add_enabled_ui(other.is_none(), |ui| {
                                            ui.add_sized(
                                                [25., 24.],
                                                egui::SelectableLabel::new(
                                                    keys[index] == c,
                                                    c.to_string(),
                                                ),
                                            )
                                        })
                                        .inner;
                                    if let Some(j) = other {
                                        response.on_disabled_hover_text(format!(
                                            "Assigned to {}",
                                            commands[j]
                                        ));
                                    } else if response.clicked() {
                                        keys[index] = c;
                                        ui.close_menu();
                                    }
                                    if i % 7 == 6 {
                                        ui.end_row();
                                    }
                                }
                            });
                    })
                    .response
                    .labelled_by(label.id);
                ui.end_row();
            }
        });
}

impl EditorApp<'_> {
    pub(super) fn preferences(&mut self, ui: &mut Ui) {
        let mut action = None;
        self.windows.preferences.show(
            ui,
            &[
                ("General", &["Language", "English"]),
                (
                    "Scene View",
                    &["Enable snapping", "Move", "Rotate", "Scale", "Grid"],
                ),
                ("Layout", &["Save", "Restore", "Reset", "Debug", "Windows"]),
                ("Navigation", &["Orbit speed", "Pan speed", "Zoom speed", "Invert Y"]),
                ("Shortcuts", &["Move", "Rotate", "Scale", "Frame Selection", "Keyboard"]),
            ],
            |ui, group| {
                if group == 0 {
                    ui.horizontal(|ui| {
                        let label = ui.label("Language");
                        egui::ComboBox::from_id_salt("editor-language")
                            .width(146.)
                            .selected_text("English")
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(true, "English").clicked() {
                                    ui.close_menu();
                                }
                            })
                            .response
                            .labelled_by(label.id);
                    });
                    return;
                }
                if group == 2 {
                    ui.label("Save window positions and sizes on this device. The saved layout opens at startup.");
                    ui.add_space(5.);
                    ui.horizontal_wrapped(|ui| self.windows.layout.buttons(ui, false));
                    ui.add_space(5.);
                    ui.colored_label(MUTED, "Debug and Reset only change this session until you save.");
                    return;
                }
                if group == 4 {
                    shortcuts(ui,&mut self.tools.keys);
                } else {
                    increments(ui,&mut self.tools, group==3);
                }
                ui.add_space(4.);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    for (op, label, hint) in [
                        (ToolAction::Save, "Save Tools", "Save snapping, navigation and shortcuts on this device"),
                        (ToolAction::Revert, "Revert", "Reload all three groups from this device"),
                        (ToolAction::Defaults, "Defaults", "Reset all three groups for this session"),
                    ] {
                        if ui.add_enabled(self.tools_path.is_some() || matches!(op,ToolAction::Defaults),egui::Button::new(label))
                            .on_hover_text(hint).on_disabled_hover_text("No personal settings directory available").clicked() {
                            action = Some(op);
                        }
                    }
                });
                ui.colored_label(MUTED,"Session only until saved. Applies to snapping, navigation and shortcuts.");
            },
        );
        if let Some(op) = action {
            self.tool_action(op);
        }
    }

    pub(super) fn project_settings(&mut self, ui: &mut Ui) {
        let Some(project) = self.state.project.as_ref() else {
            return;
        };
        let p = project.manifest();
        let mut scenes = false;
        self.windows.project.show(
            ui,
            &[
                (
                    "Project",
                    &[
                        "Project name",
                        "Game ID",
                        "Startup scene",
                        "Scene List",
                        "Build order",
                    ],
                ),
                (
                    "Content",
                    &[
                        "Models",
                        "Textures",
                        "Audio",
                        "Shaders",
                        "Prefabs",
                        "Scripts",
                        "Search path",
                    ],
                ),
                ("Input", &["Input map"]),
                (
                    "Graphics",
                    &["Tone mapping", "Exposure", "LOD bias", "MSAA", "Quality"],
                ),
            ],
            |ui, group| match group {
                0 => {
                    field(ui, "Project name", &p.name);
                    field(ui, "Game ID", &p.game_id);
                    field(ui, "Startup scene", &p.scene_catalog.entry_scene);
                    scenes = ui.button("Open Scene List").clicked();
                }
                1 => {
                    let c = &p.content;
                    for (name, value) in [
                        ("Models", &c.models),
                        ("Textures", &c.textures),
                        ("Audio", &c.audio),
                        ("Prefabs", &c.prefabs),
                        ("Scripts", &c.scripts),
                    ] {
                        field(ui, name, value);
                    }
                    field(ui, "Shaders", c.shaders.as_deref().unwrap_or("Not set"));
                    for path in &p.search_paths {
                        field(ui, "Search path", path);
                    }
                }
                2 => field(ui, "Input map", p.input.as_deref().unwrap_or("Not set")),
                _ => {
                    field(ui, "Tone mapping", format!("{:?}", p.render.tone_map));
                    field(ui, "Exposure", p.render.exposure);
                    field(ui, "LOD bias", p.render.lod_bias);
                    field(
                        ui,
                        "MSAA",
                        p.quality
                            .msaa
                            .map_or_else(|| "Automatic".into(), |n| n.to_string()),
                    );
                    field(
                        ui,
                        "Quality",
                        p.quality
                            .preset
                            .map_or_else(|| "Automatic".into(), |v| format!("{v:?}")),
                    );
                }
            },
        );
        if scenes {
            self.request_scene_manager();
        }
    }
}
