//! Inspector 只按反射 schema 绘制字段，遍历结束后才提交命令。

use crate::{resource_ops::Binding, ComponentRow};
use std::cell::Cell;
use xgc_world::{GlobalTransform, MeshRenderer, ParticleEmitter, PhysicsBody, UiElement, UiLayout};

use eframe::egui;
use xgc_reflect::{FieldSchema, Value};

use super::{
    resource_picker::{ResourceAction, ResourceField},
    theme::*,
    EditorApp,
};
use xgc_reflect::Component;

fn field_label(id: u32, path: &str) -> Option<&'static str> {
    if id == xgc_world::Camera::ID.0 {
        return match path {
            "fov_y_deg" => Some("Vertical FOV (°)"),
            "near" => Some("Near clip (m)"),
            "far" => Some("Far clip (m)"),
            "active" => Some("Active"),
            _ => None,
        };
    }
    audio::label(id, path)
        .or_else(|| physics::label(id, path))
        .or_else(|| particles::label(id, path))
        .or_else(|| super::hud::label(id, path))
}

mod actions;
mod animation;
mod audio;
mod compare;
mod containers;
mod details;
mod gesture;
mod help;
mod material;
mod methods;
mod mixed;
mod particles;
pub(super) use particles::Draft as ParticleDraft;
mod physics;
mod plugins;
mod scripts;
mod sections;
mod values;
pub(super) use compare::Comparison;
pub(super) use details::Details;
pub(super) use material::MaterialSnapshot;
pub(super) use plugins::PluginDetails;
use values::value_editor;

#[cfg(test)]
mod tests;

struct FieldEdit {
    path: String,
    value: Value,
}

enum InspectorAction {
    ClearTransformClip,
    Invoke {
        component: u32,
        method: String,
        args: Vec<Value>,
    },
    Resource(Binding, ResourceAction),
    Add(String),
    Remove {
        component: u32,
        name: String,
    },
    Edit {
        component: u32,
        field: FieldEdit,
    },
    Inspect {
        component: u32,
        path: String,
        writable: bool,
    },
    CloseDetails,
    Revert,
    Parent,
    Back,
}

#[derive(Clone, Copy)]
struct FieldControls<'a> {
    resource: Option<ResourceField<'a>>,
    editable: bool,
    context: Option<&'a details::Context<'a>>,
}

