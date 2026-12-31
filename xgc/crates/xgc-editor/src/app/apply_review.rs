//! 写回窗口持有只读计划。切换页签保留预览，明确确认时只提交原来的快照。
use super::{project::display_path, theme::*, windows::Tab, EditorApp};
use crate::EditorState;
use eframe::egui::{self, RichText, Ui};
use std::path::{Path, PathBuf};
use xgc_base::EntityId;
use xgc_host::prefab::{PrefabApply, PrefabChange};
use xgc_reflect::FieldPath;
use xgc_world::{
    AnimationLayers, AnimationState, Animator, Component, LodGroup, Parent, PrefabFieldOverride,
    Transform, TransitionKey, TransitionTest, Value, WorldData,
};

pub(super) struct Review {
    plan: PrefabApply,
    selection: EntityId,
    root: EntityId,
    placement: Option<Transform>,
    parent: Option<EntityId>,
    file: PathBuf,
    draft: WorldData,
    branch: u64,
}

fn message(error: String) -> String {
    if error.is_ascii() {
        return error;
    }
    if error.contains("LOD 层级") {
        lod_issue(&error).into()
    } else if error.contains("动画图") {
        graph_issue(&error).into()
    } else if error.contains("动画事件") {
        "Check variant event names and times. Each binding needs one match.".into()
    } else if error.contains("尚未恢复") {
        "Pending prefab transaction. Reopen the project to recover it.".into()
    } else if error.contains("外部修改") || error.contains("已变") || error.contains("过期")
    {
        "Files changed outside the editor. Check the project and preview again.".into()
    } else if error.contains("变体") || error.contains("嵌套") {
        "Check variant overrides, nested assets and their linked instances before retrying.".into()
    } else if error.contains("领号") {
        "Could not reserve source IDs. Refresh the project and preview again.".into()
    } else {
        "Cannot apply this instance. Check its source, member links and file permissions.".into()
    }
}

fn lod_issue(reason: &str) -> &'static str {
    if reason.contains("多个LOD 层级") {
        "Multiple LOD levels match. Check duplicate models or distances and preview again."
    } else {
        "Check the original LOD model and distance, then preview again."
    }
}

fn lod_distance(meters: f32) -> String {
    if meters <= 0. {
        format!("Unlimited ({meters} m)")
    } else {
        format!("{meters} m")
    }
}

fn lod_bindings(ui: &mut Ui, plan: &PrefabApply) {
    let mut entries = plan
        .variant_overrides()
        .iter()
        .filter(|e| e.component == LodGroup::ID)
        .peekable();
    if entries.peek().is_none() {
        return;
    }
    ui.strong("LOD bindings");
    for entry in entries {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(MUTED, format!("#{}", entry.source_id));
            if entry.field_path == "levels" {
                ui.colored_label(GOLD, "Replace entire LOD list");
                return;
            }
            let path = FieldPath::parse(&entry.field_path).ok();
            let Some((model, distance)) = path
                .as_ref()
                .and_then(|p| PrefabFieldOverride::lod_binding(p).ok())
            else {
                ui.colored_label(GOLD, &entry.field_path);
                return;
            };
            let label = |ui: &mut Ui, text: String| {
                ui.add(egui::Label::new(text).wrap().selectable(true))
                    .on_hover_text(&entry.field_path);
            };
            if let Some(model) = model {
                label(ui, format!("Model  {model}"));
            }
            if let Some(meters) = distance {
                label(ui, format!("Distance  {}", lod_distance(meters)));
            }
            let next = match &entry.value {
                Value::String(m) => format!("→  {m}"),
                Value::F64(n) => format!("→  {}", lod_distance(*n as f32)),
                _ => "Replace level".to_owned(),
            };
            ui.add(
                egui::Label::new(RichText::new(next).color(AXES[1]))
                    .wrap()
                    .selectable(true),
            );
        });
    }
}

