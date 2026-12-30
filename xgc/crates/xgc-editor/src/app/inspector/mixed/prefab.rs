//! 按对象预览预制体字段。当前值相同也可能来自不同资产或不同成员。
use super::{checked_value, egui, summary, EditorApp, FieldSchema, Value};
use crate::{app::theme::*, prefab_ops::MemberSource};
use std::{collections::BTreeMap, path::PathBuf};
use xgc_base::EntityId;
use xgc_world::{
    Command, Component, ComponentId, Material, Name, ParticleEmitter, PhysicsBody, Plan, Transform,
};

struct Preview {
    sources: Vec<MemberSource>,
    changes: BTreeMap<EntityId, Value>,
    plan: Plan,
}

pub(in crate::app) struct PrefabComparison {
    scene: Option<PathBuf>,
    ids: Vec<EntityId>,
    revision: u64,
    component: u32,
    schema: FieldSchema,
    snapshot: Result<Preview, String>,
}

impl PrefabComparison {
    fn current(&self, app: &EditorApp<'_>) -> bool {
        self.scene.as_deref() == app.state.path()
            && self.ids == app.state.group()
            && self.revision == app.state.world().revision()
            && app.state.inspector_pin().is_none()
    }

    fn read(app: &EditorApp<'_>, component: u32, schema: &FieldSchema) -> Result<Preview, String> {
        let ids = app.state.group();
        if component == Name::ID.0 && app.pending_name() {
            return Err("Apply or cancel the name draft first".into());
        }
        if component == ParticleEmitter::ID.0
            && app
                .windows
                .particle_draft
                .as_ref()
                .is_some_and(|d| ids.contains(&d.entity))
        {
            return Err("Finish the emitter draft first".into());
        }
        if app.windows.graph_owner(component, ids).is_some() {
            return Err("Finish the graph draft first".into());
        }
        let (sources, plan) = app.state.group_prefab_field_plan(component, &schema.name)?;
        let mut changes = BTreeMap::new();
        for cmd in &plan.commands {
            let Command::SetField {
                entity,
                component: target,
                field,
                value,
            } = cmd
            else {
                return Err("Unexpected structural change".into());
            };
            if target.0 == component && *field == schema.name {
                let checked =
                    checked_value(app.state.world(), *entity, *target, schema, value.clone())?;
                if checked != *value {
                    return Err(format!("Invalid source value for #{entity}"));
                }
                changes.insert(*entity, value.clone());
            }
        }
        Ok(Preview {
            sources,
            changes,
            plan,
        })
    }

    fn commit(&self, app: &mut EditorApp<'_>) -> Result<String, String> {
        let old = self
            .snapshot
            .as_ref()
            .map_err(|_| "Refresh sources first")?;
        if !self.current(app) || old.changes.is_empty() {
            return Err("Selection changed. Compare again.".into());
        }
        let fresh = Self::read(app, self.component, &self.schema)?;
        if old.sources != fresh.sources
            || old.plan.commands != fresh.plan.commands
            || old.plan.base_revision != fresh.plan.base_revision
        {
            return Err("Source or instance changed. Refresh and review again.".into());
        }
        app.state
            .apply_edit_plan(&fresh.plan)
            .map_err(|_| "Cannot restore the entire selection. Check component conflicts.")?;
        if self.component == PhysicsBody::ID.0 && super::physics::affects_shape(&self.schema.name) {
            app.show_collision = true;
        }
        Ok(format!(
            "Reverted {} on {} of {} objects",
            self.schema.name,
            fresh.changes.len(),
            self.ids.len()
        ))
    }