impl EditorApp<'_> {
    pub(super) fn inspector(&mut self, ui: &mut egui::Ui) {
        let locked = self.state.inspector_pin().is_some();
        if !locked && self.group_inspector(ui) {
            return;
        }
        if self.plugin_panel(ui) {
            return;
        }
        let mut components = self.state.inspector();
        // 机位与镜头脚本需要对照。只排序检查器快照，不改变组件和脚本的执行次序。
        let has_camera = components.iter().any(|c| c.id == xgc_world::Camera::ID.0);
        if has_camera {
            components.sort_by_key(|c| match c.id {
                id if id == xgc_world::Transform::ID.0 => 0,
                id if id == xgc_world::Camera::ID.0 => 1,
                id if id == xgc_world::Script::ID.0 => 2,
                _ => 3,
            });
        }
        let has_particles = components.iter().any(|c| c.id == ParticleEmitter::ID.0);
        if has_particles {
            components.sort_by_key(|c| c.id != ParticleEmitter::ID.0);
        }
        let has_ui = components.iter().any(|c| c.id == UiElement::ID.0);
        if has_ui {
            components.sort_by_key(|c| c.id != UiElement::ID.0);
        }
        let mut action = None;
        let parent = self.parent_label();
        let back = !locked && self.tree.back_available(&self.state);
        let inspected = self.state.inspected();
        let mut toggle = false;
        let count = heading_with(ui, Icon::Details, self.windows.inspector_title(), |ui| {
            ui.push_id(inspected, |ui| {
                if back && ui.button("Back").clicked() {
                    action = Some(InspectorAction::Back);
                }
                if let Some(name) = &parent {
                    if ui.button("Parent").on_hover_text(name).clicked() {
                        action = Some(InspectorAction::Parent);
                    }
                }
                if inspected.is_some() {
                    let label = if locked { "Unlock" } else { "Lock" };
                    toggle = ui
                        .add(egui::Button::new(label).selected(locked))
                        .on_hover_text(if locked {
                            "Follow selection"
                        } else {
                            "Keep inspecting this object when selection changes"
                        })
                        .clicked();
                }
            });
            if self.state.is_playing() {
                ui.colored_label(GOLD, "Runtime")
                    .on_hover_text("Read-only Play snapshot");
            }
        });
        if toggle {
            self.state.toggle_inspector_pin();
            ui.ctx().request_repaint();
        }
        if count.width() >= 20. {
            heading_count(ui, count, components.len().to_string());
        }
        let Some(entity) = inspected else {
            self.field_details = None;
            ui.add_space(40.);
            ui.vertical_centered(|ui| {
                icon(ui, Icon::Cube, MUTED);
                ui.colored_label(MUTED, "Select an object to inspect");
            });
            return;
        };
        if self.state.world().key(entity).is_none() {
            self.field_details = None;
            ui.colored_label(GOLD, format!("Missing object #{entity}"));
            ui.label("Unlock to follow selection.");
            return;
        }
        let editable = !self.state.is_playing();
        let selected = self.state.selected() == Some(entity);
        if self
            .field_details
            .as_ref()
            .is_some_and(|d| d.entity != entity || d.is_stale(&self.state))
        {
            self.field_details = None;
        }
        let identity = |ui: &mut egui::Ui, state: &crate::EditorState| {
            icon(ui, Icon::Cube, BLUE);
            ui.label(format!("Entity {}", entity.raw()));
            if let Some(key) = state.world().key(entity) {
                let name = state.entity_row(entity, key).name;
                let color = if locked { INK } else { MUTED };
                ui.add(egui::Label::new(egui::RichText::new(&name).color(color)).truncate())
                    .on_hover_text(name);
            }
        };
        let command = if editable {
            "Add Component"
        } else if self.comparison.is_some() {
            "Properties"
        } else {
            "Compare"
        };
        if locked {
            ui.horizontal(|ui| identity(ui, &self.state));
        }
        ui.horizontal(|ui| {
            if locked {
                if ui
                    .button("Select")
                    .on_hover_text("Show the locked object in Hierarchy")
                    .clicked()
                {
                    self.show_tree();
                    self.reveal_object(entity);
                }
            } else {
                let width =
                    (ui.available_width() - tool_width(ui, command) - ui.spacing().item_spacing.x)
                        .max(40.);
                ui.allocate_ui(egui::vec2(width, 22.), |ui| {
                    ui.set_width(width);
                    identity(ui, &self.state);
                });
            }
            if editable {
                if tool(ui, Icon::New, command, BLUE, false).clicked() {
                    self.request_component_picker(entity, &components);
                }
            } else if ui
                .add_enabled_ui(self.state.is_paused(), |ui| {
                    tool(ui, Icon::Details, command, BLUE, false)
                        .on_disabled_hover_text("Pause to compare against the edit draft")
                        .on_hover_text(if self.comparison.is_some() {
                            "Return to component properties"
                        } else {
                            "Compare Play values with the current edit draft"
                        })
                })
                .inner
                .clicked()
            {
                self.comparison = if self.comparison.is_some() {
                    None
                } else {
                    Some(Comparison::new(entity, &self.state))
                };
            }
        });
        if action.is_none() {
            if let Some(panel) = self
                .comparison
                .as_mut()
                .filter(|panel| panel.active(&self.state))
            {
                panel.show(ui, &self.state, &components);
                return;
            }
        }
        if selected {
            self.contact_panel(ui, entity);
        }
        let (query, fold_id, mut folds, reset_scroll) = ui
            .horizontal(|ui| {
                let width = (ui.available_width() - 104.).max(80.);
                let filter = ui
                    .allocate_ui(egui::vec2(width, 26.), |ui| {
                        ui.set_width(width);
                        search(ui, &mut self.field_query, "Search properties")
                    })
                    .inner;
                let query = self.field_query.trim().to_lowercase();
                let normal = ui.make_persistent_id(("folds", entity));
                let filtered = normal.with("filtered");
                if query.is_empty() {
                    ui.data_mut(|data| data.remove::<sections::Folds>(filtered));
                }
                let id = if query.is_empty() { normal } else { filtered };
                let mut folds: sections::Folds =
                    ui.data(|data| data.get_temp(id)).unwrap_or_default();
                let changed = folds.update(&query);
                let title = if folds.collapsed.is_empty() {
                    "Collapse All"
                } else {
                    "Expand All"
                };
                let toggle = ui.button(title).clicked();
                if toggle {
                    folds.toggle_all(&components);
                }
                let reset = toggle || changed || (filter.changed() && !query.is_empty());
                (query, id, folds, reset)
            })
            .inner;
        ui.spacing_mut().item_spacing.y = 3.;
        // 预览和手柄跟随视口选择。锁定对象与选择不同时保留反射字段，避免控制错误的预览。
        if has_ui && editable && selected {
            if components.iter().any(|c| c.id == UiLayout::ID.0) {
                self.hud_inspector(ui, entity, &mut components);
            } else {
                ui.horizontal(|ui| {
                    ui.colored_label(GOLD, "Missing layout");
                    if ui
                        .button("Add Layout")
                        .on_hover_text("Drawing and picking require ui.layout")
                        .clicked()
                    {
                        action.get_or_insert_with(|| InspectorAction::Add(UiLayout::NAME.into()));
                    }
                });
            }
        }
        if has_particles && editable && selected {
            self.particle_controls(ui);
            self.curve_button(ui);
        }
        let testing = selected && self.hud.as_ref().is_some_and(|c| c.testing());
        if testing {
            // 复用脚本挂载列表和资源面板，避免在两个入口分别处理 GUID 和拖放。
            components.sort_by_key(|c| c.id != xgc_world::Script::ID.0);
        }
        let mut panel = egui::ScrollArea::vertical()
            .id_salt(("properties", entity, query.is_empty(), testing))
            .auto_shrink([false, true]);
        let reveal = std::mem::take(&mut self.reveal_field);
        let added = self.reveal_component.take();
        if reset_scroll || reveal.is_some() {
            panel = panel.vertical_scroll_offset(0.);
        }
        panel.show(ui, |ui| {
            let mut any = false;
            let has_global = components.iter().any(|c| c.id == GlobalTransform::ID.0);
            let ids: Vec<_> = components.iter().map(|c| c.id).collect();
            for mut component in components {
                audio::prepare(&mut component);
                let bound = animation::prepare(&mut component);
                let widget = component.id == UiElement::ID.0;
                if widget {
                    super::hud::prepare(&mut component);
                    if testing {
                        component
                            .fields
                            .sort_by_key(|f| match f.schema.name.as_str() {
                                "interactable" => 0,
                                "visible" => 1,
                                "kind" => 2,
                                _ => 3,
                            });
                    }
                }
                let emitter = component.id == ParticleEmitter::ID.0;
                if emitter {
                    particles::prepare(&mut component);
                }
                let physics = component.id == PhysicsBody::ID.0;
                if physics {
                    let world = self.state.world();
                    if let Some(body) = world
                        .key(entity)
                        .and_then(|key| world.get::<PhysicsBody>(key))
                    {
                        physics::prepare(&mut component, body);
                    }
                }
                // 先选共享材质，再看逐实体覆盖。只调整属性快照，保留持久化字段次序。
                if component.id == xgc_world::Material::ID.0 && self.state.project_root().is_some()
                {
                    if let Some(index) = component
                        .fields
                        .iter()
                        .position(|f| f.schema.asset == Some(xgc_reflect::AssetKind::Material))
                    {
                        component.fields[..=index].rotate_right(1);
                    }
                }
                let plugin = plugins::Source::find(&self.state, component.id);
                let is_plugin = plugin.is_some();
                if !is_plugin {
                    for field in &mut component.fields {
                        help::prepare(&mut field.schema);
                    }
                }
                let all = query.is_empty()
                    || component.name.to_lowercase().contains(&query)
                    || (widget && matches!(query.as_str(), "hud" | "ui" | "canvas"))
                    || (emitter
                        && matches!(query.as_str(), "particle" | "emitter" | "particle emitter"))
                    || plugin.as_ref().is_some_and(|p| p.matches(&query))
                    || (physics
                        && matches!(query.as_str(), "physics" | "collision" | "rigid body"))
                    || (has_camera
                        && query == "camera"
                        && (component.id == xgc_world::Camera::ID.0
                            || component.id == xgc_world::Script::ID.0));
                let property = sections::property(&component, &query);
                let parameters = material::parameters(&component, property.unwrap_or(&query), all);
                let methods: Vec<_> = self
                    .state
                    .component_registry()
                    .get(xgc_world::ComponentId(component.id))
                    .into_iter()
                    .flat_map(|c| &c.methods)
                    .filter(|method| methods::matches(method, &query, all))
                    .cloned()
                    .collect();
                let mut fields = component
                    .fields
                    .iter()
                    .filter(|f| !emitter || f.schema.name != "config")
                    .filter(|f| !parameters.iter().any(|p| p.contains(f)))
                    .filter(|f| {
                        all || property.is_some_and(|name| f.schema.name.to_lowercase() == name)
                            || f.schema.name.to_lowercase().contains(&query)
                            || (is_plugin && plugins::field_matches(&f.schema, &query))
                            || field_label(component.id, &f.schema.name)
                                .is_some_and(|s| s.to_lowercase().contains(&query))
                            || f.schema
                                .group
                                .as_ref()
                                .is_some_and(|g| g.to_lowercase().contains(&query))
                    })
                    .map(|field| (&field.schema, &field.value))
                    .peekable();
                let extras =
                    emitter && (all || property == Some("config") || particles::matches(&query));
                if !all
                    && fields.peek().is_none()
                    && parameters.is_empty()
                    && !extras
                    && methods.is_empty()
                {
                    continue;
                }
                any = true;
                ui.push_id((entity.raw(), component.id), |ui| {
                    let added_here = added
                        .as_ref()
                        .is_some_and(|(id, name)| *id == entity && *name == component.name);
                    if added_here || reveal.is_some_and(|b| component.id == b.component().0) {
                        folds.collapsed.remove(&component.id);
                    }
                    let derived = component.id == xgc_world::AudioGain::ID.0
                        || (has_ui && component.id == xgc_world::UiInteraction::ID.0)
                        || (has_ui && component.id == UiLayout::ID.0)
                        || (component.id == GlobalTransform::ID.0
                            && ids.contains(&xgc_world::Transform::ID.0));
                    let locked = self.windows.graph_owner(component.id, &[entity]).is_some();
                    let editable = editable && !locked;
                    let removable = editable && component.id != xgc_world::PrefabInstance::ID.0;
                    if folds.header(ui, &component, &ids, added_here, removable, derived) {
                        action.get_or_insert(InspectorAction::Remove {
                            component: component.id,
                            name: component.name.clone(),
                        });
                    }
                    if folds.collapsed.contains(&component.id) {
                        return;
                    }
                    if locked && mixed::graph::resume(ui, entity) {
                        self.open_tab(super::windows::Tab::Animator);
                    }
                    if !locked
                        && self.animation_controls(ui, component.id, selected, bound, editable)
                    {
                        action.get_or_insert(InspectorAction::ClearTransformClip);
                    }
                    if component.id == xgc_world::AudioSource::ID.0
                        && ui
                            .add_enabled(selected, egui::Button::new("Open Mixer"))
                            .on_disabled_hover_text("Select this object first")
                            .clicked()
                    {
                        self.open_tab(super::windows::Tab::Mixer);
                    }
                    let camera = component.id == xgc_world::Camera::ID.0;
                    // 渲染、取景和粒子模拟都依赖世界变换，编辑参数时不能暗中补组件。
                    if (emitter || camera || component.id == MeshRenderer::ID.0) && !has_global {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                GOLD,
                                if emitter || camera {
                                    "Missing world transform"
                                } else {
                                    "Mesh hidden"
                                },
                            );
                            if ui
                                .add_enabled(editable, egui::Button::new("Add World Transform"))
                                .on_hover_text("Use core.global_transform for world coordinates")
                                .clicked()
                            {
                                action.get_or_insert_with(|| {
                                    InspectorAction::Add(GlobalTransform::NAME.into())
                                });
                            }
                        });
                    }
                    if let Some(plugin) = plugins::Source::find(&self.state, component.id) {
                        if let Some(open) = plugin.link(ui, &self.state, entity) {
                            self.plugin_details = Some(open);
                            ui.ctx().request_repaint();
                        }
                    }
                    let resource_action = Cell::new(None);
                    let slot = Binding::from_component(component.id)
                        .filter(|_| self.state.project_root().is_some());
                    if slot.is_some() {
                        self.ensure_resources();
                    }
                    let inherited = (!parameters.is_empty())
                        .then(|| self.inherited_material(entity))
                        .flatten();
                    let resource = slot.and_then(|slot| {
                        self.resources.as_ref().map(|library| ResourceField {
                            selected,
                            slot,
                            library,
                            action: &resource_action,
                            original: self.original_color == Some(entity),
                            reveal,
                        })
                    });
                    let context = details::Context {
                        name: &component.name,
                        gain_status: if component.id == xgc_world::AudioGain::ID.0 {
                            audio::gain_status(&self.state, &ids)
                        } else {
                            None
                        },
                        parent: parent.as_deref(),
                        component: component.id,
                        open: self
                            .field_details
                            .as_ref()
                            .filter(|d| d.component == component.id),
                        action: Cell::new(None),
                    };
                    let controls = FieldControls {
                        resource,
                        editable: editable
                            && !derived
                            && component.id != xgc_world::PrefabInstance::ID.0,
                        context: Some(&context),
                    };
                    let field = if component.id == xgc_world::Actions::ID.0 {
                        actions::draw(ui, &self.state, entity)
                    } else {
                        field_rows(ui, fields, "", controls)
                    };
                    if let Some(field) = field {
                        action.get_or_insert(InspectorAction::Edit {
                            component: component.id,
                            field,
                        });
                    }
                    if extras {
                        if let Some(field) = ui
                            .push_id(self.state.path(), |ui| {
                                particles::extras(
                                    ui,
                                    &component,
                                    controls,
                                    &query,
                                    all || property == Some("config"),
                                    entity,
                                    &mut self.windows.particle_draft,
                                )
                            })
                            .inner
                        {
                            action.get_or_insert(InspectorAction::Edit {
                                component: component.id,
                                field,
                            });
                        }
                    }
                    for parameter in &parameters {
                        if let Some(field) = parameter.draw(ui, inherited, controls) {
                            action.get_or_insert(InspectorAction::Edit {
                                component: component.id,
                                field,
                            });
                        }
                    }
                    if let Some(call) =
                        methods::draw(ui, &self.state, component.id, &methods, !query.is_empty())
                    {
                        action.get_or_insert(call);
                    }
                    if slot == Some(Binding::Audio) && editable && all && selected {
                        self.source_audition
                            .draw(ui, &self.state, entity, self.resources.as_ref());
                    }
                    if let Some((slot, request)) = resource_action.into_inner() {
                        action.get_or_insert(InspectorAction::Resource(slot, request));
                    }
                    if camera && has_global && editable && selected {
                        self.camera_preview.inspector(
                            ui,
                            &self.state,
                            entity,
                            &mut self.orbit,
                            self.gizmos.frustum(),
                        );
                    }
                    if let Some(request) = context.action.into_inner() {
                        action.get_or_insert(request);
                    }
                    if physics && selected {
                        if let Some(request) = self.collider_controls(ui, entity) {
                            action.get_or_insert(request);
                        }
                    }
                    ui.add_space(2.);
                });
            }
            if !any {
                ui.colored_label(MUTED, "No matching properties");
            }
        });
        ui.data_mut(|d| d.insert_temp(fold_id, folds));
        // 所有控件看同一份快照，容器结构改动等遍历结束再提交。
        if let Some(action) = action {
            self.status = match action {
                InspectorAction::ClearTransformClip => Some(
                    match crate::resource_ops::clips::detach(&mut self.state, entity) {
                        Ok(()) => "Transform clip cleared".into(),
                        Err(err) => err,
                    },
                ),
                InspectorAction::Invoke {
                    component,
                    method,
                    args,
                } => Some(methods::invoke(
                    &mut self.state,
                    entity,
                    component,
                    &method,
                    &args,
                )),
                InspectorAction::Parent => {
                    self.visit_parent();
                    self.status.take()
                }
                InspectorAction::Back => {
                    self.visit_back();
                    self.status.take()
                }
                InspectorAction::Resource(slot, request) => {
                    self.resource_action(entity, slot, request).err()
                }
                InspectorAction::Add(name) => Some(self.attach_component(entity, name)),
                InspectorAction::Remove { component, .. }
                    if component == xgc_world::Parent::ID.0 =>
                {
                    Some(match self.reparent(&[entity], None) {
                        Ok(_) => format!("Moved #{entity} to Scene root"),
                        Err(err) => err,
                    })
                }
                InspectorAction::Remove { component, name } => {
                    Some(match self.state.remove_component(entity, component) {
                        Ok(()) => format!("Removed {name}"),
                        Err(err) => err,
                    })
                }
                InspectorAction::Edit { component, field } if component == PhysicsBody::ID.0 => {
                    self.edit_body_field(ui, entity, field).err()
                }
                InspectorAction::Edit { component, field } => {
                    self.submit_field(ui, entity, component, field)
                }
                InspectorAction::Inspect {
                    component,
                    path,
                    writable,
                } => {
                    self.field_details = Some(Details::open(
                        &self.state,
                        entity,
                        component,
                        path,
                        writable,
                    ));
                    self.status.take()
                }
                InspectorAction::CloseDetails => {
                    self.field_details = None;
                    self.status.take()
                }
                InspectorAction::Revert => self
                    .field_details
                    .take()
                    .map(|d| d.apply(&mut self.state).unwrap_or_else(|err| err)),
            };
            ui.ctx().request_repaint();
        }
    }
}

