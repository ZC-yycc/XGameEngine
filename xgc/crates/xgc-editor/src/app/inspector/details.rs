//! 字段详情只在作者展开时读取一次来源，确认时重新规划并核对，避免逐帧读盘和误还原。
use super::{
    egui, Binding, EditorApp, FieldControls, InspectorAction, BAR, BLUE, GOLD, INK, MUTED,
};
use crate::prefab_ops::FieldReview;
use crate::{app::theme::describe, EditorState};
use std::cell::Cell;
use xgc_base::EntityId;
use xgc_reflect::{FieldSchema, Value};
use xgc_world::Command;

pub(super) fn read_prefab(
    app: &EditorApp<'_>,
    ids: &[EntityId],
    component: u32,
    field: &str,
) -> Result<FieldReview, String> {
    if (field == "events" || field.starts_with("events["))
        && app.windows.event_owner(component, ids)
    {
        return Err("Finish the event draft first.".into());
    }
    if app.windows.graph_owner(component, ids).is_some() {
        return Err("Finish the graph draft first".into());
    }
    let review = app.state.prefab_field_plan(ids, component, field)?;
    if let Some(r) = &review.resources {
        if app.windows.pending_resource().is_some() {
            return Err("Finish the resource draft first.".into());
        }
        if r.slot == Binding::Clip && app.windows.animation_draft().is_some() {
            return Err("Finish the animation draft first.".into());
        }
    }
    Ok(review)
}

pub(super) fn applied(app: &mut EditorApp<'_>, review: &FieldReview) {
    if review.resources.is_some() {
        app.resources = None;
        app.material_snapshot = None;
    }
}

pub(super) fn resource_label(review: &FieldReview, v: &Value) -> Option<(String, String)> {
    let resource = review.resources.as_ref()?;
    let raw = v.as_string()?;
    if raw.is_empty() {
        return Some(("None".into(), "None".into()));
    }
    let Some(path) = resource.path(raw) else {
        return Some(("Missing".into(), raw.into()));
    };
    let label = path.strip_prefix("builtin://").unwrap_or_else(|| {
        let mut parts = path.rmatch_indices('/');
        parts.nth(1).map_or(path, |(i, _)| &path[i + 1..])
    });
    let detail = if raw == path {
        path.into()
    } else {
        format!("{path}\n{raw}")
    };
    Some((label.into(), detail))
}

pub(super) fn consequences(ui: &mut egui::Ui, review: &FieldReview) {
    if let Some(resources) = &review.resources {
        match resources.slot {
            Binding::Clip if !review.plan.is_empty() => {
                ui.colored_label(
                    GOLD,
                    "Resets time and duration. Bound clips use a neutral base pose.",
                );
            }
            Binding::Script(Some(n)) => {
                ui.colored_label(MUTED, format!("Script {} only. Keeps other slots.", n + 1));
            }
            _ => (),
        }
    }
}

pub(in crate::app) struct Details {
    pub entity: EntityId,
    pub component: u32,
    pub path: String,
    revision: u64,
    playing: bool,
    source: Option<Result<FieldReview, String>>,
}

impl Details {
    pub(super) fn is_stale(&self, state: &EditorState) -> bool {
        self.playing != state.is_playing()
            || (!self.playing && self.revision != state.world().revision())
    }
    pub(super) fn open(
        app: &EditorApp<'_>,
        entity: EntityId,
        component: u32,
        path: String,
        writable: bool,
    ) -> Self {
        let state = &app.state;
        let source = (writable && state.can_revert_at(entity))
            .then(|| read_prefab(app, &[entity], component, &path));
        Self {
            entity,
            component,
            path,
            revision: state.world().revision(),
            playing: state.is_playing(),
            source,
        }
    }

    pub(super) fn apply(self, app: &mut EditorApp<'_>) -> Result<String, String> {
        let old = self.source.ok_or("View the prefab source first")??;
        if app.state.inspected() != Some(self.entity) {
            return Err("Selection changed. Open the field again.".into());
        }
        let fresh = read_prefab(app, &[self.entity], self.component, &self.path)?;
        if !old.matches(&fresh) {
            return Err("Instance or prefab changed. Open the field again.".into());
        }
        if !fresh.plan.is_empty() {
            app.state.apply_edit_plan(&fresh.plan)?;
            applied(app, &fresh);
        }
        Ok(format!("Reverted {}", self.path))
    }
}

