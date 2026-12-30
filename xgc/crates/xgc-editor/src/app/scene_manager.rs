//! 发布顺序与入口独立编辑。确认前仅持有目录副本，始终保留当前场景草稿。
use super::{scene_prompt::line_input, theme::*, windows::Tab, EditorApp};
use eframe::egui::{self, RichText, Ui};
use xgc_base::path::normalize_project_relative;
use xgc_store::{SceneCatalog, SceneFile};

pub(super) struct SceneManager {
    original: SceneCatalog,
    catalog: SceneCatalog,
    add: String,
    focus: bool,
    error: Option<String>,
}

impl EditorApp<'_> {
    pub(super) fn request_scene_manager(&mut self) {
        let Some(project) = self.state.project.as_ref() else {
            return;
        };
        self.immersive = false;
        if self.windows.scenes.is_some() {
            self.open_tab(Tab::Scenes);
            return;
        }
        let mut catalog = project.manifest().scene_catalog.clone();
        for key in catalog
            .build_order
            .iter_mut()
            .chain(std::iter::once(&mut catalog.entry_scene))
        {
            *key = normalize_project_relative(key).expect("Validated scene registration");
        }
        self.windows.scenes = Some(SceneManager {
            original: catalog.clone(),
            catalog,
            add: String::new(),
            focus: true,
            error: None,
        });
        self.open_tab(Tab::Scenes);
    }

    pub(super) fn show_scene_manager(&mut self, ui: &mut Ui) {
        let editable = !self.state.is_playing() && !self.windows.exporting();
        let Some(manager) = &mut self.windows.scenes else {
            return;
        };
        let mut save = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            ui.strong("Build order");
            if manager.dirty() {
                ui.colored_label(GOLD, "Unsaved");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if manager.add.trim().is_empty() {
                    "Save Settings"
                } else {
                    "Save and Add"
                };
                save = ui
                    .add_enabled_ui(editable, |ui| tool(ui, Icon::Save, label, INK, true))
                    .inner
                    .on_disabled_hover_text("Stop Play or wait for the export to finish")
                    .clicked();
                cancel = ui
                    .button("Cancel")
                    .on_hover_text("Discard Scene List changes")
                    .clicked();
            });
        });
        line_input(
            ui,
            &mut manager.add,
            "New scene name (optional)",
            std::mem::take(&mut manager.focus),
        );
        if let Some(err) = &manager.error {
            ui.add(egui::Label::new(RichText::new(err).color(AXES[0])).truncate())
                .on_hover_text(err);
        }
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(INK, format!("{} in package", manager.catalog.files.len()))
                .on_hover_text(
                    "All registered scenes are packaged, including scenes without an index.",
                );
            ui.separator();
            ui.colored_label(
                INK,
                format!("{} indexed", manager.catalog.build_order.len()),
            )
            .on_hover_text("Level indices start at zero. Startup is independent.");
            ui.separator();
            if let Some(drag) = egui::DragAndDrop::payload::<Moving>(ui.ctx()) {
                ui.colored_label(BLUE, "Esc to cancel");
                ui.add(egui::Label::new(&drag.scene).truncate());
            } else {
                ui.colored_label(MUTED, "Drag to reorder");
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("order")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                manager.list(ui);
            });
        if cancel {
            self.windows.close(Tab::Scenes);
            self.status = None;
            return;
        }
        if save && editable {
            let Some(project) = self.state.project.as_mut() else {
                return;
            };
            let add = (!manager.add.trim().is_empty()).then_some(manager.add.as_str());
            let catalog = &manager.catalog;
            match project.edit_scenes(&catalog.entry_scene, &catalog.build_order, add) {
                Ok(()) => {
                    self.status = Some(if let Some(name) = add {
                        format!("Added scene {name}. Select its tab to open it.")
                    } else {
                        "Saved startup scene and build order".into()
                    });
                    self.windows.close(Tab::Scenes);
                }
                Err(err) => manager.error = Some(super::windows::settings_error(&err, true).into()),
            }
        }
    }
}

impl SceneManager {
    pub(super) fn dirty(&self) -> bool {
        !self.add.trim().is_empty() || self.catalog != self.original
    }

