//! 材质字段、拖放目标和共用的只读预览。仅应用、清除和有效拖放产生编辑命令。
use super::{scene_prompt::Prompt, theme::*, EditorApp};
use crate::{
    material_ops::{Materials, References},
    AssetEntry, AssetKind, EditorState,
};
use eframe::egui::{self, vec2, RichText, Ui};
use std::cell::Cell;
use xgc_base::EntityId;
use xgc_render::MaterialAsset;
use xgc_world::Material;

pub(super) enum MaterialAction {
    ToggleColor,
    Pick,
    Drop(String),
}

#[derive(Clone, Copy)]
pub(super) struct MaterialField<'a> {
    pub original: bool,
    pub library: &'a Materials,
    pub action: &'a Cell<Option<MaterialAction>>,
}

fn filename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl MaterialField<'_> {
    pub fn draw(&self, ui: &mut Ui, reference: &str) {
        let path = self.library.resolve(reference);
        let (label, color) = match path {
            _ if reference.is_empty() => ("选择材质", BLUE),
            Some(path) => (filename(path), INK),
            None => ("引用异常", AXES[0]),
        };
        let size = vec2((ui.available_width() - 52.).max(30.), ui.available_height());
        let res = ui.add_sized(
            size,
            egui::Button::new(RichText::new(label).color(color)).truncate(),
        );
        if ui.is_enabled() {
            if let Some(asset) = res.dnd_hover_payload::<AssetEntry>() {
                let ok = asset.kind == AssetKind::Material;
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
                    .set(Some(MaterialAction::Drop(asset.path.clone())));
            } else if res.clicked() {
                self.action.set(Some(MaterialAction::Pick));
            }
        }
        res.on_hover_text(format!(
            "{}\n{reference}\n点击选择或从资源浏览器拖入 .mat",
            path.unwrap_or("render.material.asset")
        ));
        if ui
            .add_sized(
                vec2(44., size.y),
                egui::Button::new("原色").selected(self.original),
            )
            .on_hover_text("在视口中隐藏选中高亮，保留实体选择与手柄")
            .clicked()
        {
            self.action.set(Some(MaterialAction::ToggleColor));
        }
    }
}

pub(super) struct Picker {
    target: Option<EntityId>,
    path: Option<String>,
    preview: Option<Result<MaterialAsset, String>>,
    query: String,
    report: References,
    error: Option<String>,
}

enum Action {
    Close,
    Clear,
    Apply,
    Inspect(String, EntityId),
    Refresh,
}