pub(super) struct Context<'a> {
    pub component: u32,
    pub name: &'a str,
    pub gain_status: Option<&'static str>,
    pub parent: Option<&'a str>,
    pub open: Option<&'a Details>,
    pub action: Cell<Option<InspectorAction>>,
}

impl Context<'_> {
    pub fn parent_link(&self, ui: &mut egui::Ui, leaf: &Value) {
        if let Some(label) = self.parent {
            if ui
                .add_sized(ui.available_size(), egui::Button::new(label).truncate())
                .on_hover_text(label)
                .clicked()
            {
                self.action.set(Some(InspectorAction::Parent));
            }
        } else {
            ui.colored_label(GOLD, format!("Parent unavailable  {}", describe(leaf)));
        }
    }

    pub fn showing(&self, path: &str) -> bool {
        self.open.is_some_and(|d| d.path == path)
    }

    pub fn toggle(&self, path: &str, writable: bool) {
        self.action.set(Some(if self.showing(path) {
            InspectorAction::CloseDetails
        } else {
            InspectorAction::Inspect {
                component: self.component,
                path: path.to_owned(),
                writable,
            }
        }));
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    controls: FieldControls<'_>,
    schema: &FieldSchema,
    path: &str,
    value: &Value,
    caption: Option<&str>,
) {
    let Some(ctx) = controls.context.filter(|c| c.showing(path)) else {
        return;
    };
    let full = format!("{}.{path}", ctx.name);
    let current = super::values::describe_field(schema, value);
    egui::Frame::none()
        .fill(BAR)
        .rounding(3.)
        .inner_margin(6.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(egui::RichText::new(&full).color(INK)).wrap());
            if !schema.doc.trim().is_empty() {
                ui.add(egui::Label::new(&schema.doc).wrap());
            }
            ui.horizontal(|ui| {
                ui.colored_label(MUTED, &schema.ty);
                if !controls.editable {
                    ui.colored_label(MUTED, "Read only");
                }
                if ui.small_button("Copy Path").clicked() {
                    ui.ctx().copy_text(full);
                }
                if ui.small_button("Copy Value").clicked() {
                    ui.ctx().copy_text(match value {
                        Value::String(raw) => raw.clone(),
                        _ => current.clone(),
                    });
                }
            });
            // 长值在面板内换行。复制仍取未经截断的原文。
            if let Some(status) = ctx.gain_status {
                ui.colored_label(MUTED, format!("{status}. Stored values below."));
            }
            if let Some(label) = caption {
                ui.colored_label(MUTED, label);
            }
            ui.add(egui::Label::new(&current).wrap());
            if controls.editable
                && path == schema.name
                && super::mixed::replaceable(ctx.component, schema)
            {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(value != &schema.default, egui::Button::new("Reset Field"))
                        .on_hover_text("Restore the component default")
                        .clicked()
                    {
                        ctx.action.set(Some(InspectorAction::Edit {
                            component: ctx.component,
                            field: super::FieldEdit {
                                path: path.to_owned(),
                                value: schema.default.clone(),
                            },
                        }));
                    }
                    let default = format!(
                        "Default   {}",
                        super::values::describe_field(schema, &schema.default)
                    );
                    ui.add(egui::Label::new(&default).truncate())
                        .on_hover_text(default);
                });
            }
            let Some(source) = ctx.open.and_then(|d| d.source.as_ref()) else {
                return;
            };
            ui.separator();
            match source {
                Err(message) => {
                    ui.add(egui::Label::new(egui::RichText::new(message).color(GOLD)).wrap());
                }
                Ok(review) => {
                    let file = &review.sources[0].path;
                    let plan = &review.plan;
                    let address = &review.sources[0].field;
                    if let Some(level) = &address.source_lod {
                        let distance = if level.max_distance > 0. {
                            format!("{} m", level.max_distance)
                        } else {
                            format!("Unlimited ({} m)", level.max_distance)
                        };
                        ui.add(
                            egui::Label::new(format!(
                                "Source LOD    {}    {distance}",
                                level.model
                            ))
                            .selectable(true)
                            .wrap(),
                        );
                    }
                    if let Some(event) = &address.source_event {
                        ui.add(
                            egui::Label::new(format!(
                                "Source event    {}    {} s",
                                event.name, event.time
                            ))
                            .wrap(),
                        );
                    }
                    if address.local != address.source {
                        ui.add(
                            egui::Label::new(format!("Source field    {}", address.source)).wrap(),
                        );
                    }
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    ui.horizontal(|ui| {
                        ui.colored_label(MUTED, "Prefab");
                        ui.add(egui::Label::new(name.as_ref()).truncate())
                            .on_hover_text(file.display().to_string());
                    });
                    // 变换计划还包含子树的派生写入，只展示当前字段的目标值。
                    let target = plan.commands.iter().find_map(|cmd| match cmd {
                        Command::SetField {
                            entity,
                            component,
                            field,
                            value,
                        } if component.0 == ctx.component
                            && field == path
                            && ctx.open.is_some_and(|d| d.entity == *entity) =>
                        {
                            Some(value)
                        }
                        _ => None,
                    });
                    if let Some(target) = target {
                        consequences(ui, review);
                        if let Some((label, tip)) = resource_label(review, target) {
                            ui.add(egui::Label::new(label).wrap()).on_hover_text(tip);
                        } else if address.source_lod.is_none() {
                            ui.add(
                                egui::Label::new(super::values::describe_field(schema, target))
                                    .wrap(),
                            );
                        }
                        if ui
                            .add_enabled(controls.editable, egui::Button::new("Revert Field"))
                            .clicked()
                        {
                            ctx.action.set(Some(InspectorAction::Revert));
                        }
                    } else if plan.is_empty() {
                        ui.colored_label(MUTED, "Matches source");
                    }
                }
            }
        });
}

