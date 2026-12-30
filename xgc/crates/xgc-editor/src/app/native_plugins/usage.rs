//! 仅解除工程登记。静态引用、作者未保存的内容和可恢复记录共用组件 ID 匹配。
use super::{EditorApp, Panel, Ui, BLUE, GOLD, MUTED};
use crate::{history::HistoryEntry, EditorState};
use eframe::egui;
use xgc_store::project::NativePluginUsage;
use xgc_world::SceneBranch;

fn collect(
    state: &EditorState,
    branch: Option<&SceneBranch>,
    index: usize,
) -> Result<NativePluginUsage, &'static str> {
    let project = state.project.as_ref().ok_or("Open a project first.")?;
    let declaration = project
        .manifest()
        .native_plugins
        .get(index)
        .ok_or("Rescan the project first.")?;
    let mut usage = project
        .native_plugin_usage(declaration)
        .map_err(|_| "Cannot verify all files. Check the project and rescan.")?;
    usage.add_snapshot("Current draft", &state.world.world_data().entities);
    for (name, history) in [("Undo history", &state.undo), ("Redo history", &state.redo)] {
        for entry in history {
            let snapshot = match entry {
                HistoryEntry::World(world) => world.entities.as_slice(),
                HistoryEntry::Entity { data, .. } => std::slice::from_ref(data),
            };
            usage.add_snapshot(name, snapshot);
        }
    }
    if let Some(branch) = branch {
        usage.add_snapshot("Scene clipboard", branch.entities());
    }
    Ok(usage)
}

impl Panel {
    fn usage_rows(&self, ui: &mut Ui, state: &EditorState, editing: bool) -> bool {
        let Some(result) = &self.usage else {
            return false;
        };
        let usage = match result {
            Ok(usage) => usage,
            Err(e) => {
                ui.colored_label(GOLD, *e);
                return false;
            }
        };
        let clicked = ui
            .horizontal_wrapped(|ui| {
                let remove = ui
                    .add_enabled(
                        editing && usage.can_remove(),
                        egui::Button::new("Unregister Plugin"),
                    )
                    .on_hover_text("Remove the declaration from project.xgc. Keep both files.")
                    .on_disabled_hover_text(
                        "Resolve all references and stop Play or export. Check Usage to refresh.",
                    )
                    .clicked();
                ui.colored_label(
                    MUTED,
                    format!(
                        "{} scenes   {} prefabs   {} references",
                        usage.scenes,
                        usage.prefabs,
                        usage.references().len()
                    ),
                );
                remove
            })
            .inner;
        if usage.can_remove() {
            ui.label("No component references found.");
            ui.colored_label(
                MUTED,
                "Both files will stay on disk. Check dynamic script uses separately.",
            );
            return clicked;
        }
        ui.label("Resolve references and unreadable files before unregistering.");
        egui::ScrollArea::vertical()
            .id_salt("plugin-usage")
            .show(ui, |ui| {
                for file in usage.unreadable() {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(GOLD, "Unreadable");
                        ui.label(file);
                    });
                }
                for (source, entity, id) in usage.references() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(source);
                        ui.colored_label(MUTED, format!("#{}", entity.raw()));
                        if let Some(schema) = state.component_registry().get(*id) {
                            ui.colored_label(BLUE, &schema.name);
                        }
                    });
                }
                ui.colored_label(
                MUTED,
                "Save and reopen to clear history. Copy another object to replace the clipboard.",
            );
            });
        false
    }
}

impl EditorApp<'_> {
    pub(super) fn show_plugin_usage(
        &mut self,
        ui: &mut Ui,
        index: usize,
        check: bool,
        editing: bool,
    ) {
        let panel = &mut self.windows.plugins;
        if check {
            panel.review = None;
            panel.message = None;
            panel.usage = Some(collect(&self.state, self.tree.clipboard.as_ref(), index));
        }
        if !panel.usage_rows(ui, &self.state, editing) {
            return;
        }
        // 检查后场景、历史、剪贴板和其他编辑器都可能继续改动。提交边界重查，保留全部文件。
        let latest = collect(&self.state, self.tree.clipboard.as_ref(), index);
        let Ok(ref usage) = latest else {
            panel.usage = Some(latest);
            return;
        };
        if !usage.can_remove() {
            panel.usage = Some(latest);
            return;
        }
        let Some(project) = self.state.project.as_mut() else {
            return;
        };
        let item = &project.manifest().native_plugins[index];
        // 清单允许两个文件异名。只为原来同一对文件预选候选项。
        let candidate = item
            .metadata
            .strip_suffix(".json")
            .filter(|stem| item.library == format!("{stem}.dll"))
            .map(|stem| super::Pair::New(stem.to_owned()));
        match project.unregister_native_plugin(usage, &self.state.world.world_data()) {
            Ok(world) => {
                self.state.world = world;
                self.plugin_details = None;
                self.play_trust = Default::default();
                if let Some(pair) = candidate {
                    panel.selected = Some(pair);
                }
                panel.refresh(project, false);
                self.status = Some("Plugin unregistered. Descriptor and library kept.".into());
            }
            Err(_) => {
                panel.usage = Some(Err("Project changed or write failed. Check Usage again."));
            }
        }
        ui.ctx().request_repaint();
    }
}
