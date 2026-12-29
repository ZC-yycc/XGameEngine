//! 工具栏只提交已经展示过的计划。关闭、取消或按 Escape 直接丢弃计划。
use super::{project::display_path, scene_prompt::Prompt, theme::*, EditorApp};
use crate::EditorState;
use eframe::egui::{self, RichText, Ui};
use std::path::{Path, PathBuf};
use xgc_base::EntityId;
use xgc_host::prefab::{PrefabApply, PrefabChange};
use xgc_world::WorldData;

pub(super) struct ApplyPrompt {
    plan: PrefabApply,
    selection: EntityId,
    file: PathBuf,
    draft: WorldData,
}

impl EditorApp<'_> {
    pub(super) fn request_apply(&mut self) {
        match self.state.plan_selected_prefab() {
            Err(err) => self.status = Some(err),
            Ok(plan) => {
                self.prompt = Some(Prompt::Apply(Box::new(ApplyPrompt {
                    plan,
                    selection: self.state.selected().expect("Plan verified the selection"),
                    file: self
                        .state
                        .path()
                        .expect("Plan verified the scene path")
                        .to_owned(),
                    draft: self.state.world().world_data(),
                })));
            }
        }
    }

    pub(super) fn show_apply(&mut self, ctx: &egui::Context, preview: Box<ApplyPrompt>) {
        match preview.show(ctx) {
            None => {
                self.prompt = Some(Prompt::Apply(preview));
                return;
            }
            Some(true) => {
                self.status = Some(preview.commit(&mut self.state).unwrap_or_else(|err| err));
                self.tree.refresh_sources();
            }
            Some(false) => {}
        }
        ctx.request_repaint();
    }
}

impl ApplyPrompt {
    fn commit(self, state: &mut EditorState) -> Result<String, String> {
        // 撤销后可走到修订号相同的另一条分支，不能只依赖 revision。
        if state.selected() != Some(self.selection)
            || state.path() != Some(&self.file)
            || state.world().world_data() != self.draft
        {
            return Err("Scene, selection or draft changed. Preview again.".into());
        }
        let count = state.commit_prefab(self.plan)?;
        Ok(format!(
            "Applied {count} members. Save the scene separately."
        ))
    }

    fn show(&self, ctx: &egui::Context) -> Option<bool> {
        let plan = &self.plan;
        let mut choice = None;
        let dialog = egui::Modal::new(egui::Id::new("prefab-write"))
            .backdrop_color(egui::Color32::from_black_alpha(145))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(20.))
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 72.).clamp(320., 648.));
                ui.spacing_mut().item_spacing.y = 8.;
                ui.horizontal(|ui| {
                    icon(ui, Icon::Layers, GOLD);
                    ui.label(
                        RichText::new("Apply to Prefab")
                            .size(18.)
                            .strong()
                            .color(INK),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.colored_label(
                            MUTED,
                            format!(
                                "Selection #{}    {} members after applying",
                                self.selection,
                                plan.members()
                            ),
                        );
                    });
                });
                egui::Frame::none()
                    .fill(FIELD)
                    .inner_margin(10.)
                    .rounding(4.)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.colored_label(
                            BLUE,
                            if plan.is_variant() {
                                "Only this variant will change"
                            } else {
                                "Source asset"
                            },
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(display_path(Path::new(plan.asset())))
                                    .strong()
                                    .color(INK),
                            )
                            .wrap()
                            .selectable(true),
                        );
                        if plan.source().starts_with("guid://") {
                            ui.colored_label(MUTED, plan.source());
                        }
                    });
                egui::ScrollArea::vertical()
                    .id_salt("prefab-changes")
                    .max_height((ctx.screen_rect().height() - 350.).max(100.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if let (Some(first), Some(last)) =
                            (plan.added_source(), plan.last_added_source())
                        {
                            ui.horizontal_wrapped(|ui| {
                                if plan.writes_manifest() {
                                    ui.strong("project.xgc");
                                }
                                let ids = if first == last {
                                    format!("#{first}")
                                } else {
                                    format!("#{first} to #{last}")
                                };
                                ui.colored_label(GOLD, format!("Source IDs assigned on apply  {ids}"));
                            });
                        }
                        for (scene, ids) in plan.scene_writes() {
                            ui.horizontal_wrapped(|ui| {
                                ui.strong(scene);
                                ui.colored_label(GOLD, format!("Unlink {} entities", ids.len()));
                                for id in ids {
                                    ui.label(format!("#{id}"));
                                }
                            });
                        }
                        if plan.changes().is_empty() {
                            ui.label("No changes to apply. Root placement stays in the scene.");
                        } else {
                            ui.colored_label(MUTED, "Changes by source ID");
                            for (i, change) in plan.changes().iter().enumerate() {
                                ui.push_id(i, |ui| show_change(ui, change));
                            }
                        }
                    });
                ui.separator();
                ui.colored_label(GOLD, "This does not save the scene. Undo cannot restore the prefab file.");
                if plan.added_source().is_some() {
                    ui.label("Undo removes new links from the draft. Assigned IDs stay reserved.");
                } else if !plan.removed_sources().is_empty() {
                    ui.label("Saved entities stay in the scene. Invalid links are removed from the draft and undo history.");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!plan.changes().is_empty(), |ui| {
                            tool(ui, Icon::Save, "Apply Changes", INK, true)
                        })
                        .inner
                        .clicked()
                    {
                        choice = Some(true);
                    }
                    if tool(ui, Icon::Close, "Cancel", MUTED, false).clicked() {
                        choice = Some(false);
                    }
                });
            });
        if dialog.should_close() {
            Some(false)
        } else {
            choice
        }
    }
}

fn show_change(ui: &mut Ui, change: &PrefabChange) {
    let color = |added| if added { GREEN } else { AXES[0] };
    match change {
        PrefabChange::Member {
            source_id,
            name,
            parent,
            added,
        } => {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    color(*added),
                    if *added {
                        "Add member"
                    } else {
                        "Remove member"
                    },
                );
                ui.strong(name);
                ui.label(format!("#{source_id}"));
                if let Some(parent) = parent {
                    ui.colored_label(MUTED, format!("Parent #{parent}"));
                }
            });
        }
        PrefabChange::Component {
            source_id,
            component,
            fields,
            added,
        } => {
            let action = if *added {
                "Add Component"
            } else {
                "Remove Component"
            };
            let title = format!("#{source_id}   {action}   {component}");
            ui.collapsing(RichText::new(title).color(color(*added)), |ui| {
                for (name, value) in fields {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(MUTED, name);
                        ui.label(describe(value));
                    });
                }
            });
        }
        PrefabChange::Field {
            source_id,
            component,
            path,
            before,
            after,
        } => {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(MUTED, format!("#{source_id}"));
                ui.strong(format!("{component}.{path}"));
                ui.colored_label(AXES[0], describe(before));
                ui.colored_label(MUTED, "→");
                ui.colored_label(GREEN, describe(after));
            });
        }
    }
}