fn field_rows<'a>(
    ui: &mut egui::Ui,
    fields: impl Iterator<Item = (&'a FieldSchema, &'a Value)>,
    parent: &str,
    controls: FieldControls<'_>,
) -> Option<FieldEdit> {
    let fields: Vec<_> = fields.collect();
    let mut shown = std::collections::BTreeSet::new();
    let mut edit = None;
    let mut draw = |ui: &mut egui::Ui, (schema, value): &(&FieldSchema, &Value)| {
        let name = &schema.name;
        let qualified;
        let path = if parent.is_empty() {
            name.as_str()
        } else {
            qualified = format!("{parent}.{name}");
            &qualified
        };
        if let Some(next) = field_row(ui, schema, value, name, path, controls) {
            edit.get_or_insert(next);
        }
    };
    for field @ (schema, _) in &fields {
        // 同名组只在首次出现的位置绘制，组内保留声明顺序和原字段路径。
        if let Some(group) = schema.group.as_deref() {
            if shown.insert(group) {
                let members = fields
                    .iter()
                    .filter(|(schema, _)| schema.group.as_deref() == Some(group));
                ui.horizontal(|ui| {
                    ui.strong(group);
                    if members.clone().all(|(s, _)| s.read_only) {
                        ui.colored_label(MUTED, "Read only");
                    }
                });
                for member in members {
                    draw(ui, member);
                }
            }
        } else {
            draw(ui, field);
        }
    }
    edit
}

