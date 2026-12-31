//! 每层只编辑出向位。反向许可和最终配对取自仿真使用的同一份过滤表。
use super::{field, Draft, ProjectSettings};
use crate::app::{scene_prompt::line_input, theme::*};
use eframe::egui::{self, Ui};
use xgc_base::{
    layer::{CollisionLayers, LayerIndex},
    path::normalize_project_relative,
};
use xgc_sim::{Binding, InputMap};
use xgc_store::ProjectSession;
mod bindings;

#[derive(Default)]
pub(super) struct Panel {
    bindings: Option<Result<InputMap, &'static str>>,
    editor: Option<bindings::MapDraft>,
    created: Option<(String, InputMap)>,
    layer: u8,
}

fn read_input(project: &ProjectSession, path: &str) -> Result<InputMap, &'static str> {
    let file = project
        .resolve_input_file(path)
        .map_err(|_| "Choose an input file inside the project.")?;
    InputMap::load(&file).map_err(|_| "Invalid input map. Fix the file and try again.")
}

impl Draft {
    // 预览仅供查阅。保存时重读候选映射，避免确认预览后文件已损坏。
    pub(super) fn check_options(&self, project: &ProjectSession) -> Result<(), &'static str> {
        if self.options.editing_map() {
            return Err("Finish the input map first.");
        }
        if self.values.input != self.base.input {
            if let Some(path) = &self.values.input {
                let current = read_input(project, path)?;
                if self
                    .options
                    .created
                    .as_ref()
                    .is_some_and(|(p, map)| p == path && *map != current)
                {
                    return Err("Input file changed. Check Bindings before saving.");
                }
            }
        }
        let a = &self.base.content;
        let b = &self.values.content;
        let valid = |path: &str| {
            normalize_project_relative(path)
                .is_ok_and(|dir| xgc_asset::authoring::plain_directory(project.root(), &dir))
        };
        let invalid = "Use an existing folder inside the project.";
        for (old, new) in [
            (&a.models, &b.models),
            (&a.audio, &b.audio),
            (&a.textures, &b.textures),
            (&a.prefabs, &b.prefabs),
            (&a.scripts, &b.scripts),
        ] {
            if old != new && !valid(new) {
                return Err(invalid);
            }
        }
        if a.shaders != b.shaders && b.shaders.as_deref().is_some_and(|s| !valid(s)) {
            return Err(invalid);
        }
        if self.base.search_paths != self.values.search_paths {
            let mut seen = std::collections::BTreeSet::new();
            for raw in &self.values.search_paths {
                if !valid(raw) {
                    return Err(invalid);
                }
                let mut path = normalize_project_relative(raw).map_err(|_| invalid)?;
                if cfg!(windows) {
                    path.make_ascii_lowercase();
                }
                if !seen.insert(path) {
                    return Err("Remove the duplicate search path.");
                }
            }
        }
        Ok(())
    }
}

pub(super) fn content(ui: &mut Ui, settings: &mut ProjectSettings) {
    let add = ui
        .button("Add Search Path")
        .on_hover_text("Search order is top to bottom. Folders are relative to the project.")
        .clicked();
    let paths = &mut settings.search_paths;
    if add {
        paths.push(String::new());
    }
    let count = paths.len();
    let mut change = None;
    for (i, path) in paths.iter_mut().enumerate() {
        ui.push_id(("search-path", i), |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("{}", i + 1));
                let response = ui.add(
                    egui::TextEdit::singleline(path)
                        .desired_width((ui.available_width() - 147.).clamp(75., 420.))
                        .hint_text("Folder"),
                );
                if add && i + 1 == count {
                    response.request_focus();
                    response.scroll_to_me(None);
                }
                if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                    change = Some((i, i - 1));
                }
                if ui
                    .add_enabled(i + 1 < count, egui::Button::new("Down"))
                    .clicked()
                {
                    change = Some((i, i + 1));
                }
                if ui.button("Remove").clicked() {
                    change = Some((i, i));
                }
            });
        });
    }
    if let Some((i, j)) = change {
        if i == j {
            paths.remove(i);
        } else {
            paths.swap(i, j);
        }
    }
    ui.separator();
    let c = &mut settings.content;
    for (name, path) in [
        ("Models", &mut c.models),
        ("Textures", &mut c.textures),
        ("Audio", &mut c.audio),
        ("Prefabs", &mut c.prefabs),
        ("Scripts", &mut c.scripts),
    ] {
        ui.push_id(name, |ui| {
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2(90., 24.), |ui| {
                    ui.set_min_width(90.);
                    ui.colored_label(MUTED, name);
                });
                line_input(ui, path, "Folder", false);
            })
        });
    }
    ui.horizontal(|ui| {
        ui.allocate_ui(egui::vec2(90., 24.), |ui| {
            ui.set_min_width(90.);
            ui.colored_label(MUTED, "Shaders");
        });
        let mut path = c.shaders.clone().unwrap_or_default();
        line_input(ui, &mut path, "Optional folder", false);
        if path != c.shaders.as_deref().unwrap_or_default() {
            c.shaders = (!path.is_empty()).then_some(path);
        }
    });
    ui.colored_label(
        MUTED,
        "Use project-relative paths. Saving does not move files.",
    );
}

