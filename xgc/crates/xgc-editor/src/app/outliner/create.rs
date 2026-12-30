//! 标题入口和空白处使用同一菜单。剪贴板只随本场景的层级树存活。
use super::{egui, EditorApp, EntityId};
use crate::{
    app::{
        scene_prompt::{line_input, Prompt},
        theme::*,
    },
    AssetEntry, AssetKind,
};

#[derive(Default)]
pub(in crate::app) struct NewObject {
    name: String,
    focused: bool,
    error: Option<String>,
}

impl EditorApp<'_> {
    pub(in crate::app) fn new_object(&mut self) {
        if self.prompt.is_none() && !self.state.is_playing() {
            self.prompt = Some(Prompt::NewObject(NewObject::default()));
        }
    }

    pub(in crate::app) fn show_new_object(&mut self, ctx: &egui::Context, mut draft: NewObject) {
        let mut apply = false;
        let mut cancel = false;
        let dialog = egui::Modal::new(egui::Id::new("new-object"))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(18.))
            .show(ctx, |ui| {
                ui.set_width(336.);
                ui.spacing_mut().item_spacing.y = 9.;
                ui.horizontal(|ui| {
                    icon(ui, Icon::New, BLUE);
                    ui.label(egui::RichText::new("New Empty Object").size(18.).strong());
                });
                let enter = line_input(ui, &mut draft.name, "Object name", !draft.focused);
                draft.focused = true;
                if let Some(error) = &draft.error {
                    warning(ui, error);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ready = !draft.name.trim().is_empty();
                    apply = ui
                        .add_enabled_ui(ready, |ui| {
                            tool(ui, Icon::New, "Create Object", BLUE, true)
                        })
                        .inner
                        .clicked()
                        || (ready && enter);
                    cancel = tool(ui, Icon::Close, "Cancel", MUTED, false).clicked();
                });
            });
        if cancel || dialog.should_close() {
            return;
        }
        if apply {
            match self.state.spawn_entity(draft.name.trim()) {
                Ok(id) => {
                    self.reveal_object(id);
                    return;
                }
                Err(error) => draft.error = Some(error),
            }
        }
        self.prompt = Some(Prompt::NewObject(draft));
    }

    fn capture_selection(
        &mut self,
        target: Option<EntityId>,
        keep_parents: bool,
    ) -> Result<xgc_world::SceneBranch, String> {
        let ids = match target {
            Some(id) if !self.state.group().contains(&id) => vec![id],
            _ => self.state.selection(),
        };
        let groups = self.tree.selected_branches(&self.state, &ids)?;
        self.state
            .world()
            .copy_branches(&groups, keep_parents)
            .map_err(|_| "Cannot copy these branches. Check their parents and prefab links.".into())
    }

    pub(in crate::app) fn copy_object(&mut self, target: Option<EntityId>) {
        if self.state.is_playing() {
            return;
        }
        self.tree.clipboard = None;
        self.status = Some(match self.capture_selection(target, false) {
            Ok(snapshot) => {
                self.tree.clipboard = Some(snapshot);
                "Copied scene selection.".into()
            }
            Err(error) => error,
        });
    }

    pub(in crate::app) fn paste_object(&mut self) {
        if self.state.is_playing()
            || self.prompt.is_some()
            || self.windows.exporting()
            || !self.name_ready()
        {
            return;
        }
        if let Some(branch) = &self.tree.clipboard {
            match self.state.paste_branch(branch) {
                Ok(first) => {
                    let roots = branch.pasted_roots(first);
                    self.select_from_scene(roots);
                    self.status = Some(format!("Pasted selection from #{first}"));
                }
                Err(_) => {
                    self.status = Some(
                        "Paste failed. Check external references and project write access.".into(),
                    )
                }
            }
        }
    }

    pub(in crate::app) fn duplicate_objects(&mut self, target: Option<EntityId>) {
        if self.state.is_playing()
            || self.prompt.is_some()
            || self.windows.exporting()
            || !self.name_ready()
        {
            return;
        }
        self.status = Some(match self.capture_selection(target, true) {
            Ok(snapshot) => match self.state.paste_branch(&snapshot) {
                Ok(first) => {
                    self.select_from_scene(snapshot.pasted_roots(first));
                    format!("Duplicated selection from #{first}")
                }
                Err(_) => "Duplicate failed. Check references and project write access.".into(),
            },
            Err(error) => error,
        });
    }

    pub(in crate::app) fn group_objects(&mut self) {
        if self.state.is_playing()
            || self.prompt.is_some()
            || self.windows.exporting()
            || !self.name_ready()
        {
            return;
        }
        let ids = self.state.selection();
        let result = self
            .state
            .spawn_batch(|world, first| Ok((world.plan_group(&ids, first)?, first)));
        self.status = Some(match result {
            Ok(id) => {
                self.reveal_object(id);
                format!("Created Group #{id}. Press F2 to rename.")
            }
            Err(e) if e.is_ascii() => e,
            Err(_) => "Group failed. Check the scene and project write access.".into(),
        });
    }

    pub(super) fn create_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(144.);
        ui.spacing_mut().interact_size.y = 25.;
        ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
            if ui
                .button("New Empty Object")
                .on_hover_text("Ctrl+Shift+N")
                .clicked()
            {
                ui.close_menu();
                self.new_object();
            }
            if ui
                .add_enabled(
                    self.state.project_root().is_some(),
                    egui::Button::new("Add Model"),
                )
                .on_disabled_hover_text("Open a project first")
                .clicked()
            {
                ui.close_menu();
                let selection = self
                    .visible_asset()
                    .map(str::to_owned)
                    .filter(|path| AssetKind::from_path(path) == AssetKind::Model);
                self.add_model(selection);
            }
            if ui
                .add_enabled(
                    self.tree.clipboard.is_some(),
                    egui::Button::new("Paste Object"),
                )
                .on_disabled_hover_text("Copy an object in the Hierarchy first")
                .on_hover_text("Ctrl+V")
                .clicked()
            {
                ui.close_menu();
                self.paste_object();
            }
            self.hud_create_menu(ui);
        });
    }

    pub(super) fn blank_area(&mut self, ui: &mut egui::Ui) {
        if self.state.is_playing() || ui.available_height() < 1. {
            return;
        }
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
        response.context_menu(|ui| self.create_menu(ui));
        self.tree.menu_open |= response.context_menu_opened();
        if let Some(asset) = response.dnd_hover_payload::<AssetEntry>() {
            let valid = asset.kind == AssetKind::Model && self.state.project_root().is_some();
            ui.ctx().set_cursor_icon(if valid {
                egui::CursorIcon::Copy
            } else {
                egui::CursorIcon::NotAllowed
            });
            if valid {
                ui.painter()
                    .rect_stroke(rect.shrink(1.), 3., egui::Stroke::new(1., BLUE));
            }
            // egui 会先取走载荷再检查类型。工具页签需留给外层停靠区。
            if response.dnd_release_payload::<AssetEntry>().is_some() {
                if asset.kind == AssetKind::Model {
                    self.add_model(Some(asset.path.clone()));
                } else {
                    self.status = Some("Drop a model file here".into());
                }
            }
        }
    }
}