fn leaf_row(ui: &mut egui::Ui) -> egui::Ui {
    // 长文本和极端数值只在值列内滚动，不能把同组件后面的行或整个面板撑宽。
    let (_, rect) = ui.allocate_space(egui::vec2(
        ui.available_width(),
        ui.spacing().interact_size.y,
    ));
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.set_clip_rect(ui.clip_rect().intersect(rect.expand(1.)));
    row
}

fn field_row(
    ui: &mut egui::Ui,
    schema: &FieldSchema,
    value: &Value,
    label: &str,
    path: &str,
    mut controls: FieldControls<'_>,
) -> Option<FieldEdit> {
    controls.editable &= !schema.read_only;
    // 没有工程目录时也不能把变换剪辑回退成任意路径输入。
    if schema.asset == Some(xgc_reflect::AssetKind::Animation) && controls.resource.is_none() {
        controls.editable = false;
    }
    ui.push_id(path, |ui| {
        let edit = match value {
            Value::Struct(fields) => {
                let response =
                    egui::CollapsingHeader::new(label)
                        .default_open(true)
                        .show(ui, |ui| {
                            let fields = schema.fields.iter().filter_map(|child| {
                                fields.get(&child.name).map(|value| (child, value))
                            });
                            field_rows(ui, fields, path, controls)
                        });
                field_menu(response.header_response, schema, path, controls);
                response.body_returned.flatten()
            }
            Value::List(items) => {
                if let Some(field) = controls.resource.filter(|f| {
                    f.slot == Binding::Script(None)
                        && schema.element.as_deref().and_then(|e| e.asset) == Some(f.slot.schema())
                }) {
                    return scripts::rows(ui, schema, items, path, controls, field);
                }
                list_rows(ui, schema, items, label, path, controls)
            }
            Value::Map(entries) => containers::map_rows(ui, schema, entries, label, path, controls),
            Value::Enum { variant, payload } => {
                containers::enum_rows(ui, schema, (variant, payload), label, path, controls)
            }
            leaf => {
                let mut row = leaf_row(ui);
                let ui = &mut row;
                let resource = controls
                    .resource
                    .filter(|f| schema.asset == Some(f.slot.schema()));
                let display_label = controls
                    .context
                    .and_then(|c| field_label(c.component, path));
                let label = match (display_label, &schema.unit, resource) {
                    (Some(text), ..) => text.to_owned(),
                    (_, _, Some(field)) => format!("{label} ({})", field.slot.label()),
                    (_, Some(unit), _) => format!("{label} ({unit})"),
                    _ => label.to_owned(),
                };
                details::label(ui, &label, path, schema, controls);
                if controls
                    .context
                    .is_some_and(|c| c.component == ParticleEmitter::ID.0)
                {
                    particles::draw(ui, schema, leaf, controls.editable).map(|value| FieldEdit {
                        path: path.to_owned(),
                        value,
                    })
                } else if let Some(ctx) = controls
                    .context
                    .filter(|c| c.component == xgc_world::Parent::ID.0 && path == "entity")
                {
                    ctx.parent_link(ui, leaf);
                    None
                } else if controls
                    .context
                    .is_some_and(|c| c.component == PhysicsBody::ID.0)
                {
                    physics::draw(ui, schema, leaf, controls.editable).map(|value| FieldEdit {
                        path: path.to_owned(),
                        value,
                    })
                } else if path != "clip"
                    && controls
                        .context
                        .is_some_and(|c| audio::label(c.component, path).is_some())
                {
                    audio::draw(
                        ui,
                        schema,
                        leaf,
                        controls.editable,
                        controls.context.and_then(|ctx| ctx.gain_status),
                    )
                    .map(|value| FieldEdit {
                        path: path.to_owned(),
                        value,
                    })
                } else if !controls.editable && resource.is_none() {
                    let text = values::describe_field(schema, leaf);
                    ui.add(egui::Label::new(egui::RichText::new(&text).color(MUTED)).truncate())
                        .on_hover_text(text);
                    None
                } else if let (Some(field), Value::String(reference)) = (resource, leaf) {
                    ui.add_enabled_ui(controls.editable, |ui| field.draw(ui, reference));
                    None
                } else {
                    ui.add_enabled_ui(controls.editable, |ui| value_editor(ui, leaf, schema))
                        .inner
                        .filter(|_| controls.editable)
                        .map(|value| FieldEdit {
                            path: path.to_string(),
                            value,
                        })
                }
            }
        };
        details::show(ui, controls, schema, path, value, None);
        edit
    })
    .inner
}

