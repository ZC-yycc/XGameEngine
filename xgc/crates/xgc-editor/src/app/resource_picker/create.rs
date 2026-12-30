//! 只创建新文件。脚本挂载仍由原槽位在预览后显式提交。
use super::{source, Action, EditorState, Picker, ACTIVE, AXES, MUTED};
use crate::resource_ops::ScriptPreview;
use eframe::egui::{self, vec2, Ui};
use xgc_store::project::ScriptIssue;

#[derive(Default)]
pub(super) struct Draft {
    name: String,
    code: String,
    checked: Option<ScriptPreview>,
    error: Option<&'static str>,
    discarding: bool,
}

fn hint(issue: ScriptIssue) -> &'static str {
    match issue {
        ScriptIssue::Name => "Enter a valid file name without folders.",
        ScriptIssue::Project => "Cannot verify this project. Check the manifest and retry.",
        ScriptIssue::Directory => "Check the script folder and its permissions.",
        ScriptIssue::Exists => "File already exists. Choose another name.",
        ScriptIssue::Metadata => "Metadata already exists. Choose another name.",
        ScriptIssue::Write => "Cannot create file. Check permissions and disk space.",
    }
}

impl Draft {
    pub(super) fn dirty(&self) -> bool {
        !self.name.is_empty() || !self.code.is_empty()
    }

    fn check(&mut self, state: &EditorState, create: bool) -> Option<String> {
        self.error = None;
        self.discarding = false;
        if self.code.trim().is_empty() {
            self.error = Some("Enter Lua source first.");
            return None;
        }
        let path = state
            .project
            .as_ref()
            .ok_or(ScriptIssue::Project)
            .and_then(|p| p.script_path(&self.name));
        let result =
            ScriptPreview::check(path.as_deref().unwrap_or("Draft.lua"), self.code.clone());
        let ok = result.error.is_none();
        self.checked = Some(result);
        if !create || !ok {
            return None;
        }
        if state.is_playing() {
            self.error = Some("Read-only during Play");
            return None;
        }
        let result = state
            .project
            .as_ref()
            .ok_or(ScriptIssue::Project)
            .and_then(|p| p.create_script(&self.name, &self.code));
        match result {
            Ok(path) => Some(path),
            Err(e) => {
                self.error = Some(hint(e));
                None
            }
        }
    }
}

impl Picker {
    pub(super) fn draw_script(&mut self, ui: &mut Ui, state: &EditorState) -> Option<Action> {
        let draft = self.script.as_mut()?;
        let narrow = ui.available_width() < 620.;
        let mut check = false;
        let mut create = false;
        let mut back = false;
        let mut controls = |ui: &mut Ui| {
            if draft.discarding {
                if ui.button("Keep Editing").clicked() {
                    draft.discarding = false;
                }
                back = ui.button("Discard Draft").clicked();
            } else {
                if ui.button("Back").clicked() {
                    draft.discarding = draft.dirty();
                    back = !draft.discarding;
                }
                check = ui.button("Check Syntax").clicked();
                create = ui
                    .add_enabled(
                        !state.is_playing(),
                        egui::Button::new("Create File").fill(ACTIVE),
                    )
                    .clicked();
            }
        };
        ui.horizontal(|ui| {
            ui.strong("New Lua Script");
            if !narrow {
                ui.separator();
                controls(ui);
            }
        });
        if narrow {
            ui.horizontal(controls);
        }
        if back {
            self.script = None;
            return None;
        }
        let name_changed = ui
            .horizontal(|ui| {
                let dir = state
                    .project
                    .as_ref()
                    .and_then(|p| p.script_directory().ok())
                    .unwrap_or_default();
                let prefix = format!("{dir}/");
                ui.add_sized(
                    vec2(ui.available_width().min(640.) * 0.28, 22.),
                    egui::Label::new(egui::RichText::new(&prefix).color(MUTED)).truncate(),
                )
                .on_hover_text(prefix);
                ui.add(
                    egui::TextEdit::singleline(&mut draft.name)
                        .desired_width((ui.available_width() - 45.).clamp(80., 380.))
                        .hint_text("File name"),
                )
                .changed()
            })
            .inner;
        if let Some(e) = draft.error {
            ui.colored_label(AXES[0], e);
        } else if let Some(result) = &draft.checked {
            source::status(ui, result);
        } else {
            ui.colored_label(MUTED, "Creates a .lua file. Apply Script attaches it.");
        }
        let mut edited = false;
        let height = ui.available_height().max(80.);
        egui::ScrollArea::vertical()
            .id_salt("lua-draft")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                edited = ui
                    .add(
                        egui::TextEdit::multiline(&mut draft.code)
                            .code_editor()
                            .min_size(vec2(0., height))
                            .hint_text("Lua source")
                            .desired_width(f32::INFINITY),
                    )
                    .changed();
            });
        if edited || name_changed {
            draft.checked = None;
            draft.error = None;
            draft.discarding = false;
        }
        if check || create {
            if let Some(path) = draft.check(state, create) {
                self.script = None;
                self.query = path.clone();
                self.path = Some(path);
                return Some(Action::Refresh);
            }
        }
        None
    }
}
