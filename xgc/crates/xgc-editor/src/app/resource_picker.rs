//! 资源字段、拖放目标和共用的只读预览。仅应用、清除和有效拖放产生编辑命令。
use super::{scene_prompt::Prompt, theme::*, EditorApp};
use crate::{
    resource_ops::{Binding, Library, Preview, References},
    AssetEntry, AssetKind, EditorState,
};
use eframe::egui::{self, vec2, RichText, Ui};
use std::cell::Cell;
use xgc_base::EntityId;

mod audio;
pub(super) use audio::SourceAudition;
pub(super) mod geometry;
mod navigation;
pub(super) use navigation::Pending;
pub(super) mod source;

pub(super) enum ResourceAction {
    ToggleColor,
    Pick,
    Click {
        rect: egui::Rect,
        deadline: f64,
        now: f64,
        paired: bool,
    },
    Drop(String),
}

#[derive(Clone, Copy)]
pub(super) struct ResourceField<'a> {
    pub selected: bool,
    pub original: bool,
    pub slot: Binding,
    pub library: &'a Library,
    pub action: &'a Cell<Option<(Binding, ResourceAction)>>,
    pub reveal: Option<Binding>,
}

fn filename(path: &str) -> String {
    if let Some(name) = path.strip_prefix("builtin://") {
        format!("Built-in {name}")
    } else {
        path.rsplit('/').next().unwrap_or(path).to_owned()
    }
}
fn icon_for(slot: Binding) -> Icon {
    match slot {
        Binding::Model => Icon::Cube,
        Binding::Material => Icon::Material,
        Binding::Script(_) => Icon::Code,
        Binding::Audio => Icon::Sound,
    }
}

impl ResourceField<'_> {
    pub fn draw(&self, ui: &mut Ui, reference: &str) {
        let path = self.library.resolve(self.slot, reference);
        let (label, color) = match path {
            _ if self.slot == Binding::Script(None) => ("Add Script".into(), BLUE),
            _ if reference.is_empty() => (format!("Select {}", self.slot.label()), BLUE),
            Some(path) => (filename(path), INK),
            None => ("Broken reference".into(), AXES[0]),
        };
        let script = matches!(self.slot, Binding::Script(_));
        let file = path.is_some_and(|p| !p.starts_with("builtin://"));
        let size = if !self.slot.affects_viewport() || !self.selected {
            vec2(
                ui.available_width(),
                if script { 25. } else { ui.available_height() },
            )
        } else {
            vec2((ui.available_width() - 71.).max(30.), ui.available_height())
        };
        let res = ui.add_sized(
            size,
            egui::Button::new(RichText::new(label).color(color)).truncate(),
        );
        if !self.slot.affects_viewport() && self.reveal == Some(self.slot) {
            res.scroll_to_me(Some(egui::Align::Center));
            res.request_focus();
        }
        if ui.is_enabled() {
            if let Some(asset) = res.dnd_hover_payload::<AssetEntry>() {
                let ok = asset.kind == self.slot.kind();
                ui.painter().rect_stroke(
                    res.rect,
                    3.,
                    egui::Stroke::new(2., if ok { GREEN } else { AXES[0] }),
                );
                ui.ctx().set_cursor_icon(if ok {
                    egui::CursorIcon::Copy
                } else {
                    egui::CursorIcon::NotAllowed
                });
            }
            if let Some(asset) = res.dnd_release_payload::<AssetEntry>() {
                self.action
                    .set(Some((self.slot, ResourceAction::Drop(asset.path.clone()))));
            } else if file && res.clicked_by(egui::PointerButton::Primary) {
                let delay = ui.ctx().options(|o| o.input_options.max_double_click_delay);
                // 帧耗超过两次释放的间隔时，响应只有一个 clicked。仍核对两次释放都在文件按钮内。
                let paired = ui.input(|i| i.events.iter().filter(|e| matches!(e,
                    egui::Event::PointerButton {pos,button:egui::PointerButton::Primary,pressed:false,..}
                    if res.rect.contains(*pos)
                )).nth(1).is_some());
                self.action.set(Some((
                    self.slot,
                    ResourceAction::Click {
                        rect: res.rect,
                        deadline: ui.input(|i| i.time) + delay,
                        now: ui.input(|i| i.time),
                        paired,
                    },
                )));
                ui.ctx().request_repaint();
            } else if res.clicked() {
                self.action.set(Some((self.slot, ResourceAction::Pick)));
            }
        }
        let hint = if file {
            "Double-click to locate in Content Browser\n"
        } else {
            ""
        };
        res.on_hover_text(format!(
            "{}\n{reference}\n{hint}Click to select or drop {} from the Content Browser",
            path.unwrap_or(self.slot.label()),
            self.slot.extensions()
        ));
        if self.slot.affects_viewport()
            && self.selected
            && ui
                .add_sized(
                    vec2(63., size.y),
                    egui::Button::new("Original").selected(self.original),
                )
                .on_hover_text("Hide the selection tint and keep transform handles")
                .clicked()
        {
            self.action
                .set(Some((self.slot, ResourceAction::ToggleColor)));
        }
    }
}

