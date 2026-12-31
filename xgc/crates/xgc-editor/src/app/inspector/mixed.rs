//! 多选仅展示共有组件。逐字段从当前世界读取，各坐标轴只写本次被修改的分量。
use super::{
    egui, field_label, particles, physics, value_editor, values, EditorApp, FieldSchema, Value,
};
use crate::{app::theme::*, EditorState, FieldRow};
use xgc_reflect::Component;
use xgc_world::{
    AudioGain, Command, ComponentId, GlobalTransform, Material, Name, Parent, ParticleEmitter,
    PhysicsBody, PrefabInstance, Transform, UiInteraction, UiLayout,
};

pub(super) mod graph;
mod prefab;
pub(in crate::app) use prefab::PrefabComparison;
mod resources;
mod selection;

pub(super) fn replaceable(component: u32, schema: &FieldSchema) -> bool {
    if schema.read_only
        || schema.asset.is_some()
        || [
            GlobalTransform::ID,
            Parent::ID,
            PrefabInstance::ID,
            UiLayout::ID,
            UiInteraction::ID,
            AudioGain::ID,
            PhysicsBody::ID,
            Material::ID,
            ParticleEmitter::ID,
        ]
        .contains(&ComponentId(component))
    {
        return false;
    }
    match schema.default {
        Value::Bool(_)
        | Value::I64(_)
        | Value::F64(_)
        | Value::Vec2(_)
        | Value::Vec3(_)
        | Value::Vec4(_)
        | Value::Quat(_) => true,
        // 字符串还可能代表资产、脚本、形状或枚举。只给明确是普通文本的字段开放批量输入。
        Value::String(_) => component == Name::ID.0,
        _ => false,
    }
}

// 字符串选项与按形状生效的参数必须走刚体控件和逐项校验。
fn group_writable(component: u32, schema: &FieldSchema) -> bool {
    if component == PhysicsBody::ID.0 {
        !schema.read_only
            && schema.asset.is_none()
            && physics::label(component, &schema.name).is_some()
    } else if component == ParticleEmitter::ID.0 {
        !schema.read_only && schema.asset.is_none() && particles::independent(&schema.name)
    } else {
        replaceable(component, schema)
    }
}

fn checked_value(
    world: &xgc_world::World,
    id: xgc_base::EntityId,
    component: ComponentId,
    schema: &FieldSchema,
    value: Value,
) -> Result<Value, String> {
    if !schema.fits(&value) {
        return Err(format!("Invalid value for #{id}"));
    }
    let value = if component == PhysicsBody::ID {
        let body = world
            .key(id)
            .and_then(|key| world.get::<PhysicsBody>(key))
            .ok_or_else(|| format!("Missing rigid body on #{id}"))?;
        physics::checked_value(body, &schema.name, &value)
            .map_err(|reason| format!("#{id}: {reason}"))?
    } else if component == ParticleEmitter::ID {
        particles::checked_value(&schema.name, &value)
            .map_err(|reason| format!("#{id}: {reason}"))?
    } else {
        value
    };

    Ok(value)
}

enum Change {
    Replace(Value),
    Adjust(Value),
    Rgb([f64; 3]),
}

fn changed_axes<const N: usize>(old: &[f64; N], new: &[f64; N], base: &[f64; N]) -> [f64; N] {
    std::array::from_fn(|i| if old[i] != new[i] { new[i] } else { base[i] })
}

impl Change {
    fn apply(&self, anchor: &Value, current: &Value) -> Value {
        use Value::*;
        match self {
            Self::Replace(value) => value.clone(),
            // 拾色器一次选定完整 RGB，即使其中某通道恰好等于第一个对象也要应用。透明度独立。
            Self::Rgb([r, g, b]) => match current {
                Vec4([_, _, _, a]) => Vec4([*r, *g, *b, *a]),
                _ => current.clone(),
            },
            Self::Adjust(value) => match (anchor, value, current) {
                (Vec2(a), Vec2(b), Vec2(c)) => Vec2(changed_axes(a, b, c)),
                (Vec3(a), Vec3(b), Vec3(c)) => Vec3(changed_axes(a, b, c)),
                (Vec4(a), Vec4(b), Vec4(c)) => Vec4(changed_axes(a, b, c)),
                (Quat(a), Quat(b), Quat(c)) => Quat(changed_axes(a, b, c)),
                _ => value.clone(),
            },
        }
    }
}

