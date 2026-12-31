//! 跨对象对照和修改动画图与事件。按身份重新定位每个成员，列表增删留在单个对象上。
use super::{compare_rows, egui, header, value_editor, values, EditorApp, FieldSchema, Value};
use crate::{app::theme::*, ComponentRow};
use std::collections::{BTreeMap, BTreeSet};
use xgc_base::EntityId;
use xgc_reflect::{Component, FieldPath};
use xgc_world::{AnimationLayers, AnimationState, Animator, Command, ComponentId};

mod targets;
use targets::{collect, Key};

pub(in crate::app::inspector) fn resume(ui: &mut egui::Ui, id: EntityId) -> bool {
    ui.colored_label(GOLD, format!("Graph draft on #{id}"));
    ui.button("Resume Graph").clicked()
}

struct Cell {
    path: String,
    value: Value,
}

pub(super) struct Row {
    key: Key,
    component: u32,
    schema: Option<FieldSchema>,
    cells: Vec<Result<Cell, &'static str>>,
}

pub(super) fn rows(app: &EditorApp<'_>, row: &ComponentRow, query: &str) -> Vec<Row> {
    if ![Animator::ID.0, AnimationState::ID.0, AnimationLayers::ID.0].contains(&row.id) {
        return Vec::new();
    }
    let world = app.state.world();
    let mut keys = BTreeSet::new();
    let mut inputs: Vec<_> = app
        .state
        .group()
        .iter()
        .map(|&id| {
            let paths = collect(world, id, row.id).unwrap_or_default();
            keys.extend(paths.keys().cloned());
            (id, paths, BTreeMap::<String, Value>::new())
        })
        .collect();
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut rows = Vec::new();
    for key in keys {
        if !terms.is_empty() && !key.matches(&terms) {
            continue;
        }
        let mut schema = None;
        let cells = inputs
            .iter_mut()
            .map(|(id, paths, cache)| {
                let path = paths.get(&key).ok_or("Missing")?.as_ref().map_err(|e| *e)?;
                let field = FieldPath::parse(path).map_err(|_| "Invalid path")?;
                let root = row
                    .fields
                    .iter()
                    .find(|f| f.schema.name == field.root())
                    .ok_or("Missing field")?;
                let leaf = field
                    .writable_schema(&root.schema)
                    .map_err(|_| "Read only")?;
                if !cache.contains_key(field.root()) {
                    let raw = world
                        .get_field(*id, ComponentId(row.id), field.root())
                        .ok_or("Missing source")?;
                    cache.insert(field.root().into(), raw);
                }
                let value = field
                    .read(&cache[field.root()])
                    .map_err(|_| "Missing field")?
                    .clone();
                schema.get_or_insert_with(|| leaf.clone());
                Ok(Cell {
                    path: path.clone(),
                    value,
                })
            })
            .collect();
        if let Some(s) = &mut schema {
            // 这些语义约束比普通 float 描述严格，不能让运行层悄悄钳制输入。
            if let Some((lo, hi)) = xgc_world::animation_field_bounds(&s.name) {
                s.min = Some(lo);
                s.max = hi;
            }
            if row.id != Animator::ID.0 && matches!(s.default, Value::F64(_)) {
                s.step = Some(0.01);
            }
        }
        rows.push(Row {
            key,
            component: row.id,
            schema,
            cells,
        });
    }
    rows
}

pub(super) enum Request {
    Write(Box<Edit>),
    Inspect(EntityId, Option<String>),
    InspectEvents(EntityId),
}

impl Request {
    pub(super) fn apply(self, ui: &egui::Ui, app: &mut EditorApp<'_>) {
        match self {
            Self::Write(edit) => app.status = Some(edit.commit(ui, app).unwrap_or_else(|e| e)),
            Self::InspectEvents(id) => {
                app.reveal_object(id);
                app.field_query = "events".into();
                app.reveal_component = Some((id, Animator::NAME.into()));
            }
            Self::Inspect(id, layer) => {
                if app.windows.graph_draft() {
                    app.status = Some(
                        "Finish the open graph draft before inspecting another object.".into(),
                    );
                } else {
                    app.reveal_object(id);
                    app.windows.select_graph(&app.state, layer.as_deref());
                }
                app.open_tab(crate::app::windows::Tab::Animator);
            }
        }
    }
}

pub(super) struct Edit {
    component: u32,
    key: Key,
    targets: Vec<(EntityId, Cell)>,
    value: Value,
    schema: FieldSchema,
}