impl EditorApp<'_> {
    pub(super) fn highlighted_entity(&self) -> Option<EntityId> {
        self.state
            .selected()
            .filter(|id| Some(*id) != self.material_color)
    }

    pub(super) fn ensure_materials(&mut self) {
        if self.assets.is_none() {
            self.refresh_assets();
        }
        if self.materials.is_none() {
            if let (Some(root), Some(files)) = (self.state.project_root(), self.assets.as_deref()) {
                self.materials = Some(Materials::collect(root, files));
            }
        }
    }

    pub(super) fn material_action(
        &mut self,
        id: EntityId,
        action: MaterialAction,
    ) -> Result<(), String> {
        let library = self.materials.as_ref().ok_or("未打开材质目录")?;
        match action {
            MaterialAction::ToggleColor => {
                self.material_color = self.highlighted_entity();
                Ok(())
            }
            MaterialAction::Pick => {
                let path = self
                    .state
                    .material(id)
                    .and_then(|m| library.resolve(&m.asset))
                    .map(str::to_owned);
                self.open_materials(Some(id), path);
                Ok(())
            }
            MaterialAction::Drop(path) => {
                if AssetKind::from_path(&path) != AssetKind::Material {
                    return Err(format!(
                        "实体 #{} · render.material.asset 只接受 .mat 材质",
                        id.raw()
                    ));
                }
                let reference = library.reference(&path)?;
                let preview = self.state.preview_material(&path)?;
                self.state
                    .bind_material(id, Some((&path, reference, &preview)))?;
                self.material_color = Some(id);
                Ok(())
            }
        }
    }

    pub(super) fn open_materials(&mut self, target: Option<EntityId>, path: Option<String>) {
        self.ensure_materials();
        let (Some(library), Some(assets)) = (&self.materials, &self.assets) else {
            return;
        };
        let mut picker = Picker {
            target,
            path: None,
            preview: None,
            query: String::new(),
            report: self.state.material_references(library, assets),
            error: None,
        };
        if let Some(path) = path.filter(|p| library.resolve(p).is_some()) {
            picker.choose(&self.state, path);
        }
        self.prompt = Some(Prompt::Materials(Box::new(picker)));
    }

    pub(super) fn reveal_material(&mut self, id: EntityId) {
        if self.state.material(id).is_none() {
            self.status = Some(format!("实体 #{} 的 render.material 已不存在", id.raw()));
            return;
        }
        self.state.select(Some(id));
        self.object_query.clear();
        self.field_query = "render.material".into();
        self.last_selection = None;
        self.reveal_material_field = true;
        self.status = Some(format!("已定位 #{} · render.material.asset", id.raw()));
    }

    pub(super) fn show_materials(&mut self, ctx: &egui::Context, mut picker: Box<Picker>) {
        let Some(library) = self.materials.as_ref() else {
            return;
        };
        let dialog = egui::Modal::new(egui::Id::new("material-picker"))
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
                self.open_materials(picker.target, picker.path);
                return;
            }
            Some(Action::Inspect(scene, id)) => {
                if scene == self.state.current_scene().unwrap_or_default() {
                    self.reveal_material(id);
                } else {
                    self.request_scene_selection(scene, Some(id));
                }
                ctx.request_repaint();
                return;
            }
            Some(action @ (Action::Apply | Action::Clear)) => {
                let Some(id) = picker.target else { return };
                let result = if matches!(action, Action::Clear) {
                    self.state.bind_material(id, None)
                } else {
                    let (Some(path), Some(Ok(preview))) = (&picker.path, &picker.preview) else {
                        return;
                    };
                    library
                        .reference(path)
                        .and_then(|r| self.state.bind_material(id, Some((path, r, preview))))
                };
                match result {
                    Ok(()) => {
                        self.material_color = Some(id);
                        self.status = Some(format!("已设置 #{} · render.material.asset", id.raw()));
                        ctx.request_repaint();
                        return;
                    }
                    Err(e) => picker.error = Some(e),
                }
            }
            None => {}
        }
        self.prompt = Some(Prompt::Materials(picker));
    }
}

impl Picker {
    fn choose(&mut self, state: &EditorState, path: String) {
        self.preview = Some(state.preview_material(&path));
        self.path = Some(path);
        self.error = None;
    }