fn graph_issue(reason: &str) -> &'static str {
    if reason.contains("多个对应项") {
        "Multiple graph items match. Resolve duplicates and preview again."
    } else if reason.contains("缺失的参数") {
        "Restore the transition parameter and preview again."
    } else if reason.contains("驱动模式") {
        "The layer driver changed. Check the clip or state machine and preview again."
    } else {
        "Check the layer, state and transition bindings, then preview again."
    }
}

fn graph_label(path: &str) -> String {
    FieldPath::parse(path)
        .and_then(|field| {
            field.map_keys(|list, key| {
                if list != "transitions" {
                    return Ok(FieldPath::key_segment(key));
                }
                let edge: TransitionKey = serde_json::from_str(key).map_err(|e| e.to_string())?;
                let from = edge.from.as_deref().unwrap_or("Any state");
                let test = match edge.test {
                    Some(TransitionTest::AtLeast(p)) => format!("{p} at least"),
                    Some(TransitionTest::Below(p)) => format!("{p} below"),
                    None => "Always".into(),
                };
                Ok(format!("[{from} → {} · {test}]", edge.to))
            })
        })
        .unwrap_or_else(|_| path.to_owned())
}

impl EditorApp<'_> {
    pub(super) fn request_apply(&mut self) {
        self.windows.review = None;
        match Review::create(&self.state) {
            Err(err) => self.status = Some(message(err)),
            Ok(review) => {
                self.status = None;
                self.windows.review = Some(Box::new(review));
                self.open_tab(Tab::PrefabReview);
            }
        }
    }

    pub(super) fn prefab_review(&mut self, ui: &mut Ui) {
        let Some(review) = self.windows.review.as_ref() else {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.state.can_apply_prefab(),
                        egui::Button::new("Preview Selection"),
                    )
                    .clicked()
                    && self.name_ready()
                {
                    self.request_apply();
                }
                ui.label("Select a linked instance in a saved scene in Edit mode.");
            });
            return;
        };
        let stale = self.state.is_playing() || !review.matches(&self.state);
        let conflict = review.plan.blocked_variant();
        let mut apply = false;
        let mut refresh = false;
        let mut cancel = false;
        let narrow = ui.available_width() < 850.;
        let warning = "Undo cannot restore shared files. Save scene edits separately.";
        ui.horizontal_wrapped(|ui| {
            let ready = !stale && conflict.is_none() && !review.plan.changes().is_empty();
            apply = ui
                .add_enabled_ui(ready, |ui| {
                    tool(ui, Icon::Save, "Apply Changes", INK, ready)
                })
                .inner
                .clicked();
            cancel = tool(ui, Icon::Close, "Cancel", MUTED, false).clicked();
            refresh = ui
                .add_enabled(
                    self.state.can_apply_prefab(),
                    egui::Button::new("Preview Selection"),
                )
                .clicked();
            if !stale && !narrow {
                ui.colored_label(GOLD, warning);
            }
        });
        if stale {
            ui.colored_label(GOLD, "Scene, selection or draft changed. Preview again.");
        } else if let Some((file, reason)) = conflict {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(AXES[0], "Variant blocked");
                ui.add(
                    egui::Label::new(display_path(file).replace('\\', "/"))
                        .selectable(true)
                        .wrap(),
                );
                ui.label(if reason.contains("LOD 层级") {
                    lod_issue(reason)
                } else if reason.contains("动画图") {
                    graph_issue(reason)
                } else if reason.contains("多个动画事件") {
                    "Multiple events match. Resolve duplicate names or times and preview again."
                } else if reason.contains("动画事件") {
                    "Check event names and times, then preview again."
                } else {
                    "Check overrides and nested assets, then preview again."
                });
            });
        } else if narrow {
            ui.colored_label(GOLD, warning);
        }
        review.show(ui);
        if cancel {
            self.windows.close(Tab::PrefabReview);
        } else if refresh && self.name_ready() {
            self.request_apply();
        } else if apply && self.name_ready() {
            let review = self
                .windows
                .review
                .take()
                .expect("A visible review has a plan");
            self.status = Some(review.commit(&mut self.state).unwrap_or_else(message));
            self.windows.close(Tab::PrefabReview);
            self.tree.refresh_sources();
        }
        if cancel || refresh || apply {
            ui.ctx().request_repaint();
        }
    }
}

