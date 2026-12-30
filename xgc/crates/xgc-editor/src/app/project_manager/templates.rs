//! 卡片用创建时的内建世界和游戏相机，展示脚本启动前的首帧。
//! 不打开磁盘工程，不执行 Lua，也不借用当前工程的模型、渲染参数或存档。
use super::*;
use eframe::{egui_wgpu, wgpu};
use xgc_render::{MeshCache, Renderer};

const SIZE: [u32; 2] = [320, 180];

struct Picture {
    texture: wgpu::Texture,
    handle: egui::TextureId,
}

// 内置模板不依赖工作工程。最多注册三张图，随编辑器的绘制设备一起释放。
#[derive(Default)]
pub(in crate::app) struct Gallery {
    images: [Option<Result<Picture, String>>; 3],
}

impl Template {
    pub(super) fn world(self) -> Result<World, String> {
        match self {
            Self::Empty => Ok(World::new()),
            Self::Demo => Ok(EditorState::demo().world),
            Self::Collect => collect::level(),
        }
    }

    pub(super) fn assets(self) -> &'static [(&'static str, &'static [u8])] {
        match self {
            Self::Collect => collect::ASSETS,
            _ => &[],
        }
    }

    fn controls(self) -> &'static str {
        match self {
            Self::Empty => "Add a camera and objects to begin.",
            Self::Demo => "Camera and plane. No movement controls.",
            Self::Collect => "WASD move   R return   E replay after win",
        }
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn prepare_template(&mut self, painter: &mut egui_wgpu::Renderer) {
        if self.immersive || !self.windows.visible(Tab::Projects) {
            return;
        }
        let (Some(view), Some(form)) = (&self.viewport, &self.windows.manager) else {
            return;
        };
        let template = form.template;
        let item = &mut self.windows.gallery.images[template as usize];
        if form.opening || form.browse.is_some() || item.is_some() {
            return;
        }
        let gpu = &view.context;
        *item = Some((|| {
            let world = template.world()?;
            let mut renderer = Renderer::new(MeshCache::new("."));
            renderer.apply_project_settings(gpu, Default::default(), Default::default());
            let (texture, handle) = Self::viewport_texture(gpu, painter, SIZE);
            if renderer
                .render_game(gpu, &texture, &world, &Default::default())
                .is_err()
            {
                painter.free_texture(&handle);
                return Err("Could not render the template camera.".into());
            }
            Ok(Picture { texture, handle })
        })());
    }

    #[cfg(test)]
    pub(in crate::app) fn template_pixels(&self) -> Option<Vec<u8>> {
        let template = self.windows.manager.as_ref()?.template;
        let picture = self.windows.gallery.images[template as usize]
            .as_ref()?
            .as_ref()
            .ok()?;
        self.viewport
            .as_ref()?
            .context
            .read_texture_rgba8(&picture.texture, SIZE[0], SIZE[1])
            .ok()
    }
}

impl ProjectManager {
    pub(super) fn form(&mut self, ui: &mut Ui, gallery: &mut Gallery) {
        let width = ui.available_width();
        // 两种模式使用同一个输入区 ID，切换到打开模式时不会在下一帧丢失文本焦点。
        if self.browse.is_none() && width >= 680. {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(if self.opening { width } else { width - 310. });
                    self.fields(ui);
                });
                if self.opening {
                    return;
                }
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    self.card(ui, gallery);
                });
            });
        } else {
            self.fields(ui);
            if !self.opening && self.browse.is_none() {
                ui.separator();
                self.card(ui, gallery);
            }
        }
    }

    fn card(&mut self, ui: &mut Ui, gallery: &mut Gallery) {
        ui.horizontal(|ui| {
            ui.strong("Template");
            ui.selectable_value(&mut self.template, Template::Empty, "Empty");
            ui.selectable_value(&mut self.template, Template::Demo, "Sample");
            ui.selectable_value(&mut self.template, Template::Collect, "Collect");
        });

        if ui.available_width() >= 415. {
            let size = (ui.available_width() - 282.).clamp(136., 220.);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(size);
                    self.picture(ui, gallery);
                });
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    self.details(ui);
                });
            });
        } else {
            self.picture(ui, gallery);
            self.details(ui);
        }
    }

    fn picture(&self, ui: &mut Ui, gallery: &mut Gallery) {
        let image = &mut gallery.images[self.template as usize];
        let height = (ui.available_width() * 9. / 16.).min(126.);
        let size = egui::vec2(height * 16. / 9., height);
        ui.vertical_centered(|ui| {
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
            ui.painter().rect_filled(rect, 3., FIELD);
            match image {
                Some(Ok(pic)) => {
                    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
                    ui.painter()
                        .image(pic.handle, rect, uv, egui::Color32::WHITE);
                    response.on_hover_text(format!(
                        "Game before Play  ·  {} × {}",
                        pic.texture.width(),
                        pic.texture.height()
                    ));
                    if self.template == Template::Empty {
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "No camera",
                            egui::TextStyle::Body.resolve(ui.style()),
                            MUTED,
                        );
                    }
                }
                Some(Err(message)) => {
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    child.colored_label(GOLD, message.as_str());
                    if child.button("Retry").clicked() {
                        *image = None;
                        ui.ctx().request_repaint();
                    }
                }
                None => {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Preparing preview",
                        egui::TextStyle::Body.resolve(ui.style()),
                        MUTED,
                    );
                    ui.ctx().request_repaint();
                }
            }
        });
    }
    fn details(&self, ui: &mut Ui) {
        let controls = ui.label(self.template.controls());
        if self.template == Template::Collect {
            controls.on_hover_text("Move Star objects to edit the route. Progress saves automatically. Press E after collecting all stars.");
        }
        ui.horizontal_wrapped(|ui| {
            if self.template.assets().is_empty() {
                ui.colored_label(MUTED, "No scripts");
            }
            for (i, &(file, _)) in self.template.assets().iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                ui.colored_label(INK, file);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(MUTED, "No native plugins");
            ui.separator();
            ui.colored_label(MUTED, "Edit controls in input.ron.");
        });
        ui.colored_label(GREEN, "Ctrl+P   Play / Stop");
    }
}