    fn draw(&self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back").clicked() {
                action = Some(Action::Close);
            }
            if ui.button("Refresh Sources").clicked() {
                action = Some(Action::Refresh);
            }
        });
        match &self.snapshot {
            Err(reason) => {
                ui.colored_label(GOLD, reason);
            }
            Ok(preview) => {
                let count = preview.changes.len();
                if count == 0 {
                    ui.colored_label(GREEN, "Matches sources");
                } else {
                    ui.colored_label(GOLD, format!("{count} of {} differ", self.ids.len()));
                }
                if self.component == Transform::ID.0
                    && self.schema.name == "position"
                    && preview
                        .sources
                        .iter()
                        .zip(&self.ids)
                        .any(|(s, id)| s.root && preview.changes.contains_key(id))
                {
                    ui.colored_label(GOLD, "Includes root placement");
                }
                if self.component == Material::ID.0
                    && matches!(self.schema.name.as_str(), "roughness" | "metallic")
                {
                    ui.colored_label(MUTED, "Stored values only. Keeps override flags.");
                }
                ui.columns(2, |columns| {
                    for (col, name) in columns.iter_mut().zip(["Instance", "Source"]) {
                        col.vertical_centered(|ui| {
                            ui.colored_label(MUTED, name);
                        });
                    }
                });
                let row_height = ui.spacing().interact_size.y * 2. + ui.spacing().item_spacing.y;
                egui::ScrollArea::vertical()
                    .id_salt("source-rows")
                    .max_height(168.)
                    .auto_shrink([false, true])
                    .show_rows(ui, row_height, self.ids.len(), |ui, rows| {
                        for i in rows {
                            let s = &preview.sources[i];
                            let id = self.ids[i];
                            let next = preview.changes.get(&id);
                            let color = if next.is_some() { GOLD } else { MUTED };
                            let filename = s.path.file_name().unwrap_or_default().to_string_lossy();
                            let directory = s
                                .path
                                .parent()
                                .and_then(|p| p.file_name())
                                .unwrap_or_default()
                                .to_string_lossy();
                            let identity = format!(
                                "#{id} → #{member}   {directory}/{filename}",
                                member = s.member
                            );
                            ui.add_sized(
                                [ui.available_width(), ui.spacing().interact_size.y],
                                egui::Label::new(egui::RichText::new(identity).color(color))
                                    .halign(egui::Align::Min)
                                    .truncate(),
                            )
                            .on_hover_text(format!(
                                "{}\n{}\nSource member #{}",
                                s.path.display(),
                                s.source,
                                s.member
                            ));
                            ui.horizontal(|ui| {
                                let width = ((ui.available_width()
                                    - 2. * ui.spacing().item_spacing.x
                                    - 20.)
                                    * 0.5)
                                    .max(1.);
                                let cell = |ui: &mut egui::Ui, v: &Value, color: egui::Color32| {
                                    ui.add_sized(
                                        [width, ui.spacing().interact_size.y],
                                        egui::Label::new(
                                            egui::RichText::new(summary(&self.schema, v))
                                                .color(color),
                                        )
                                        .halign(egui::Align::Min)
                                        .truncate(),
                                    )
                                    .on_hover_text(describe(v));
                                };
                                cell(ui, &s.current, MUTED);
                                ui.colored_label(color, if next.is_some() { "→" } else { "=" });
                                cell(ui, next.unwrap_or(&s.current), INK);
                            });
                        }
                    });
                if count > 0
                    && ui
                        .button("Revert Field")
                        .on_hover_text("Restore each object from its own source in one undo step")
                        .clicked()
                {
                    action = Some(Action::Apply);
                }
            }
        }
        action
    }
}

enum Action {
    Open(u32, Box<FieldSchema>),
    Close,
    Refresh,
    Apply,
}

pub(super) struct Panel {
    review: Option<PrefabComparison>,
    visible: bool,
    action: Option<Action>,
    linked: bool,
}

impl Panel {
    pub(super) fn new(app: &mut EditorApp<'_>) -> Self {
        let review = app.prefab_comparison.take().filter(|p| p.current(app));
        let linked = app
            .state
            .group()
            .iter()
            .any(|&id| app.state.can_revert_at(id));
        Self {
            review,
            linked,
            visible: false,
            action: None,
        }
    }
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        component: u32,
        schema: &FieldSchema,
        writable: bool,
    ) -> bool {
        let material = ComponentId(component) == Material::ID
            && matches!(
                schema.name.as_str(),
                "base_color"
                    | "metallic"
                    | "roughness"
                    | "metallic_override"
                    | "roughness_override"
            );
        if !self.linked || schema.read_only || (!writable && !material) {
            return false;
        }
        if let Some(review) = &self.review {
            if review.component == component && review.schema.name == schema.name {
                self.visible = true;
                if let Some(action) = review.draw(ui) {
                    self.action = Some(action);
                }
                return true;
            }
        }
        if ui
            .button("Compare Prefabs")
            .on_hover_text("Review each instance against its own source")
            .clicked()
        {
            self.action = Some(Action::Open(component, Box::new(schema.clone())));
        }
        false
    }
    pub(super) fn finish(self, ui: &egui::Ui, app: &mut EditorApp<'_>) -> bool {
        let Some(action) = self.action else {
            app.prefab_comparison = self.review.filter(|_| self.visible);
            return false;
        };
        ui.ctx().request_repaint();
        match action {
            Action::Close => (),
            Action::Open(component, schema) => {
                app.tree.refresh_sources();
                app.prefab_comparison = Some(PrefabComparison {
                    scene: app.state.path().map(ToOwned::to_owned),
                    ids: app.state.group().to_vec(),
                    revision: app.state.world().revision(),
                    component,
                    snapshot: PrefabComparison::read(app, component, &schema),
                    schema: *schema,
                });
            }
            Action::Refresh | Action::Apply => {
                if let Some(mut review) = self.review {
                    app.tree.refresh_sources();
                    if matches!(action, Action::Refresh) {
                        review.snapshot =
                            PrefabComparison::read(app, review.component, &review.schema);
                        app.prefab_comparison = Some(review);
                    } else {
                        match review.commit(app) {
                            Err(reason) => {
                                review.snapshot = Err(reason);
                                app.prefab_comparison = Some(review);
                            }
                            Ok(status) => app.status = Some(status),
                        }
                    }
                }
            }
        }
        true
    }
}