enum Target {
    References,
    Bind(EntityId),
    Create { name: String },
}

impl Target {
    fn entity(&self) -> Option<EntityId> {
        if let Self::Bind(id) = self {
            Some(*id)
        } else {
            None
        }
    }
}

pub(super) struct Picker {
    slot: Binding,
    geometry: geometry::View,
    audition: audio::Audition,
    reveal_source: bool,
    target: Target,
    path: Option<String>,
    preview: Option<Result<Preview, String>>,
    query: String,
    report: References,
    error: Option<String>,
}

enum Action {
    Close,
    Clear,
    Apply,
    Create,
    Inspect(String, EntityId, Binding),
    Refresh,
}

impl EditorApp<'_> {
    pub(super) fn highlighted_entity(&self) -> Option<EntityId> {
        self.state
            .selected()
            .filter(|id| Some(*id) != self.original_color)
    }

    pub(super) fn ensure_resources(&mut self) {
        if self.assets.is_none() {
            self.refresh_assets();
        }
        if self.resources.is_none() {
            if let (Some(project), Some(files)) =
                (self.state.project.as_ref(), self.assets.as_deref())
            {
                self.resources = Some(Library::collect(
                    project.root(),
                    files,
                    &project.manifest().search_paths,
                ));
            }
        }
    }

    pub(super) fn resource_action(
        &mut self,
        id: EntityId,
        slot: Binding,
        action: ResourceAction,
    ) -> Result<(), String> {
        let library = self.resources.as_ref().ok_or("No asset folder open")?;
        match action {
            ResourceAction::Click {
                rect,
                deadline,
                now,
                paired,
            } => self.click_reference(id, slot, rect, deadline, now, paired),
            ResourceAction::ToggleColor => {
                if self.state.selected() == Some(id) {
                    self.original_color = self.highlighted_entity();
                }
                Ok(())
            }
            ResourceAction::Pick => {
                let path = slot
                    .current(&self.state, id)
                    .and_then(|r| library.resolve(slot, r))
                    .map(str::to_owned);
                self.open_resources(slot, Some(id), path);
                Ok(())
            }
            ResourceAction::Drop(path) => {
                if AssetKind::from_path(&path) != slot.kind() {
                    return Err(format!(
                        "Entity #{}    {} accepts only {} {}",
                        id.raw(),
                        slot.qualified(),
                        slot.extensions(),
                        slot.label()
                    ));
                }
                let reference = library.reference(&path)?;
                self.state
                    .bind_resource(slot, id, Some((&path, reference, None)))?;
                if slot.affects_viewport() {
                    self.original_color = Some(id);
                }
                Ok(())
            }
        }
    }

    pub(super) fn open_resources(
        &mut self,
        slot: Binding,
        target: Option<EntityId>,
        path: Option<String>,
    ) {
        self.open_picker(slot, target.map_or(Target::References, Target::Bind), path);
    }

    pub(super) fn add_model(&mut self, path: Option<String>) {
        if self.state.is_playing() || self.prompt.is_some() {
            return;
        }
        self.open_picker(
            Binding::Model,
            Target::Create {
                name: String::new(),
            },
            path.or_else(|| Some("builtin://cube".into())),
        );
    }

    fn open_picker(&mut self, slot: Binding, target: Target, path: Option<String>) {
        self.ensure_resources();
        let (Some(library), Some(assets)) = (&self.resources, &self.assets) else {
            return;
        };
        let mut picker = Picker {
            slot,
            geometry: Default::default(),
            audition: Default::default(),
            reveal_source: false,
            path: None,
            preview: None,
            query: String::new(),
            report: if matches!(target, Target::Create { .. }) {
                References::default()
            } else {
                self.state.resource_references(slot, library, assets)
            },
            target,
            error: None,
        };
        if let Some(path) = path.filter(|p| library.resolve(slot, p).is_some()) {
            picker.choose(&self.state, path);
        }
        self.prompt = Some(Prompt::Resources(Box::new(picker)));
    }

    pub(super) fn reveal_resource(&mut self, id: EntityId, slot: Binding) {
        if slot.current(&self.state, id).is_none() {
            self.status = Some(format!(
                "Entity #{} no longer has {}",
                id.raw(),
                slot.component_name()
            ));
            return;
        }
        self.state.select(Some(id));
        self.object_query.clear();
        if let Some(pin) = self.state.inspector_pin().filter(|pin| *pin != id) {
            self.status = Some(format!(
                "Selected #{id}    Inspector locked to #{pin}. Unlock to follow selection."
            ));
            return;
        }
        self.field_query = slot.component_name().into();
        self.last_selection = None;
        self.reveal_field = Some(slot);
        self.status = Some(format!("Located #{}    {}", id.raw(), slot.qualified()));
    }

    pub(super) fn show_resources(&mut self, ctx: &egui::Context, mut picker: Box<Picker>) {
        let Some(library) = self.resources.as_ref() else {
            return;
        };
        let dialog = egui::Modal::new(egui::Id::new((
            "resource-picker",
            picker.slot,
            matches!(picker.target, Target::Create { .. }),
        )))
        .frame(egui::Frame::window(&ctx.style()).inner_margin(18.))
        .show(ctx, |ui| picker.draw(ui, &self.state, library));
        if dialog.should_close() {
            return;
        }
        match dialog.inner {
            Some(Action::Close) => return,
            Some(Action::Refresh) => {
                self.refresh_assets();
                self.reset_asset_renderer();
                self.open_picker(picker.slot, picker.target, picker.path);
                return;
            }
            Some(Action::Inspect(scene, id, slot)) => {
                if scene == self.state.current_scene().unwrap_or_default() {
                    self.reveal_resource(id, slot);
                } else {
                    self.request_scene_selection(scene, Some((id, slot)));
                }
                ctx.request_repaint();
                return;
            }
            Some(Action::Create) => {
                let (Target::Create { name }, Some(path), Some(Ok(preview))) =
                    (&picker.target, &picker.path, &picker.preview)
                else {
                    return;
                };
                let name = if name.trim().is_empty() {
                    model_name(path)
                } else {
                    name.trim()
                };
                let result = library
                    .reference(path)
                    .and_then(|r| {
                        self.state
                            .validated_reference(Binding::Model, path, r, Some(preview))
                    })
                    .and_then(|reference| self.state.spawn_object(name, Some(reference)));
                match result {
                    Ok(id) => {
                        self.reveal_object(id);
                        self.original_color = Some(id);
                        ctx.request_repaint();
                        return;
                    }
                    Err(error) => picker.error = Some(error),
                }
            }
            Some(action @ (Action::Apply | Action::Clear)) => {
                let Some(id) = picker.target.entity() else {
                    return;
                };
                let result = if matches!(action, Action::Clear) {
                    self.state.bind_resource(picker.slot, id, None)
                } else {
                    let (Some(path), Some(Ok(preview))) = (&picker.path, &picker.preview) else {
                        return;
                    };
                    library.reference(path).and_then(|r| {
                        self.state
                            .bind_resource(picker.slot, id, Some((path, r, Some(preview))))
                    })
                };
                match result {
                    Ok(()) => {
                        if picker.slot.affects_viewport() {
                            self.original_color = Some(id);
                        }
                        self.status =
                            Some(format!("Set #{}    {}", id.raw(), picker.slot.qualified()));
                        ctx.request_repaint();
                        return;
                    }
                    Err(e) => picker.error = Some(e),
                }
            }
            None => {}
        }
        self.prompt = Some(Prompt::Resources(picker));
    }
}

