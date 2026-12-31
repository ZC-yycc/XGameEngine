//! 按对象预览预制体字段。当前值相同也可能来自不同资产或不同成员。
use super::super::details;
use super::{checked_value, egui, summary, EditorApp, FieldSchema, Value};
use crate::{app::theme::*, prefab_ops::FieldReview, resource_ops::Binding};
use std::{collections::BTreeMap, path::PathBuf};
use xgc_base::EntityId;
use xgc_world::{
    Command, Component, ComponentId, Material, Name, ParticleEmitter, PhysicsBody, Transform,
};

struct Preview {
    field: FieldReview,
    changes: BTreeMap<EntityId, Value>,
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
        if app.state.inspector_pin().is_some() {
            return Err("Select prefab instances again".into());
        }
        let review = details::read_prefab(app, ids, component, &schema.name)?;
        let by_id = ids
            .iter()
            .copied()
            .zip(&review.sources)
            .collect::<BTreeMap<_, _>>();
        let mut changes = BTreeMap::new();
        for cmd in &review.plan.commands {
            let Command::SetField {
                entity,
                component: target,
                field,
                value,
            } = cmd
            else {
                return Err("Unexpected structural change".into());
            };
            if target.0 == component && by_id.get(entity).is_some_and(|s| s.field.local == *field) {
                let checked =
                    checked_value(app.state.world(), *entity, *target, schema, value.clone())?;
                if checked != *value {
                    return Err(format!("Invalid source value for #{entity}"));
                }
                changes.insert(*entity, value.clone());
            }
        }
        Ok(Preview {
            field: review,
            changes,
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
        if !old.field.matches(&fresh.field) {
            return Err("Source or instance changed. Refresh and review again.".into());
        }
        app.state
            .apply_edit_plan(&fresh.field.plan)
            .map_err(|_| "Cannot restore the entire selection. Check component conflicts.")?;
        details::applied(app, &fresh.field);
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
                        .field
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
                details::consequences(ui, &preview.field);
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
                            let s = &preview.field.sources[i];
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
                                "{}\n{}\nInstance #{id}    {}\nSource #{}    {}{}",
                                s.path.display(),
                                s.source,
                                s.field.local,
                                s.member,
                                s.field.source,
                                s.field
                                    .source_event
                                    .as_ref()
                                    .map(|e| format!(
                                        "\nSource event    {}    {} s",
                                        e.name, e.time
                                    ))
                                    .unwrap_or_default()
                            ));
                            ui.horizontal(|ui| {
                                let width = ((ui.available_width()
                                    - 2. * ui.spacing().item_spacing.x
                                    - 20.)
                                    * 0.5)
                                    .max(1.);
                                let cell = |ui: &mut egui::Ui, v: &Value, color: egui::Color32| {
                                    let (label, tip) = details::resource_label(&preview.field, v)
                                        .unwrap_or_else(|| (summary(&self.schema, v), describe(v)));
                                    ui.add_sized(
                                        [width, ui.spacing().interact_size.y],
                                        egui::Label::new(egui::RichText::new(label).color(color))
                                            .halign(egui::Align::Min)
                                            .truncate(),
                                    )
                                    .on_hover_text(tip);
                                };
                                cell(ui, &s.field.current, MUTED);
                                ui.colored_label(color, if next.is_some() { "→" } else { "=" });
                                cell(ui, next.unwrap_or(&s.field.current), INK);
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
    pub(super) fn resource(
        &mut self,
        ui: &mut egui::Ui,
        app: &EditorApp<'_>,
        component: u32,
        schema: &FieldSchema,
        slot: Binding,
    ) -> bool {
        if !self.linked || app.state.is_playing() {
            return false;
        }
        if slot != Binding::Script(None) {
            return self.show(ui, component, schema, true);
        }
        if let Some(review) = &self.review {
            if review.component == component {
                self.visible = true;
                if let Some(action) = review.draw(ui) {
                    self.action = Some(action);
                }
                return true;
            }
        }
        let w = app.state.world();
        let count = app
            .state
            .group()
            .iter()
            .map(|&id| {
                w.key(id)
                    .and_then(|k| w.get::<xgc_world::Script>(k))
                    .map_or(0, |s| s.paths.len())
            })
            .min()
            .unwrap_or(0);
        ui.horizontal_wrapped(|ui| {
            for i in 0..count {
                if ui
                    .button(format!("Compare Script {}", i + 1))
                    .on_hover_text("Compare only this slot against each object's own source")
                    .clicked()
                {
                    if let Some(element) = schema.element.as_ref() {
                        let mut field = element.clone();
                        field.name = Binding::Script(Some(i)).field_path();
                        self.action = Some(Action::Open(component, field));
                    }
                }
            }
        });
        false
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