fn bindings(list: &[Binding]) -> String {
    if list.is_empty() {
        return "Unbound".into();
    }
    list.iter()
        .map(|binding| match binding {
            Binding::Key(key) => format!("{key:?}"),
            Binding::Pad(button) => format!("Pad {button:?}"),
            Binding::Analog(axis) => format!("Analog {axis:?}"),
            Binding::Mouse(key) => format!("Mouse {key:?}"),
            Binding::Combo(combo) => {
                let mut keys = String::new();
                for (on, label) in [
                    (combo.control, "Ctrl+"),
                    (combo.shift, "Shift+"),
                    (combo.alt, "Alt+"),
                ] {
                    if on {
                        keys.push_str(label);
                    }
                }
                format!("{keys}{:?}", combo.key)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

impl Panel {
    pub(super) fn editing_map(&self) -> bool {
        self.editor.is_some()
    }

    pub(super) fn input(
        &mut self,
        ui: &mut Ui,
        project: &ProjectSession,
        settings: &mut ProjectSettings,
    ) {
        if let Some(editor) = &mut self.editor {
            match editor.draw(ui, project) {
                bindings::Outcome::Editing => {}
                bindings::Outcome::Discard => self.editor = None,
                bindings::Outcome::Created(file) => {
                    let map = self.editor.take().unwrap().map;
                    settings.input = Some(file.clone());
                    self.created = Some((file, map.clone()));
                    self.bindings = Some(Ok(map));
                }
            }
            return;
        }
        let mut path = settings.input.clone().unwrap_or_default();
        let enter = line_input(ui, &mut path, "Input map path", false);
        if path != settings.input.as_deref().unwrap_or_default() {
            settings.input = Some(path);
            self.bindings = None;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    settings.input.is_some(),
                    egui::Button::new("Check Bindings"),
                )
                .clicked()
                || enter
            {
                self.bindings = settings.input.as_deref().map(|s| read_input(project, s));
                if let (Some((previous, values)), Some(Ok(checked))) =
                    (&mut self.created, &self.bindings)
                {
                    if settings.input.as_ref() == Some(previous) {
                        values.clone_from(checked);
                    }
                }
            }
            if ui.button("New Map").clicked() {
                self.editor = Some(bindings::MapDraft::new(InputMap::default(), None));
            }
            if let (Some(Ok(map)), Some(path)) = (&self.bindings, &settings.input) {
                if ui
                    .button("Edit Copy")
                    .on_hover_text("Edit these bindings in a new file. Keep the source unchanged.")
                    .clicked()
                {
                    self.editor = Some(bindings::MapDraft::new(map.clone(), Some(path.clone())));
                }
            }
            if ui
                .add_enabled(settings.input.is_some(), egui::Button::new("Clear Map"))
                .on_hover_text("Remove this assignment without deleting the input file")
                .clicked()
            {
                settings.input = None;
                self.bindings = None;
            }
        });
        if let Some((created, _)) = &self.created {
            if settings.input.as_ref() == Some(created) {
                ui.colored_label(
                    MUTED,
                    "File created. Save Project Settings to use it. Cancel keeps the file.",
                );
            }
        }
        match &self.bindings {
            Some(Ok(map)) => {
                let show = |ui: &mut Ui, name: &str, value: String| {
                    let context = map.context(name);
                    if context == xgc_sim::InputContext::Always {
                        field(ui, name, value);
                    } else {
                        field(
                            ui,
                            name,
                            format!("{}   {value}", bindings::context_label(context)),
                        );
                    }
                };
                for (name, values) in &map.actions {
                    show(ui, name, bindings(values));
                }
                for (name, axis) in &map.axes {
                    show(
                        ui,
                        name,
                        format!(
                            "+ {}   - {}",
                            bindings(&axis.positive),
                            bindings(&axis.negative)
                        ),
                    );
                }
                if map.axes.is_empty() && map.actions.is_empty() {
                    ui.colored_label(GOLD, "No actions or axes in this map");
                }
            }
            Some(Err(err)) => {
                ui.colored_label(GOLD, *err);
            }
            None => {
                ui.colored_label(MUTED,if settings.input.is_some() {
                    "Choose a project-relative RON file. Check Bindings reads the file without saving."
                } else {"No input map assigned. Enter a project-relative path to an existing RON file."});
            }
        }
    }

    pub(super) fn physics(&mut self, ui: &mut Ui, layers: &mut CollisionLayers) {
        let label = |i: u8| format!("Layer {i}");
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("source-layer")
                .width(94.)
                .selected_text(label(self.layer))
                .show_ui(ui, |ui| {
                    for i in 0..=LayerIndex::MAX {
                        let title = layers
                            .names
                            .get(&i)
                            .map_or_else(|| label(i), |name| format!("{i}   {name}"));
                        ui.selectable_value(&mut self.layer, i, title);
                    }
                });
            ui.push_id(self.layer, |ui| {
                let name = layers.names.get(&self.layer).cloned().unwrap_or_default();
                let mut next = name.clone();
                line_input(ui, &mut next, "Layer name", false);
                if next != name {
                    if next.trim().is_empty() {
                        layers.names.remove(&self.layer);
                    } else {
                        layers.names.insert(self.layer, next);
                    }
                }
            });
        });
        let selected = LayerIndex::new(self.layer).unwrap();
        let mut masks = layers.collision_masks();
        let mut mask = masks.mask(selected);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(MUTED, "Allow contact with");
            if ui.button("All").clicked() {
                mask = u32::MAX;
            }
            if ui.button("None").clicked() {
                mask = 0;
            }
        });
        ui.separator();
        for i in 0..=LayerIndex::MAX {
            let target = LayerIndex::new(i).unwrap();
            let bit = target.member();
            let mut allowed = mask & bit != 0;
            ui.horizontal(|ui| {
                if ui.checkbox(&mut allowed, label(i)).changed() {
                    mask ^= bit;
                }
                // 显式全通和缺省有相同行为，浏览不能擅自删掉显式值。
                if masks.mask(selected) != mask {
                    if mask == u32::MAX {
                        layers.masks.remove(&self.layer);
                    } else {
                        layers.masks.insert(self.layer, mask);
                    }
                    masks = layers.collision_masks();
                }
                let pair = masks.allows_pair(selected, target);
                let (color, status) = if pair {
                    (GREEN, "Enabled")
                } else if allowed {
                    (GOLD, "Blocked by target")
                } else {
                    (MUTED, "Blocked")
                };
                ui.colored_label(color, status).on_hover_text(
                    "Both layers must allow contact. Each checkbox edits only the selected layer.",
                );
                if let Some(name) = layers.names.get(&i) {
                    ui.add(egui::Label::new(name).truncate())
                        .on_hover_text(name);
                }
            });
        }
    }
}

pub(super) fn layers_overview(ui: &mut Ui, layers: &CollisionLayers) {
    let masks = layers.collision_masks();
    ui.colored_label(MUTED, "Layers must allow each other to collide.");
    for i in 0..=LayerIndex::MAX {
        let mask = masks.mask(LayerIndex::new(i).unwrap());
        let name = layers.names.get(&i).map_or("", String::as_str);
        field(ui, &format!("Layer {i}"), format!("0x{mask:08X}   {name}"));
    }
}