    fn draw(&mut self, ui: &mut Ui, state: &EditorState, library: &Materials) -> Option<Action> {
        ui.set_width(690.);
        let mut action = None;
        let target = self.target.and_then(|id| state.material(id));
        ui.horizontal(|ui| {
            icon(ui, Icon::Material, BLUE);
            ui.label(
                RichText::new(if self.target.is_some() {
                    "选择材质"
                } else {
                    "材质引用"
                })
                .size(18.)
                .strong(),
            );
            if let Some(id) = self.target {
                let name = state
                    .world()
                    .key(id)
                    .map(|k| state.entity_row(id, k).name)
                    .unwrap_or_default();
                ui.add(
                    egui::Label::new(format!("#{} {name} · render.material.asset", id.raw()))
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
                ui.allocate_ui_with_layout(
                    vec2(248., 322.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(248.);
                        let filter = search(ui, &mut self.query, "搜索材质路径");
                        let query = self.query.trim().to_lowercase();
                        let paths: Vec<_> = library
                            .paths()
                            .filter(|p| query.is_empty() || p.to_lowercase().contains(&query))
                            .collect();
                        if paths.is_empty() {
                            ui.colored_label(MUTED, "没有匹配的 .mat 文件");
                        }
                        let mut list = egui::ScrollArea::vertical()
                            .id_salt("materials")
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
                                        egui::Button::new(filename(path))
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
                    self.details(ui, target, library);
                    if let Some(next) = self.usage(ui, state) {
                        action = Some(next);
                    }
                });
            },
        );
        if let Some(m) =
            target.filter(|m| !m.asset.is_empty() && library.resolve(&m.asset).is_none())
        {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("引用异常 · 文件缺失或未收录   {}", m.asset))
                        .color(AXES[0]),
                )
                .truncate(),
            )
            .on_hover_text(&m.asset);
        }
        if let Some(e) = &self.error {
            warning(ui, e);
        }
        ui.separator();
        ui.horizontal(|ui| {
            if tool(ui, Icon::Refresh, "刷新", INK, false).clicked() {
                action = Some(Action::Refresh);
            }
            if self.path.is_some() && tool(ui, Icon::Search, "查找异常", GOLD, false).clicked()
            {
                self.path = None;
                self.preview = None;
                self.error = None;
            }
            if target.is_some_and(|m| !m.asset.is_empty())
                && tool(ui, Icon::Close, "清除引用", GOLD, false).clicked()
            {
                action = Some(Action::Clear);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if target.is_some() {
                    let ready = self.preview.as_ref().is_some_and(Result::is_ok)
                        && self
                            .path
                            .as_deref()
                            .is_some_and(|p| library.reference(p).is_ok())
                        && self.error.is_none();
                    if ui
                        .add_enabled_ui(ready, |ui| {
                            tool(ui, Icon::Material, "应用材质", BLUE, true)
                        })
                        .inner
                        .clicked()
                    {
                        action = Some(Action::Apply);
                    }
                }
                if tool(
                    ui,
                    Icon::Close,
                    if target.is_some() { "取消" } else { "关闭" },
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

    fn details(&self, ui: &mut Ui, target: Option<&Material>, library: &Materials) {
        let Some(path) = &self.path else {
            ui.colored_label(MUTED, "从左侧选择材质，预览不会修改场景。");
            return;
        };
        ui.add(egui::Label::new(RichText::new(path).strong()).truncate())
            .on_hover_text(path);
        match library.reference(path) {
            Ok(reference) => {
                ui.add(egui::Label::new(RichText::new(reference).small().color(MUTED)).truncate())
                    .on_hover_text(reference);
            }
            Err(e) => warning(ui, &e),
        }
        match &self.preview {
            Some(Ok(m)) => {
                ui.horizontal(|ui| {
                    swatch(ui, m.base_color, "材质基色");
                    if let Some(t) = target {
                        swatch(
                            ui,
                            std::array::from_fn(|i| t.base_color[i] * m.base_color[i]),
                            "乘实体基色后",
                        );
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("金属度 {:.2}", m.metallic));
                            if let Some(t) = target.filter(|t| t.metallic_override) {
                                ui.colored_label(GOLD, format!("实体覆盖 {:.2}", t.metallic));
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(format!("粗糙度 {:.2}", m.roughness));
                            if let Some(t) = target.filter(|t| t.roughness_override) {
                                ui.colored_label(GOLD, format!("实体覆盖 {:.2}", t.roughness));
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
        ui.horizontal(|ui| {
            ui.strong(format!(
                "{} · {}",
                if self.path.is_some() {
                    "引用位置"
                } else {
                    "异常引用"
                },
                matches.len()
            ));
            ui.colored_label(MUTED, "场景草稿、其他场景与已收录预制体");
        });
        egui::ScrollArea::vertical()
            .id_salt(("usage", &self.path))
            .max_height(140.)
            .auto_shrink([false, true])
            .show_rows(
                ui,
                23.,
                matches.len() + self.report.errors.len(),
                |ui, range| {
                    for index in range {
                        if let Some(error) = self.report.errors.get(index) {
                            ui.allocate_ui(vec2(ui.available_width(), 23.), |ui| {
                                warning(ui, error)
                            });
                            continue;
                        }
                        let row = &matches[index - self.report.errors.len()];
                        let label = format!("{} · #{} {}", row.source, row.entity.raw(), row.name);
                        let hint = format!("{label}\nrender.material.asset\n{}", row.reference);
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
                            next = Some(Action::Inspect(row.source.clone(), row.entity));
                        }
                    }
                },
            );
        next
    }
}

fn warning(ui: &mut Ui, error: &str) {
    ui.add(egui::Label::new(RichText::new(error).color(AXES[0])).truncate())
        .on_hover_text(error);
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