struct Edit {
    component: u32,
    field: FieldRow,
    change: Change,
}

impl Edit {
    fn commit(self, ui: &egui::Ui, app: &mut EditorApp<'_>) -> Result<String, String> {
        let state = &mut app.state;
        let ids = state.group();
        if ids.is_empty()
            || state.inspector_pin().is_some()
            || app.windows.graph_owner(self.component, ids).is_some()
            || !group_writable(self.component, &self.field.schema)
        {
            return Err("Select the objects again".into());
        }
        let world = state.world();
        let component = ComponentId(self.component);
        let schema = &self.field.schema;
        let mut edits = Vec::new();
        for &id in ids {
            let old = world
                .get_field(id, component, &schema.name)
                .ok_or_else(|| format!("Missing field on #{id}"))?;
            let value = self.change.apply(&self.field.value, &old);
            let value = checked_value(world, id, component, schema, value)?;
            if value != old {
                edits.push((id, value));
            }
        }
        if edits.is_empty() {
            return Ok("Values unchanged".into());
        }
        let count = edits.len();
        let commands = if component == Transform::ID {
            world.plan_local_transform_field(&schema.name, &edits)?
        } else {
            edits
                .into_iter()
                .map(|(entity, value)| Command::SetField {
                    entity,
                    component,
                    field: schema.name.clone(),
                    value,
                })
                .collect()
        };
        if commands.is_empty() {
            return Ok("Values unchanged".into());
        }
        let plan = world.plan(commands);
        if !plan.is_valid() {
            return Err("Cannot edit the complete selection".into());
        }
        super::gesture::apply(ui, state, &plan)
            .map_err(|_| "Could not update all selected objects")?;
        if component == PhysicsBody::ID && physics::affects_shape(&schema.name) {
            app.show_collision = true;
        }
        Ok(format!(
            "{} changed on {count} of {} objects",
            schema.name,
            state.group().len()
        ))
    }
}

// 只缩短能无损往返的 f32 分量，保留插件真正的双精度值。
fn summary(schema: &FieldSchema, value: &Value) -> String {
    let axes: &[f64] = match value {
        Value::Vec2(v) => v,
        Value::Vec3(v) => v,
        Value::Vec4(v) | Value::Quat(v) => v,
        _ => return values::describe_field(schema, value),
    };
    let numbers = axes
        .iter()
        .map(|&v| {
            if f64::from(v as f32) == v {
                (v as f32).to_string()
            } else {
                v.to_string()
            }
        })
        .collect::<Vec<_>>();
    format!("[{}]", numbers.join(", "))
}

pub(super) fn header(
    ui: &mut egui::Ui,
    label: &str,
    path: &str,
    value: &str,
    mixed: bool,
    detail: impl FnOnce() -> String,
) -> bool {
    let open_id = ui.make_persistent_id("compare");
    let mut open = ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    let toggle = ui
        .horizontal(|ui| {
            let width = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
            let left = ui
                .add_sized(
                    [width, 23.],
                    egui::Button::new(label)
                        .frame(false)
                        .truncate()
                        .selected(open),
                )
                .on_hover_text(path);
            let color = if mixed { GOLD } else { INK };
            let right = ui
                .add_sized(
                    [width, 23.],
                    egui::Button::new(egui::RichText::new(value).color(color)).truncate(),
                )
                .on_hover_text(if mixed {
                    "Compare selected objects".into()
                } else {
                    detail()
                });
            left.clicked() || right.clicked()
        })
        .inner;
    if toggle {
        open = !open;
        ui.data_mut(|d| d.insert_temp(open_id, open));
    }
    open
}