fn list_rows(
    ui: &mut egui::Ui,
    schema: &FieldSchema,
    items: &[Value],
    label: &str,
    path: &str,
    controls: FieldControls<'_>,
) -> Option<FieldEdit> {
    let response = egui::CollapsingHeader::new(format!("{label} ({})", items.len()))
        .id_salt("list")
        .default_open(true)
        .show(ui, |ui| {
            let element = schema.element.as_deref()?;
            let mut edit = None;
            for (index, value) in items.iter().enumerate() {
                let index_label = format!("[{index}]");
                let item_path = format!("{path}{index_label}");
                if let Some(item_edit) =
                    field_row(ui, element, value, &index_label, &item_path, controls)
                {
                    edit.get_or_insert(item_edit);
                }
                if ui
                    .add_enabled(
                        controls.editable,
                        egui::Button::new(format!("Remove {index_label}")).small(),
                    )
                    .clicked()
                {
                    let mut next = items.to_vec();
                    next.remove(index);
                    edit.get_or_insert(FieldEdit {
                        path: path.to_string(),
                        value: Value::List(next),
                    });
                }
            }
            if ui
                .add_enabled(controls.editable, egui::Button::new("Add item").small())
                .clicked()
            {
                let mut next = items.to_vec();
                next.push(element.default.clone());
                edit.get_or_insert(FieldEdit {
                    path: path.to_string(),
                    value: Value::List(next),
                });
            }
            edit
        });
    field_menu(response.header_response, schema, path, controls);
    response.body_returned.flatten()
}

