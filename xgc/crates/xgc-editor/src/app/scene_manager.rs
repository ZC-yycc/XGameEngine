//! 发布顺序与入口独立编辑。确认前仅持有目录副本，始终保留当前场景草稿。
use super::{
    scene_prompt::{line_input, Prompt},
    theme::*,
    EditorApp,
};
use eframe::egui::{self, RichText, Ui};
use xgc_base::path::normalize_project_relative;
use xgc_store::SceneCatalog;

pub(super) struct SceneManager {
    catalog: SceneCatalog,
    add: String,
    focus: bool,
    error: Option<String>,
}

impl EditorApp<'_> {
    pub(super) fn request_scene_manager(&mut self) {
        let Some(project) = self.state.project.as_ref() else {
            return;
        };
        let mut catalog = project.manifest().scene_catalog.clone();
        for key in catalog
            .build_order
            .iter_mut()
            .chain(std::iter::once(&mut catalog.entry_scene))
        {
            *key = normalize_project_relative(key).expect("已校验的场景登记");
        }
        self.prompt = Some(Prompt::Scenes(Box::new(SceneManager {
            catalog,
            add: String::new(),
            focus: true,
            error: None,
        })));
    }

    pub(super) fn show_scene_manager(
        &mut self,
        ctx: &egui::Context,
        mut manager: Box<SceneManager>,
    ) {
        let mut save = false;
        let mut cancel = false;
        let dialog = egui::Modal::new(egui::Id::new("scene-manager"))
            .backdrop_color(egui::Color32::from_black_alpha(145))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(20.))
            .show(ctx, |ui| {
                ui.set_width(686.);
                ui.spacing_mut().item_spacing.y = 8.;
                ui.horizontal(|ui| {
                    icon(ui, Icon::Layers, GOLD);
                    ui.label(RichText::new("场景管理").strong().size(18.).color(INK));
                    ui.add(
                        egui::Label::new(
                            RichText::new(self.state.project_name().unwrap_or_default())
                                .color(MUTED),
                        )
                        .truncate(),
                    );
                });
                ui.label("打开工程时加载入口场景。构建顺序从 0 开始，调整顺序不会改变入口。");
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height((ctx.screen_rect().height() - 360.).max(110.))
                    .id_salt("order")
                    .show(ui, |ui| manager.list(ui));
                ui.separator();
                ui.strong("新建场景");
                line_input(
                    ui,
                    &mut manager.add,
                    "可选，输入场景名，例如 通关画面",
                    std::mem::take(&mut manager.focus),
                );
                ui.colored_label(
                    MUTED,
                    "新场景保存在 scenes 下并追加到构建顺序。保存后点页签打开，当前草稿不变。",
                );
                if let Some(err) = &manager.error {
                    ui.add(egui::Label::new(RichText::new(err).color(AXES[0])).wrap());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if manager.add.trim().is_empty() {
                        "保存设置"
                    } else {
                        "保存并添加"
                    };
                    save = tool(ui, Icon::Save, label, INK, true).clicked();
                    cancel = tool(ui, Icon::Close, "取消", MUTED, false).clicked();
                });
            });
        if cancel || dialog.should_close() {
            return;
        }
        if save && !self.state.is_playing() {
            let Some(project) = self.state.project.as_mut() else {
                return;
            };
            let add = (!manager.add.trim().is_empty()).then_some(manager.add.as_str());
            let catalog = &manager.catalog;
            match project.edit_scenes(&catalog.entry_scene, &catalog.build_order, add) {
                Ok(()) => {
                    self.status = Some(if let Some(name) = add {
                        format!("已添加场景 {name}，可从页签打开")
                    } else {
                        "已保存入口与构建顺序".into()
                    });
                    return;
                }
                Err(err) => manager.error = Some(err.to_string()),
            }
        }
        self.prompt = Some(Prompt::Scenes(manager));
    }
}

impl SceneManager {
    fn list(&mut self, ui: &mut Ui) {
        let mut rows = self.catalog.build_order.clone();
        let listed = rows.len();
        rows.extend(
            self.catalog
                .files
                .iter()
                .filter(|f| !self.catalog.build_order.contains(&f.scene))
                .map(|f| f.scene.clone()),
        );
        for (i, scene) in rows.into_iter().enumerate() {
            ui.push_id(&scene, |ui| {
                ui.horizontal(|ui| {
                    let included = i < listed;
                    let index = if included {
                        i.to_string()
                    } else {
                        "—".into()
                    };
                    ui.add_sized(
                        [30., 24.],
                        egui::Label::new(RichText::new(index).color(MUTED)),
                    );
                    let path = self
                        .catalog
                        .files
                        .iter()
                        .find(|f| f.scene == scene)
                        .expect("已登记场景");
                    ui.allocate_ui(egui::vec2(ui.available_width() - 280., 25.), |ui| {
                        ui.add(egui::Label::new(RichText::new(&scene).color(INK)).truncate())
                            .on_hover_text(&path.world);
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let order = &mut self.catalog.build_order;
                        if included {
                            if ui
                                .button("移出顺序")
                                .on_hover_text("保留场景文件和登记")
                                .clicked()
                            {
                                order.remove(i);
                            }
                            if ui
                                .add_enabled(i + 1 < listed, egui::Button::new("下移"))
                                .clicked()
                            {
                                order.swap(i, i + 1);
                            }
                            if ui.add_enabled(i > 0, egui::Button::new("上移")).clicked() {
                                order.swap(i, i - 1);
                            }
                        } else if ui.button("加入顺序").clicked() {
                            order.push(scene.clone());
                        }
                        if self.catalog.entry_scene == scene {
                            ui.colored_label(GREEN, "启动入口");
                        } else if ui.button("设为入口").clicked() {
                            self.catalog.entry_scene = scene.clone();
                        }
                    });
                });
            });
        }
    }
}