pub(super) fn compare_rows(
    ui: &mut egui::Ui,
    ids: &[xgc_base::EntityId],
    can_copy: bool,
    mut draw: impl FnMut(&mut egui::Ui, usize),
) -> Option<usize> {
    let mut copy = None;
    let height = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical()
        .id_salt("object-values")
        .max_height(98.)
        .auto_shrink([false, true])
        .show_rows(ui, height, ids.len(), |ui, rows| {
            for i in rows {
                let id = ids[i];
                ui.horizontal(|ui| {
                    if can_copy {
                        if ui
                            .button(format!("Use #{id}"))
                            .on_hover_text("Apply this value to all selected objects")
                            .clicked()
                        {
                            copy = Some(i);
                        }
                    } else {
                        ui.colored_label(MUTED, format!("#{id}"));
                    }
                    draw(ui, i);
                });
            }
        });
    copy
}

fn group_field(
    ui: &mut egui::Ui,
    app: &EditorApp<'_>,
    picker: &mut Option<resources::Request>,
    review: &mut prefab::Panel,
    component: u32,
    field: &FieldRow,
) -> Option<Change> {
    let world = app.state.world();
    let ids = app.state.group();
    let schema = &field.schema;
    let binding = resources::binding(component, schema).zip(app.resources.as_ref());
    let path = &schema.name;
    let get = |id| world.get_field(id, ComponentId(component), path);
    let mixed = ids[1..]
        .iter()
        .any(|&id| get(id).as_ref() != Some(&field.value));
    let label = field_label(component, path)
        .or_else(|| resources::label(component, schema))
        .map(str::to_owned)
        .unwrap_or_else(|| {
            schema
                .unit
                .as_ref()
                .map_or_else(|| path.clone(), |unit| format!("{path} ({unit})"))
        });
    let value = if mixed {
        "Mixed".into()
    } else {
        binding
            .and_then(|(slot, _)| resources::summary(app, slot))
            .unwrap_or_else(|| summary(schema, &field.value))
    };
    if !header(ui, &label, path, &value, mixed, || {
        values::describe_field(schema, &field.value)
    }) {
        return None;
    }
    if let Some((slot, library)) = binding {
        if review.resource(ui, app, component, schema, slot) {
            return None;
        }
        if let Some(request) = resources::draw(ui, app, library, slot) {
            *picker = Some(request);
        }
        return None;
    }
    let physics = component == PhysicsBody::ID.0;
    let particle = component == ParticleEmitter::ID.0;
    let reason = |id| {
        let body = world.key(id).and_then(|key| world.get::<PhysicsBody>(key));
        match body {
            Some(body) => physics::inactive_reason(body, path),
            None => Some("Select objects with rigid bodies."),
        }
    };
    let blocked = if physics {
        ids.iter().find_map(|&id| reason(id).map(|why| (id, why)))
    } else {
        None
    };
    let writable = app.windows.graph_owner(component, ids).is_none()
        && blocked.is_none()
        && group_writable(component, schema);
    let mut change = None;
    egui::Frame::none()
        .fill(BAR)
        .inner_margin(6.)
        .rounding(3.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if review.show(ui, component, schema, writable) {
                return;
            }
            if writable {
                ui.horizontal(|ui| {
                    ui.colored_label(MUTED, format!("Edit from #{}", ids[0]));
                    if ui
                        .button("Reset Field")
                        .on_hover_text(format!(
                            "Default for all   {}",
                            values::describe_field(schema, &schema.default)
                        ))
                        .clicked()
                    {
                        change = Some(Change::Replace(schema.default.clone()));
                    }
                });
                ui.horizontal(|ui| {
                    let edited = if physics {
                        physics::draw(ui, schema, &field.value, true)
                    } else if particle {
                        particles::draw(ui, schema, &field.value, true)
                    } else {
                        value_editor(ui, &field.value, schema)
                    };
                    if let Some(edited) = edited {
                        change = Some(match (&field.value, edited) {
                            (Value::Vec4(old), Value::Vec4(v))
                                if particle && old[..3] != v[..3] =>
                            {
                                Change::Rgb([v[0], v[1], v[2]])
                            }
                            (_, v) => Change::Adjust(v),
                        });
                    }
                });
            } else if let Some((id, why)) = blocked {
                ui.colored_label(GOLD, format!("Inactive on #{id}"));
                ui.colored_label(MUTED, why);
            } else {
                ui.colored_label(MUTED, "Compare only");
                if particle && path == "config" {
                    ui.colored_label(MUTED, "Select one emitter to edit the raw text.");
                }
            }
            if let Some(i) = compare_rows(ui, ids, mixed && writable, |ui, i| {
                let id = ids[i];
                let current = get(id);
                let raw = current.as_ref().map(|v| values::describe_field(schema, v));
                let display = current
                    .as_ref()
                    .map_or_else(|| "Unavailable".into(), |v| summary(schema, v));
                if blocked.is_some() && reason(id).is_some() {
                    ui.colored_label(GOLD, "Inactive");
                }
                ui.add(egui::Label::new(&display).truncate())
                    .on_hover_text(raw.unwrap_or(display));
            }) {
                change = get(ids[i]).map(Change::Replace);
            }
        });
    change
}