fn field_label_sense(controls: FieldControls<'_>) -> egui::Sense {
    if controls.context.is_some() {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    }
}

fn field_menu(
    response: egui::Response,
    schema: &FieldSchema,
    path: &str,
    controls: FieldControls<'_>,
) {
    if let Some(ctx) = controls.context {
        response.context_menu(|ui| {
            if ui.button("Copy Path").clicked() {
                ui.ctx().copy_text(format!("{}.{path}", ctx.name));
                ui.close_menu();
            }
            if !matches!(controls.resource, Some(f) if f.slot == Binding::Script(None))
                && ui.button("Field Details").clicked()
            {
                ctx.toggle(path, controls.editable);
                ui.close_menu();
            }
        });
    }
    show_metadata(response, schema);
}

fn limits(schema: &FieldSchema) -> impl Iterator<Item = String> {
    let number = |v| values::number(schema, v);
    let range = schema
        .min
        .zip(schema.max)
        .map(|(lo, hi)| format!("Range {} to {}", number(lo), number(hi)));
    let step = schema.step.map(|v| format!("Step {}", number(v)));
    [range, step].into_iter().flatten()
}

fn show_metadata(response: egui::Response, schema: &FieldSchema) {
    let mut details = schema.doc.clone();
    for line in limits(schema) {
        if !details.is_empty() {
            details.push('\n');
        }
        details.push_str(&line);
    }
    if schema.read_only {
        if !details.is_empty() {
            details.push('\n');
        }
        details.push_str("Read only");
    }
    if !details.is_empty() {
        response.on_hover_text(details);
    }
}
