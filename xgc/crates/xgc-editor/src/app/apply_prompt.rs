//! 工具栏只提交已经展示过的计划。关闭、取消或按 Escape 直接丢弃计划。
use super::{project::display_path, scene_prompt::Prompt, theme::*, EditorApp};
use crate::EditorState;
use eframe::egui::{self, RichText, Ui};
use std::path::{Path, PathBuf};
use xgc_base::EntityId;
use xgc_host::prefab::{PrefabApply, PrefabChange};
use xgc_reflect::Value;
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
                    selection: self.state.selected().expect("计划已校验选中实体"),
                    file: self.state.path().expect("计划已校验场景路径").to_owned(),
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
            return Err("场景、选择或草稿已变化，请重新预览".into());
        }
        let count = state.commit_prefab(self.plan)?;
        Ok(format!("已将 {count} 个成员写回预制体，场景草稿需另行保存"))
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
                        RichText::new("预制体写回预览")
                            .size(18.)
                            .strong()
                            .color(INK),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.colored_label(
                            MUTED,
                            format!(
                                "选中 #{}    写回后共 {} 个成员",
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
                                "来源变体 · 只写本层"
                            } else {
                                "来源资产"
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
                                    format!("#{first} 至 #{last}")
                                };
                                ui.colored_label(GOLD, format!("确认后分配来源编号 {ids}"));
                            });
                        }
                        for (scene, ids) in plan.scene_writes() {
                            ui.horizontal_wrapped(|ui| {
                                ui.strong(scene);
                                ui.colored_label(GOLD, format!("解除 {} 个实体的关联", ids.len()));
                                for id in ids {
                                    ui.label(format!("#{id}"));
                                }
                            });
                        }
                        if plan.changes().is_empty() {
                            ui.label("没有可写回的变化。实例根节点的摆放位置留在场景中。");
                        } else {
                            ui.colored_label(MUTED, "成员与字段变化 · 按来源编号排列");
                            for (i, change) in plan.changes().iter().enumerate() {
                                ui.push_id(i, |ui| show_change(ui, change));
                            }
                        }
                    });
                ui.separator();
                ui.colored_label(GOLD, "不会保存场景草稿。撤销无法还原已写入的文件。");
                if plan.added_source().is_some() {
                    ui.label("撤销只解除草稿中的新关联，已分配的来源编号不会回收。");
                } else if !plan.removed_sources().is_empty() {
                    ui.label("保留已保存的场景实体。草稿和撤销历史会同步解除失效的来源关联。");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!plan.changes().is_empty(), |ui| {
                            tool(ui, Icon::Save, "确认写回", INK, true)
                        })
                        .inner
                        .clicked()
                    {
                        choice = Some(true);
                    }
                    if tool(ui, Icon::Close, "取消", MUTED, false).clicked() {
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
                        "新增成员"
                    } else {
                        "移除成员"
                    },
                );
                ui.strong(name);
                ui.label(format!("#{source_id}"));
                if let Some(parent) = parent {
                    ui.colored_label(MUTED, format!("父级 #{parent}"));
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
                "添加组件"
            } else {
                "移除组件"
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

fn describe(value: &Value) -> String {
    match value {
        Value::String(s) if s.is_empty() => "\"\"".into(),
        Value::String(s) => s.clone(),
        Value::Bool(v) => v.to_string(),
        Value::I64(v) => v.to_string(),
        Value::F64(v) => v.to_string(),
        Value::Entity(id) => format!("#{id}"),
        Value::Vec2(v) => format!("{v:?}"),
        Value::Vec3(v) => format!("{v:?}"),
        Value::Quat(v) | Value::Vec4(v) => format!("{v:?}"),
        Value::List(items) => format!(
            "[{}]",
            items.iter().map(describe).collect::<Vec<_>>().join(", ")
        ),
        Value::Map(_) | Value::Struct(_) | Value::Enum { .. } => format!("{value:?}"),
    }
}