impl EditorApp<'_> {
    pub(super) fn group_inspector(&mut self, ui: &mut egui::Ui) -> bool {
        if self.state.group().is_empty() {
            return false;
        }
        if self.state.project_root().is_some() {
            self.ensure_resources();
        }
        let mut review = prefab::Panel::new(self);
        let ids = self.state.group();
        let mut picker = None;
        let mut clear = false;
        let area = heading_with(ui, Icon::Details, self.windows.inspector_title(), |ui| {
            clear = ui
                .button("Clear")
                .on_hover_text("Clear selection")
                .clicked();
        });
        heading_count(ui, area, format!("{} selected", ids.len()));
        let mut choose = None;
        egui::ScrollArea::vertical()
            .id_salt("selected-objects")
            .max_height(78.)
            .auto_shrink([false, true])
            .show_rows(ui, ui.spacing().interact_size.y, ids.len(), |ui, rows| {
                for &id in &ids[rows] {
                    if let Some(key) = self.state.world().key(id) {
                        let row = self.state.entity_row(id, key);
                        let label = format!("#{id}  {}", row.name);
                        if ui
                            .add(egui::Button::new(&label).truncate())
                            .on_hover_text(label)
                            .clicked()
                        {
                            choose = Some(id);
                        }
                    }
                }
            });
        let mut action = None;
        let mut resume = None;
        let mut graph_edit = None;
        let mut config = None;
        let state = &self.state;
        let world = state.world();
        let scope = ui.make_persistent_id(("shared-fields", state.path(), ids));
        if ids.iter().all(|id| {
            world
                .key(*id)
                .and_then(|k| world.get::<Material>(k))
                .is_some()
        }) && ui
            .button("Edit Materials")
            .on_hover_text("Compare material changes for the whole selection")
            .clicked()
        {
            self.open_tab(crate::app::windows::Tab::MaterialPlan);
            return true;
        }
        let transform = selection::controls(ui, scope);
        ui.push_id(scope, |ui| {
            let mut query = ui
                .data_mut(|data| data.remove_temp::<String>(scope))
                .unwrap_or_default();
            let changed = search(ui, &mut query, "Search common properties").changed();
            let q = query.trim().to_lowercase();
            ui.data_mut(|data| data.insert_temp(scope, query));
            let mut area = egui::ScrollArea::vertical()
                .id_salt("common-components")
                .auto_shrink([false, true]);
            if changed {
                area = area.vertical_scroll_offset(0.);
            }
            area.show(ui, |ui| {
                let mut any = false;
                for mut row in state.inspector_for(ids[0]) {
                    if !ids[1..].iter().all(|&id| {
                        world
                            .key(id)
                            .is_some_and(|k| world.has_component(k, ComponentId(row.id)))
                    }) {
                        continue;
                    }
                    if row.id == PhysicsBody::ID.0 {
                        physics::configure(&mut row);
                    } else if row.id == ParticleEmitter::ID.0 {
                        particles::prepare(&mut row);
                    }
                    let all = row.name.to_lowercase().contains(&q);
                    let settings =
                        row.id == ParticleEmitter::ID.0 && (all || particles::matches(&q));
                    let nested = graph::rows(self, &row, if all { "" } else { &q });
                    if row.id == xgc_world::Animator::ID.0 && !nested.is_empty() {
                        row.fields.retain(|f| f.schema.name != "events");
                    }
                    if !all {
                        row.fields.retain(|f| {
                            f.schema.name.to_lowercase().contains(&q)
                                || field_label(row.id, &f.schema.name)
                                    .or_else(|| resources::label(row.id, &f.schema))
                                    .is_some_and(|s| s.to_lowercase().contains(&q))
                        });
                    }
                    if row.fields.is_empty() && !settings && nested.is_empty() {
                        continue;
                    }
                    any = true;
                    egui::CollapsingHeader::new(&row.name)
                        .default_open(true)
                        .id_salt((row.id, q.is_empty()))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let owner = self.windows.graph_owner(row.id, ids);
                            if let Some(id) = owner {
                                if graph::resume(ui, id) {
                                    resume = Some(crate::app::windows::Tab::Animator);
                                }
                            }
                            let event_draft = self.windows.event_owner(row.id, ids);
                            if event_draft {
                                ui.horizontal_wrapped(|ui| {
                                    ui.colored_label(GOLD, "Event list locked by draft");
                                    if ui.button("Resume Event").clicked() {
                                        resume = Some(crate::app::windows::Tab::Animation);
                                    }
                                });
                            }
                            for field in row.fields {
                                let edit = ui
                                    .push_id(&field.schema.name, |ui| {
                                        group_field(
                                            ui,
                                            self,
                                            &mut picker,
                                            &mut review,
                                            row.id,
                                            &field,
                                        )
                                    })
                                    .inner;
                                if let Some(change) = edit {
                                    action = Some(Edit {
                                        component: row.id,
                                        field,
                                        change,
                                    });
                                }
                            }
                            if let Some(edit) = graph::draw(
                                ui,
                                ids,
                                nested,
                                owner.is_none() && !event_draft && !state.is_playing(),
                                !all,
                                &mut review,
                            ) {
                                graph_edit = Some(edit);
                            }
                            if settings {
                                config =
                                    particles::group::draw(ui, self, if all { "" } else { &q });
                            }
                        });
                }
                if !any {
                    ui.colored_label(MUTED, "No matching common properties");
                }
            });
        });
        if review.finish(ui, self) {
            return true;
        }
        if let Some(id) = choose {
            self.reveal_object(id);
        } else if clear {
            self.state.select(None);
        } else if let Some(op) = transform {
            self.status = Some(selection::apply(&mut self.state, op).unwrap_or_else(|e| e));
            ui.ctx().request_repaint();
        } else if let Some((slot, path)) = picker {
            self.pick_group_resource(slot, path);
            ui.ctx().request_repaint();
        } else if let Some(tab) = resume {
            self.open_tab(tab);
        } else if let Some(request) = graph_edit {
            request.apply(ui, self);
            ui.ctx().request_repaint();
        } else if let Some(edit) = config {
            match edit {
                particles::group::Request::Set(edit) => {
                    self.status = Some(edit.commit(ui, self).unwrap_or_else(|e| e))
                }
                particles::group::Request::Inspect(id) => {
                    self.reveal_object(id);
                    self.field_query = "config".into();
                    self.reveal_component = Some((id, ParticleEmitter::NAME.into()));
                }
            }
            ui.ctx().request_repaint();
        } else if let Some(edit) = action {
            self.status = Some(edit.commit(ui, self).unwrap_or_else(|e| e));
            ui.ctx().request_repaint();
        }
        true
    }
}