fn model_name(path: &str) -> &str {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("Model")
}

impl Picker {
    fn choose(&mut self, state: &EditorState, path: String) {
        self.audition = Default::default();
        self.geometry = Default::default();
        self.reveal_source = true;
        self.preview = Some(state.preview_resource(self.slot, &path));
        self.path = Some(path);
        self.error = None;
    }

    fn draw(&mut self, ui: &mut Ui, state: &EditorState, library: &Library) -> Option<Action> {
        ui.set_width(690.);
        let mut action = None;
        let mut enter_name = false;
        let slot = self.slot;
        let entity = self.target.entity();
        let target = entity.and_then(|id| slot.current(state, id));
        let creating = matches!(self.target, Target::Create { .. });
        ui.horizontal(|ui| {
            icon(ui, icon_for(slot), BLUE);
            ui.label(
                RichText::new(if creating {
                    "Add Model".to_owned()
                } else if entity.is_some() {
                    format!("Select {}", slot.label())
                } else {
                    format!("{} References", slot.label())
                })
                .size(18.)
                .strong(),
            );
            if let Some(id) = entity {
                let name = state
                    .world()
                    .key(id)
                    .map(|k| state.entity_row(id, k).name)
                    .unwrap_or_default();
                ui.add(
                    egui::Label::new(format!("#{} {name}    {}", id.raw(), slot.qualified()))
                        .truncate(),
                );
            }
        });
        ui.add_space(6.);
        // 居中模态框不能用上一帧的整窗余高确定竖分隔线，否则每帧增长并把点击目标推走。
        ui.allocate_ui_with_layout(
            vec2(690., 322.),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                // 首次测量时 egui 分隔线不占高度，显式保留同样的预览空间。
                ui.set_min_height(322.);
                ui.allocate_ui_with_layout(
                    vec2(248., 322.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(248.);
                        let filter = search(
                            ui,
                            &mut self.query,
                            &format!("Search {} paths", slot.label()),
                        );
                        let query = self.query.trim().to_lowercase();
                        let paths: Vec<_> = library
                            .paths(slot)
                            .filter(|p| query.is_empty() || p.to_lowercase().contains(&query))
                            .collect();
                        if paths.is_empty() {
                            ui.colored_label(MUTED, format!("No matching {} files", slot.label()));
                        }
                        let mut list = egui::ScrollArea::vertical()
                            .id_salt(("resources", slot))
                            .max_height(285.)
                            .auto_shrink([false, true]);
                        if filter.changed() {
                            list = list.vertical_scroll_offset(0.);
                        }
                        list.show_rows(ui, 27., paths.len(), |ui, range| {
                            for &path in &paths[range] {
                                let chosen = self.path.as_deref() == Some(path);
                                let res = ui
                                    .add_sized(
                                        vec2(ui.available_width(), 27.),
                                        egui::Button::new(if !slot.affects_viewport() {
                                            path.to_owned()
                                        } else {
                                            filename(path)
                                        })
                                        .selected(chosen)
                                        .truncate(),
                                    )
                                    .on_hover_text(path);
                                if res.clicked() {
                                    self.choose(state, path.to_owned());
                                }
                            }
                        });
                    },
                );
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    if let Target::Create { name } = &mut self.target {
                        ui.label("Object name");
                        enter_name = super::scene_prompt::line_input(
                            ui,
                            name,
                            self.path.as_deref().map(model_name).unwrap_or_default(),
                            false,
                        );
                        ui.add_space(8.);
                    }
                    self.details(ui, state, library);
                    if !creating {
                        if let Some(next) = self.usage(ui, state) {
                            action = Some(next);
                        }
                    }
                });
            },
        );
        if let Some(m) = target.filter(|m| !m.is_empty() && library.resolve(slot, m).is_none()) {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("File missing or not indexed    {m}")).color(AXES[0]),
                )
                .truncate(),
            )
            .on_hover_text(m);
        }
        if let Some(e) = &self.error {
            warning(ui, e);
        }
        ui.separator();
        ui.horizontal(|ui| {
            if tool(ui, Icon::Refresh, "Refresh", INK, false).clicked() {
                action = Some(Action::Refresh);
            }
            if !creating
                && self.path.is_some()
                && tool(ui, Icon::Search, "Find Broken", GOLD, false).clicked()
            {
                self.audition = Default::default();
                self.path = None;
                self.preview = None;
                self.error = None;
            }
            if target.is_some_and(|m| !m.is_empty())
                && tool(
                    ui,
                    Icon::Close,
                    if matches!(slot, Binding::Script(_)) {
                        "Remove Script"
                    } else {
                        "Clear Reference"
                    },
                    GOLD,
                    false,
                )
                .clicked()
            {
                action = Some(Action::Clear);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if creating || target.is_some() {
                    let ready =
                        self.preview.as_ref().is_some_and(|result| {
                            result.as_ref().is_ok_and(|p| p.error().is_none())
                        }) && self
                            .path
                            .as_deref()
                            .is_some_and(|p| library.reference(p).is_ok())
                            && self.error.is_none();
                    let label = if creating {
                        "Create Object".to_owned()
                    } else {
                        format!("Apply {}", slot.label())
                    };
                    if ui
                        .add_enabled_ui(ready, |ui| tool(ui, icon_for(slot), &label, BLUE, true))
                        .inner
                        .clicked()
                        || (ready && enter_name)
                    {
                        action = Some(if creating {
                            Action::Create
                        } else {
                            Action::Apply
                        });
                    }
                }
                if tool(
                    ui,
                    Icon::Close,
                    if creating || target.is_some() {
                        "Cancel"
                    } else {
                        "Close"
                    },
                    MUTED,
                    false,
                )
                .clicked()
                {
                    action = Some(Action::Close);
                }
            });
        });
        action
    }

    fn details(&mut self, ui: &mut Ui, state: &EditorState, library: &Library) {
        let target = self.target.entity().and_then(|id| state.material(id));
        let Some(path) = &self.path else {
            ui.colored_label(MUTED, format!("Select a {} to preview.", self.slot.label()));
            return;
        };
        ui.add(egui::Label::new(RichText::new(path).strong()).truncate())
            .on_hover_text(path);
        match library.reference(path) {
            Ok(reference) if reference != path => {
                ui.add(egui::Label::new(RichText::new(reference).small().color(MUTED)).truncate())
                    .on_hover_text(reference);
            }
            Ok(_) if self.slot == Binding::Audio => {
                // 和 GUID 共用实际排版行高，避免按字体估算时试听按钮发生亚像素偏移。
                ui.add(egui::Label::new(RichText::new(" ").small()).truncate());
            }
            Ok(_) => {}
            Err(e) => warning(ui, &e),
        }
        match &self.preview {
            Some(Ok(Preview::Audio(audio))) => self.audition.draw(
                ui,
                audio,
                self.target.entity().and_then(|id| audio::source(state, id)),
            ),
            Some(Ok(Preview::Script(script))) => {
                source::draw(ui, path, script, std::mem::take(&mut self.reveal_source))
            }
            Some(Ok(Preview::Model(mesh))) => self.geometry.draw(ui, mesh, path),
            Some(Ok(Preview::Material(m))) => {
                ui.horizontal(|ui| {
                    swatch(ui, m.base_color, "Material base color");
                    if let Some(t) = target {
                        swatch(
                            ui,
                            std::array::from_fn(|i| t.base_color[i] * m.base_color[i]),
                            "After entity tint",
                        );
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("Metallic {:.2}", m.metallic));
                            if let Some(t) = target.filter(|t| t.metallic_override) {
                                ui.colored_label(
                                    GOLD,
                                    format!("Entity override {:.2}", t.metallic),
                                );
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(format!("Roughness {:.2}", m.roughness));
                            if let Some(t) = target.filter(|t| t.roughness_override) {
                                ui.colored_label(
                                    GOLD,
                                    format!("Entity override {:.2}", t.roughness),
                                );
                            }
                        });
                    });
                });
            }
            Some(Err(e)) => warning(ui, e),
            None => {}
        }
    }

    fn usage(&self, ui: &mut Ui, state: &EditorState) -> Option<Action> {
        let mut next = None;
        ui.separator();
        let matches = self.report.rows(self.path.as_deref());
        let lua = self.report.lua_rows(self.path.as_deref());
        ui.horizontal(|ui| {
            let audio = self.slot == Binding::Audio;
            let title = match (audio, self.path.is_some()) {
                (true, true) => "Audio source",
                (true, false) => "Broken audio source",
                (false, true) => "References",
                (false, false) => "Broken references",
            };
            ui.strong(format!("{title} {}", matches.len()))
                .on_hover_text("Scene draft, other scenes and indexed prefabs");
            if audio {
                ui.add_space(12.);
                ui.colored_label(MUTED, format!("Lua paths  {}", lua.len()))
                    .on_hover_text("Only WAV literals in attached scripts are counted. Check dynamic paths in Play.");
            }
        });
        egui::ScrollArea::vertical()
            .id_salt(("usage", &self.path))
            .max_height(if self.slot != Binding::Material {
                106.
            } else {
                140.
            })
            .auto_shrink([false, true])
            .show_rows(
                ui,
                23.,
                matches.len() + self.report.errors.len() + lua.len(),
                |ui, range| {
                    for index in range {
                        if let Some(error) = self.report.errors.get(index) {
                            ui.allocate_ui(vec2(ui.available_width(), 23.), |ui| {
                                warning(ui, error)
                            });
                            continue;
                        }
                        let i = index - self.report.errors.len();
                        if i >= matches.len() {
                            let label = format!("Lua    {}", lua[i - matches.len()]);
                            ui.add_sized(
                                vec2(ui.available_width(), 23.),
                                egui::Label::new(&label).truncate(),
                            )
                            .on_hover_text(format!(
                                "{label}\nEdit the path in the script. Use Script References to find its owner."
                            ));
                            continue;
                        }
                        let row = &matches[i];
                        let mut label =
                            format!("{}    #{} {}", row.source, row.entity.raw(), row.name);
                        if matches!(row.slot, Binding::Script(_)) {
                            label.push_str(&format!("    {}", row.slot.field_path()));
                        }
                        let hint = format!("{label}\n{}\n{}", row.slot.qualified(), row.reference);
                        if row.prefab || state.is_playing() {
                            ui.add_sized(
                                vec2(ui.available_width(), 23.),
                                egui::Label::new(label).truncate(),
                            )
                            .on_hover_text(hint);
                        } else if ui
                            .add_sized(
                                vec2(ui.available_width(), 23.),
                                egui::Button::new(label).truncate(),
                            )
                            .on_hover_text(hint)
                            .clicked()
                        {
                            next = Some(Action::Inspect(row.source.clone(), row.entity, row.slot));
                        }
                    }
                },
            );
        next
    }
}

fn swatch(ui: &mut Ui, [r, g, b, a]: [f32; 4], label: &str) {
    ui.vertical(|ui| {
        let (rect, response) = ui.allocate_exact_size(vec2(78., 32.), egui::Sense::hover());
        let color = egui::Rgba::from_rgba_unmultiplied(r, g, b, a);
        ui.painter().rect_filled(rect, 4., color);
        response.on_hover_text(format!("RGBA  {r:.2}  {g:.2}  {b:.2}  {a:.2}"));
        ui.label(RichText::new(label).small().color(MUTED));
    });
}