impl Review {
    fn create(state: &EditorState) -> Result<Self, String> {
        let plan = state.plan_selected_prefab()?;
        let selection = state.selected().expect("Plan verified selection");
        let world = state.world();
        let root = world.prefab_root(selection)?;
        let key = world.key(root).expect("Plan verified root");
        Ok(Self {
            plan,
            selection,
            root,
            parent: world.get::<Parent>(key).map(|v| v.entity),
            placement: world.get::<Transform>(key).cloned(),
            file: state.path().expect("Plan verified scene").to_owned(),
            draft: world.world_data(),
            branch: state.history_branch,
        })
    }

    fn matches(&self, state: &EditorState) -> bool {
        state.selected() == Some(self.selection)
            && state.path() == Some(&self.file)
            && state.history_branch == self.branch
            && state.world().revision() == self.draft.revision
    }

    fn commit(self, state: &mut EditorState) -> Result<String, String> {
        // 预览期间按分支和修订号判断，确认仍逐项复核，覆盖没有记录历史的变更。
        if !self.matches(state) || state.world().world_data() != self.draft {
            return Err("Scene, selection or draft changed. Preview again.".into());
        }
        let count = state.commit_prefab(self.plan)?;
        Ok(format!(
            "Applied {count} members. Save the scene separately."
        ))
    }

    fn show(&self, ui: &mut Ui) {
        ui.separator();
        if ui.available_width() >= 1050. {
            ui.columns(2, |cols| {
                self.scroll(&mut cols[0], "changes", Self::changes);
                cols[1].columns(2, |right| {
                    self.scroll(&mut right[0], "ignored", Self::ignored);
                    self.scroll(&mut right[1], "shared", Self::shared);
                });
            });
        } else {
            self.scroll(ui, "stack", |preview, ui| {
                preview.changes(ui);
                ui.separator();
                preview.ignored(ui);
                ui.separator();
                preview.shared(ui);
            });
        }
    }

    fn scroll(&self, ui: &mut Ui, id: &str, body: impl FnOnce(&Self, &mut Ui)) {
        egui::ScrollArea::vertical()
            .id_salt((id, self.selection, self.draft.revision, self.plan.asset()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 5.;
                body(self, ui);
            });
    }