impl Edit {
    fn commit(self, ui: &egui::Ui, app: &mut EditorApp<'_>) -> Result<String, String> {
        let ids = app.state.group();
        if ids.is_empty()
            || app.state.is_playing()
            || app.state.inspector_pin().is_some()
            || app.windows.graph_owner(self.component, ids).is_some()
            || app.windows.event_owner(self.component, ids)
            || !ids.iter().copied().eq(self.targets.iter().map(|t| t.0))
        {
            return Err("Check the selection and any open animation draft.".into());
        }
        let mut value = self.value;
        if let Value::F64(v) = &mut value {
            if !v.is_finite()
                || self.schema.min.is_some_and(|min| *v < min)
                || self.schema.max.is_some_and(|max| *v > max)
            {
                return Err(format!("Check {} before applying.", self.key.label));
            }
            *v = f64::from(*v as f32);
        }
        if value.as_string().is_some_and(|s| s.trim().is_empty()) {
            return Err("Enter an event name.".into());
        }
        if !self.schema.fits(&value) {
            return Err("Invalid animation value.".into());
        }
        let world = app.state.world();
        let component = ComponentId(self.component);
        let mut commands = Vec::new();
        for (entity, old) in self.targets {
            let fresh =
                collect(world, entity, self.component).and_then(|mut m| m.remove(&self.key));
            if !matches!(fresh, Some(Ok(path)) if path == old.path)
                || world.get_field(entity, component, &old.path).as_ref() != Some(&old.value)
            {
                return Err(format!(
                    "Animation changed on #{entity}. Check the field again."
                ));
            }
            if value != old.value {
                commands.push(Command::SetField {
                    entity,
                    component,
                    field: old.path,
                    value: value.clone(),
                });
            }
        }
        let count = commands.len();
        let total = ids.len();
        if count == 0 {
            return Ok("Values unchanged".into());
        }
        let plan = world.plan(commands);
        super::super::gesture::apply(ui, &mut app.state, &plan)
            .map_err(|_| "Cannot update the selection. Check the animation fields.")?;
        Ok(format!(
            "{} changed on {count} of {total} objects",
            self.key.label
        ))
    }
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    ids: &[EntityId],
    rows: Vec<Row>,
    editable: bool,
    search: bool,
    review: &mut super::prefab::Panel,
) -> Option<Request> {
    if rows.is_empty() {
        return None;
    }
    let events = rows[0].component == Animator::ID.0;
    let mut edit = None;
    let list = |ui: &mut egui::Ui| {
        let mut last = String::new();
        for row in rows {
            let title = row.key.title();
            if title != last {
                ui.add_space(3.);
                ui.strong(&title);
                last = title;
            }
            let key = egui::Id::new(&row.key);
            if let Some(action) = ui
                .push_id(key, |ui| row.show(ui, ids, editable, review))
                .inner
            {
                edit = Some(action);
            }
        }
    };
    if search {
        list(ui);
    } else {
        egui::CollapsingHeader::new(if events {
            "Animation events"
        } else {
            "Graph fields"
        })
        .id_salt("nested-graph")
        .show(ui, list);
    }
    edit
}

impl Row {
    fn show(
        self,
        ui: &mut egui::Ui,
        ids: &[EntityId],
        editable: bool,
        review: &mut super::prefab::Panel,
    ) -> Option<Request> {
        let blocked = self.cells.iter().position(Result::is_err);
        let writable = editable && blocked.is_none();
        let event = self.component == Animator::ID.0;
        let format = |cell: &Result<Cell, &'static str>| match (cell, &self.schema) {
            (Ok(c), Some(schema)) => values::describe_field(schema, &c.value),
            (Err(reason), _) => reason.to_string(),
            _ => "Unavailable".into(),
        };
        let first = self.cells[0].as_ref().ok();
        let mixed = blocked.is_none()
            && self
                .cells
                .iter()
                .skip(1)
                .any(|cell| cell.as_ref().ok().map(|c| &c.value) != first.map(|c| &c.value));
        let label = if let Some(i) = blocked {
            format!("Check #{}", ids[i])
        } else if mixed {
            "Mixed".into()
        } else {
            format(&self.cells[0])
        };
        let path = first.map_or(self.key.label, |c| &c.path);
        if !header(
            ui,
            self.key.label,
            path,
            &label,
            mixed || blocked.is_some(),
            || label.clone(),
        ) {
            return None;
        }
        let mut inspect = None;
        let mut change = None;
        egui::Frame::none()
            .fill(BAR)
            .inner_margin(6.)
            .rounding(3.)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(i) = blocked {
                    ui.colored_label(GOLD, format!("{} on #{}", format(&self.cells[i]), ids[i]));
                    if editable
                        && ui
                            .button(format!("Inspect #{}", ids[i]))
                            .on_hover_text(if event {
                                "Check the event list in Inspector"
                            } else {
                                "Check names and conditions in Animator"
                            })
                            .clicked()
                    {
                        inspect = Some(if event {
                            Request::InspectEvents(ids[i])
                        } else {
                            Request::Inspect(ids[i], self.key.layer.clone())
                        });
                    }
                } else if writable {
                    let schema = self.schema.as_ref().unwrap();
                    // 展开状态使用本组首项的完整路径，避免多行同名 Speed 共用预览。
                    let mut target = schema.clone();
                    target.name = path.to_owned();
                    if review.show(ui, self.component, &target, true) {
                        return;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(MUTED, format!("Edit from #{}", ids[0]));
                        if ui
                            .button("Reset Field")
                            .on_hover_text(format!(
                                "Default for all   {}",
                                values::describe_field(schema, &schema.default)
                            ))
                            .clicked()
                        {
                            change = Some(schema.default.clone());
                        }
                    });
                    // 数字控件自动限幅会把一次越界输入改成整组极值。保留原输入，提交时按完整约束拒绝。
                    let mut input = schema.clone();
                    input.min = None;
                    input.max = None;
                    if let Some(next) = ui
                        .horizontal(|ui| value_editor(ui, &first.unwrap().value, &input))
                        .inner
                    {
                        change = Some(next);
                    }
                }
                if let Some(i) = compare_rows(ui, ids, mixed && writable, |ui, i| {
                    let response = ui.add(egui::Label::new(format(&self.cells[i])).truncate());
                    if let Ok(cell) = &self.cells[i] {
                        response.on_hover_text(&cell.path);
                    }
                }) {
                    change = Some(self.cells[i].as_ref().unwrap().value.clone());
                }
            });
        if inspect.is_some() {
            return inspect;
        }
        let value = change?;
        let targets = ids
            .iter()
            .copied()
            .zip(self.cells.into_iter().collect::<Result<Vec<_>, _>>().ok()?)
            .collect();
        Some(Request::Write(Box::new(Edit {
            component: self.component,
            key: self.key,
            targets,
            value,
            schema: self.schema?,
        })))
    }
}