    fn list(&mut self, ui: &mut Ui) {
        let catalog = &self.catalog;
        let order = &catalog.build_order;
        let moving = egui::DragAndDrop::payload::<Moving>(ui.ctx());
        let mut edit = None;
        let files: std::collections::HashMap<_, _> = catalog
            .files
            .iter()
            .map(|file| (file.scene.as_str(), file))
            .collect();
        // 显示顺序由索引决定。无索引的行保持清单登记顺序，不接受拖放。
        let indexed: std::collections::HashSet<_> = order.iter().map(String::as_str).collect();
        let rows = order.iter().map(|scene| files[scene.as_str()]).chain(
            catalog
                .files
                .iter()
                .filter(|f| !indexed.contains(f.scene.as_str())),
        );

        if moving.is_some() {
            edge_scroll(ui);
        }
        for (i, file) in rows.enumerate() {
            let included = i < order.len();
            let source = moving.as_ref().is_some_and(|drag| drag.scene == file.scene);
            let row = ui
                .push_id(&file.scene, |ui| {
                    let stacked = ui.available_width() < 465.;
                    let mut buttons = |ui: &mut Ui| {
                        if let Some(action) = self.controls(ui, file, i) {
                            edit = Some(action);
                        }
                    };
                    ui.horizontal(|ui| {
                        scene_label(ui, file, i, included, source, stacked);
                        if !stacked {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                &mut buttons,
                            );
                        }
                    });
                    if stacked {
                        // 滚动区剩余高度可能很大，行内居中只允许占一行。
                        ui.horizontal(|ui| {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                buttons,
                            );
                        });
                    }
                })
                .response;
            if included && moving.is_some() {
                edit = drop_scene(ui, &row, order, i).or(edit);
            }
        }
        if let Some(edit) = edit {
            let order = &mut self.catalog.build_order;
            match edit {
                Edit::Move(from, to) => {
                    let scene = order.remove(from);
                    order.insert(to, scene);
                }
                Edit::Start(key) => self.catalog.entry_scene = key,
                Edit::Exclude(i) => {
                    order.remove(i);
                }
                Edit::Include(key) => order.push(key),
            }
            ui.ctx().request_repaint();
        }
    }
    fn controls(&self, ui: &mut Ui, file: &SceneFile, i: usize) -> Option<Edit> {
        let mut edit = None;
        let order = &self.catalog.build_order;
        let included = i < order.len();
        let move_to = |to| Edit::Move(i, to);
        if included {
            if ui
                .button("Exclude")
                .on_hover_text("Remove the index only. The scene stays in the package.")
                .clicked()
            {
                edit = Some(Edit::Exclude(i));
            }
            if ui
                .add_enabled(i + 1 < order.len(), egui::Button::new("Down"))
                .clicked()
            {
                edit = Some(move_to(i + 1));
            }
            if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                edit = Some(move_to(i - 1));
            }
        } else {
            if ui
                .button("Include")
                .on_hover_text("Append to the indexed order")
                .clicked()
            {
                edit = Some(Edit::Include(file.scene.clone()));
            }
            ui.colored_label(MUTED, "By name")
                .on_hover_text("In the package without a numeric index");
        }
        if file.scene == self.catalog.entry_scene {
            ui.colored_label(GREEN, "Startup")
                .on_hover_text("Project startup. A build profile can override this scene.");
        } else if ui.button("Set Startup").clicked() {
            edit = Some(Edit::Start(file.scene.clone()));
        }

        edit
    }
}

fn scene_label(
    ui: &mut Ui,
    file: &SceneFile,
    i: usize,
    included: bool,
    source: bool,
    stacked: bool,
) {
    let width = if stacked {
        ui.available_width()
    } else {
        ui.available_width() - 278.
    };
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, 25.),
        if included {
            egui::Sense::drag()
        } else {
            egui::Sense::hover()
        },
    );
    let active = response.hovered() && included;
    if active || source {
        ui.painter().rect_filled(
            rect,
            2.,
            if source {
                BLUE.gamma_multiply(0.28)
            } else {
                FIELD
            },
        );
    }
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    // 文字选择也会占用拖动手势。行内统一由场景拖柄处理。
    content.style_mut().interaction.selectable_labels = false;
    if included {
        let (grip, _) = content.allocate_exact_size(egui::vec2(12., 18.), egui::Sense::hover());
        for x in [-2., 2.] {
            for y in [-4., 0., 4.] {
                content
                    .painter()
                    .circle_filled(grip.center() + egui::vec2(x, y), 1.25, MUTED);
            }
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            response.dnd_set_drag_payload(Moving {
                scene: file.scene.clone(),
                from: i,
            });
        }
        if active {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
    } else {
        icon(&mut content, Icon::File, MUTED);
    }
    content.add_sized(
        [28., 23.],
        egui::Label::new(
            RichText::new(if included {
                i.to_string()
            } else {
                "—".into()
            })
            .color(if source { BLUE } else { MUTED }),
        ),
    );
    content.add(egui::Label::new(RichText::new(&file.scene).color(INK)).truncate());
    response.on_hover_ui(|ui| {
        ui.strong(&file.scene);
        ui.label(&file.world);
        if included {
            ui.label("Drag to change the level index");
        }
    });
}
fn edge_scroll(ui: &Ui) {
    let viewport = ui.clip_rect();
    let pointer = ui.input(|i| i.pointer.hover_pos());
    if ui.input(|i| i.pointer.primary_down()) {
        if let Some(pos) = pointer.filter(|pos| viewport.contains(*pos)) {
            let speed =
                (pos.y - viewport.bottom() + 21.).max(0.) - (viewport.top() + 21. - pos.y).max(0.);
            if speed != 0. {
                let dt = ui.input(|i| i.stable_dt.min(0.05));
                ui.scroll_with_delta_animation(
                    egui::vec2(0., -speed * dt * 24.),
                    egui::style::ScrollAnimation::none(),
                );
                ui.ctx().request_repaint();
            }
        }
    }
}

fn drop_scene(ui: &Ui, row: &egui::Response, order: &[String], i: usize) -> Option<Edit> {
    let pointer = ui.input(|i| i.pointer.hover_pos());
    if let Some(drag) = row.dnd_hover_payload::<Moving>() {
        // 拖动始终以原顺序计算插入点。只在左键有效落下时改草稿一次。
        if order.get(drag.from) != Some(&drag.scene) {
            return None;
        }
        let after = pointer.is_some_and(|pos| pos.y >= row.rect.center().y);
        let slot = i + usize::from(after);
        let to = slot - usize::from(drag.from < slot);
        if to != drag.from {
            let y = if after {
                row.rect.bottom()
            } else {
                row.rect.top()
            };
            ui.painter()
                .hline(row.rect.x_range(), y, egui::Stroke::new(2., BLUE));
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if ui.input(|i| i.pointer.primary_released())
                && row.dnd_release_payload::<Moving>().is_some()
            {
                return Some(Edit::Move(drag.from, to));
            }
        }
    }

    None
}
struct Moving {
    scene: String,
    from: usize,
}

enum Edit {
    Move(usize, usize),
    Start(String),
    Exclude(usize),
    Include(String),
}