    fn changes(&self, ui: &mut Ui) {
        let plan = &self.plan;
        ui.horizontal_wrapped(|ui| {
            icon(ui, Icon::Layers, GOLD);
            ui.strong("Apply to Prefab");
            ui.colored_label(
                MUTED,
                format!(
                    "Selection #{}    {} members after applying",
                    self.selection,
                    plan.members()
                ),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                BLUE,
                if plan.is_variant() {
                    "Variant only"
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
        });
        if plan.source().starts_with("guid://") {
            ui.colored_label(MUTED, plan.source());
        }
        lod_bindings(ui, plan);
        let mut events = plan
            .variant_overrides()
            .iter()
            .filter(|o| {
                o.component == Animator::ID
                    && (o.field_path == "events" || o.field_path.starts_with("events["))
            })
            .peekable();
        if events.peek().is_some() {
            ui.strong("Event bindings");
            for entry in events {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(MUTED, format!("#{}", entry.source_id));
                    if entry.field_path == "events" {
                        ui.colored_label(GOLD, "Replace entire event list");
                    } else {
                        ui.add(egui::Label::new(&entry.field_path).selectable(true).wrap());
                    }
                });
            }
        }
        let mut bindings = plan
            .variant_overrides()
            .iter()
            .filter(|entry| matches!(entry.component, AnimationState::ID | AnimationLayers::ID))
            .peekable();
        if bindings.peek().is_some() {
            ui.strong("Graph bindings");
            for entry in bindings {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(MUTED, format!("#{}", entry.source_id));
                    let path = &entry.field_path;
                    if matches!(entry.value, xgc_world::Value::List(_)) {
                        ui.colored_label(GOLD, "Replace entire list");
                    }
                    ui.add(egui::Label::new(graph_label(path)).selectable(true).wrap())
                        .on_hover_text(path);
                });
            }
        }
        if let (Some(first), Some(last)) = (plan.added_source(), plan.last_added_source()) {
            ui.horizontal_wrapped(|ui| {
                if plan.writes_manifest() {
                    ui.strong("project.xgc");
                }
                let ids = if first == last {
                    format!("#{first}")
                } else {
                    format!("#{first} to #{last}")
                };
                ui.colored_label(GOLD, format!("Reserve source IDs  {ids}"));
            });
            ui.label("Undo removes new links from the draft. Assigned IDs stay reserved.");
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
        if !plan.removed_sources().is_empty() {
            ui.label("Saved entities stay. Invalid links also leave the draft and undo history.");
        }
        ui.separator();
        if plan.changes().is_empty() {
            ui.label("No changes to apply. Root placement stays in the scene.");
        }
        for (group, title) in ["Added", "Removed", "Changed values"].iter().enumerate() {
            let rows = || {
                plan.changes()
                    .iter()
                    .filter(|change| change_group(change) == group)
            };
            let count = rows().count();
            if count == 0 {
                continue;
            }
            ui.horizontal(|ui| {
                ui.strong(*title);
                ui.colored_label(MUTED, format!("{count}  ·  By source ID"));
            });
            for (i, change) in rows().enumerate() {
                ui.push_id((title, i), |ui| show_change(ui, change));
            }
        }
    }

    fn ignored(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong("Ignored");
            ui.colored_label(MUTED, format!("Instance #{}", self.root));
        });
        ui.label("Root placement stays in this scene.");
        if let Some(t) = &self.placement {
            let vector = |v: &[f32]| {
                format!(
                    "[{}]",
                    v.iter().map(f32::to_string).collect::<Vec<_>>().join(", ")
                )
            };
            for (label, value) in [
                ("Root position", vector(&t.position)),
                ("Rotation", vector(&t.rotation)),
                ("Scale", vector(&t.scale)),
                (
                    "Parent",
                    self.parent
                        .map_or("Scene root".into(), |id| format!("#{id}")),
                ),
            ] {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(MUTED, label);
                    ui.label(value);
                });
            }
        }
        ui.colored_label(
            MUTED,
            "World transforms are derived. Instance links stay outside the asset.",
        );
    }

    fn shared(&self, ui: &mut Ui) {
        let plan = &self.plan;
        ui.horizontal(|ui| {
            ui.strong("Shared instances");
            ui.colored_label(BLUE, plan.shared_instances().len().to_string());
        });
        if !plan.registered_scenes() {
            ui.colored_label(GOLD, "Standalone scene only");
        }
        ui.label("Existing values stay until Revert. New instances use the updated source.");
        for row in plan.shared_instances() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&row.scene);
                ui.colored_label(BLUE, format!("#{}", row.id));
                ui.colored_label(
                    MUTED,
                    match (row.saved, row.draft) {
                        (true, true) => "Saved + draft",
                        (_, true) => "Draft",
                        _ => "Saved",
                    },
                );
                if let Some(path) = &row.variant {
                    ui.label(format!("via {path}"));
                }
            });
        }
        let mut assets = plan.dependent_assets().peekable();
        if assets.peek().is_some() {
            ui.separator();
            ui.strong("Dependent variants");
            for path in assets {
                ui.label(display_path(path).replace('\\', "/"));
            }
        }
    }
}

fn change_group(change: &PrefabChange) -> usize {
    match change {
        PrefabChange::Member { added, .. } | PrefabChange::Component { added, .. } => {
            usize::from(!added)
        }
        PrefabChange::Field { .. } => 2,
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
            });
            ui.columns(2, |cols| {
                for (ui, (label, value, color)) in cols
                    .iter_mut()
                    .zip([("Before", before, AXES[0]), ("After", after, GREEN)])
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(MUTED, label);
                        ui.add(
                            egui::Label::new(RichText::new(describe(value)).color(color))
                                .wrap()
                                .selectable(true),
                        );
                    });
                }
            });
        }
    }
}