pub(super) fn column_width(ui: &egui::Ui) -> f32 {
    let key = egui::Id::new("inspector-column-ratio");
    let ratio = ui.data(|data| data.get_temp::<f32>(key)).unwrap_or(0.43);
    let room = ui.available_width();
    (room * ratio).clamp(60., (room - 142.).max(60.))
}

pub(super) fn label(
    ui: &mut egui::Ui,
    label: &str,
    path: &str,
    schema: &FieldSchema,
    controls: FieldControls<'_>,
) {
    // 只在两列之间接收拖动，不与数值拖动、选择资源和展开详情争抢命中区。
    let key = egui::Id::new("inspector-column-ratio");
    let room = ui.available_width();
    let limit = (room - 142.).max(60.);
    let width = column_width(ui);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, ui.spacing().interact_size.y),
        egui::Sense::click(),
    );
    let gap = egui::Rect::from_min_max(
        rect.right_top(),
        egui::pos2(ui.next_widget_position().x, rect.bottom()),
    );
    let divider = ui
        .interact(
            gap,
            response.id.with("resize"),
            egui::Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag to resize columns. Double-click to reset.");
    if divider.dragged() || divider.hovered() {
        ui.painter()
            .vline(gap.center().x, gap.y_range(), egui::Stroke::new(1., MUTED));
    }
    if crate::app::clicks::twice(&divider, key) {
        ui.data_mut(|data| data.remove::<f32>(key));
    } else if divider.dragged() && room > 142. {
        let next = (width + divider.drag_delta().x).clamp(60., limit) / room;
        ui.data_mut(|data| data.insert_temp(key, next));
    }
    let active = controls.context.is_some_and(|ctx| ctx.showing(path));
    let color = if active {
        BLUE
    } else if response.hovered() || response.has_focus() {
        INK
    } else {
        MUTED
    };
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.into(),
        egui::TextStyle::Body.resolve(ui.style()),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let text = ui.painter().layout_job(job);
    ui.painter().galley(
        rect.left_center() - egui::vec2(0., text.size().y / 2.),
        text,
        color,
    );
    if response.clicked() {
        if let Some(ctx) = controls.context {
            ctx.toggle(path, controls.editable);
        }
    }
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{label}  {}\nClick for field details", schema.ty));
    super::field_menu(response, schema, path, controls);
}
