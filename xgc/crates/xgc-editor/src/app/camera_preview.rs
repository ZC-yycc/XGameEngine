//! 相机取景在独立的场景目标中绘制，不共享编辑机位的高亮、时序历史或鼠标手势。
mod frustum;
#[cfg(test)]
mod tests;

use super::{
    egui, egui_wgpu, navigation::Orbit, theme::*, wgpu, EditorApp, EditorState, EntityId, Renderer,
    DEFAULT_UI_VIEWPORT,
};
use egui::{pos2, vec2, Align, Layout, Rect, Ui};
use xgc_render::{camera_projection, Mat4};
use xgc_world::{Camera, GlobalTransform, World};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Aspect {
    #[default]
    Game,
    Classic,
    Square,
    Portrait,
}

impl Aspect {
    fn size(self) -> [u32; 2] {
        match self {
            Self::Game => DEFAULT_UI_VIEWPORT,
            Self::Classic => [960, 720],
            Self::Square => [720, 720],
            Self::Portrait => [720, 1280],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Game => "Game 16:9",
            Self::Classic => "4:3",
            Self::Square => "1:1",
            Self::Portrait => "9:16",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Lens {
    view: (Mat4, [f32; 3]),
    near: f32,
    far: f32,
}

impl Lens {
    fn read(world: &World, id: EntityId, [w, h]: [u32; 2]) -> Result<Self, &'static str> {
        let key = world.key(id).ok_or("Camera removed")?;
        let camera = world.get::<Camera>(key).ok_or("Camera removed")?;
        let pose = world
            .get::<GlobalTransform>(key)
            .ok_or("Missing world transform")?;
        if !(camera.fov_y_deg > 0. && camera.fov_y_deg < 180.) {
            return Err("Vertical FOV must be between 0° and 180°");
        }
        if !camera.near.is_finite() || camera.near <= 0. {
            return Err("Near plane must be positive");
        }
        let near = camera.near.max(0.0001);
        if !camera.far.is_finite() || camera.far <= near {
            return Err("Far plane must be beyond the near plane");
        }
        let view = camera_projection(camera, pose, w, h);
        if !view.0.iter().all(|x| x.is_finite()) || xgc_render::invert(view.0).is_none() {
            return Err("Invalid camera projection");
        }
        Ok(Self {
            view,
            near,
            far: camera.far,
        })
    }

    fn forward(self) -> [f32; 3] {
        [self.view.0[3], self.view.0[7], self.view.0[11]]
    }
}

pub(super) fn checked_view(
    world: &World,
    id: EntityId,
    size: [u32; 2],
) -> Result<(Mat4, [f32; 3]), &'static str> {
    Lens::read(world, id, size).map(|lens| lens.view)
}

struct Picture {
    renderer: Renderer,
    texture: wgpu::Texture,
    handle: egui::TextureId,
    size: [u32; 2],
    id: EntityId,
    lens: Lens,
    revision: u64,
    environment: xgc_world::SceneEnvironment,
    error: Option<String>,
}

#[derive(Default)]
pub(super) struct Preview {
    pinned: Option<EntityId>,
    hidden: Option<EntityId>,
    aspect: Aspect,
    picture: Option<Picture>,
    stale: bool,
}

impl Preview {
    pub(super) fn reset(&mut self) {
        self.pinned = None;
        self.hidden = None;
        self.aspect = Aspect::Game;
        self.invalidate();
    }

    pub(super) fn invalidate(&mut self) {
        // 只有下一次取得 egui 渲染器后才能释放注册的纹理。
        self.stale = true;
    }

    fn target(&self, state: &EditorState) -> Option<EntityId> {
        if state.is_playing() {
            return None;
        }
        self.pinned
            .or_else(|| state.selected().filter(|id| Some(*id) != self.hidden))
    }

    pub(super) fn inspector(
        &mut self,
        ui: &mut Ui,
        state: &EditorState,
        id: EntityId,
        orbit: &mut Orbit,
        frustum: &mut bool,
    ) {
        let world = state.world();
        let lens = match Lens::read(world, id, self.aspect.size()) {
            Ok(lens) => lens,
            Err(reason) => {
                ui.colored_label(GOLD, reason);
                return;
            }
        };
        let active = world
            .key(id)
            .and_then(|k| world.get::<Camera>(k))
            .is_some_and(|c| c.active);
        let status = match world.active_camera() {
            _ if !active => "Inactive".into(),
            Some((game, ..)) if game == id => "Game camera".into(),
            Some((game, ..)) => format!("Game uses #{game}"),
            None => "No active camera".into(),
        };
        ui.horizontal(|ui| {
            let visible = self.target(state) == Some(id);
            if tool(ui, Icon::Camera, "Camera Preview", BLUE, visible)
                .on_hover_text("Preview framing without running scripts or drawing the HUD")
                .clicked()
            {
                self.hidden = visible.then_some(id);
                self.pinned = None;
            }
            if tool(ui, Icon::Focus, "Show Frustum", MUTED, false)
                .on_hover_text("View the camera from behind. Press Home to reset the view.")
                .clicked()
            {
                self.hidden = None;
                if self.pinned != Some(id) {
                    self.pinned = None;
                }
                *frustum = true;
                orbit.inspect_camera(lens.view.1, lens.forward());
            }
            ui.add(egui::Label::new(egui::RichText::new(&status).color(MUTED)).truncate())
                .on_hover_text(format!(
                    "{status}. The game uses the lowest active camera ID with a world transform."
                ));
        });
    }

    pub(super) fn bounds(&self, canvas: Rect) -> Option<Rect> {
        let size = self.picture.as_ref()?.size;
        if canvas.width() < 300. || canvas.height() < 154. {
            return None;
        }
        let width = (canvas.width() * 0.37)
            .clamp(274., 400.)
            .min(canvas.width() - 20.);
        let height = (width * size[1] as f32 / size[0] as f32).min(canvas.height() * 0.48);
        Some(Rect::from_min_size(
            canvas.max - vec2(width + 10., height + 43.),
            vec2(width, height + 33.),
        ))
    }
}

impl EditorApp<'_> {
    pub(super) fn prepare_camera_preview(&mut self, painter: &mut egui_wgpu::Renderer) {
        let Some(v) = &self.viewport else { return };
        let world = self
            .gizmo
            .as_ref()
            .map_or_else(|| self.state.world(), |drag| &drag.world);
        let preview = &mut self.camera_preview;
        if !self.state.is_playing() {
            if self.state.selected() != preview.hidden {
                preview.hidden = None;
            }
            preview.pinned = preview.pinned.filter(|id| {
                world
                    .key(*id)
                    .and_then(|k| world.get::<Camera>(k))
                    .is_some()
            });
        }
        let size = preview.aspect.size();
        let target = preview
            .target(&self.state)
            .and_then(|id| Lens::read(world, id, size).ok().map(|lens| (id, lens)));
        let mut cached = preview.picture.take();
        if std::mem::take(&mut preview.stale) || target.is_none() {
            if let Some(old) = cached.take() {
                painter.free_texture(&old.handle);
            }
        }
        let Some((id, lens)) = target else { return };
        let revision = world.revision();
        let gpu = &v.context;
        let mut picture = if let Some(mut old) = cached {
            if old.size == size
                && old.revision == revision
                && old.id == id
                && old.lens == lens
                && &old.environment == world.environment()
            {
                self.camera_preview.picture = Some(old);
                return;
            }
            if old.size != size {
                painter.free_texture(&old.handle);
                (old.texture, old.handle) = Self::viewport_texture(gpu, painter, size);
                old.size = size;
            }
            old.id = id;
            old.lens = lens;
            old.revision = revision;
            old.environment.clone_from(world.environment());
            old
        } else {
            let (texture, handle) = Self::viewport_texture(gpu, painter, size);
            Picture {
                renderer: self.project_renderer(gpu),
                texture,
                handle,
                size,
                id,
                lens,
                revision,
                environment: world.environment().clone(),
                error: None,
            }
        };
        // 每次重绘从新机位起算，不能把上一个镜头的历史像素带入画面。
        picture.renderer.reset_taa_history();
        picture.error = picture
            .renderer
            .render_view(
                gpu,
                world,
                xgc_render::SceneView::new(&picture.texture, lens.view),
            )
            .err()
            .map(|e| e.to_string());
        self.camera_preview.picture = Some(picture);
    }

    pub(super) fn paint_camera_preview(&mut self, ui: &mut Ui, rect: Rect) {
        let preview = &mut self.camera_preview;
        let Some(pic) = &preview.picture else { return };
        let id = pic.id;
        let Some(key) = self.state.world().key(id) else {
            return;
        };
        let title = self.state.entity_row(id, key).name;
        let mut overlay = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("camera-preview")
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        overlay.set_clip_rect(ui.clip_rect().intersect(rect.expand(1.)));
        // 先让整块面板接住按下和拖动，子控件随后覆盖自己的命中区。边缘留白也不能转动场景。
        overlay.interact(
            rect,
            overlay.id().with("panel"),
            egui::Sense::click_and_drag(),
        );
        let panel = overlay.painter();
        panel.rect_filled(rect, 4., FIELD);
        let body = Rect::from_min_max(rect.min + vec2(1., 32.), rect.max - vec2(1., 1.));
        if let Some(error) = &pic.error {
            panel.text(
                body.center(),
                egui::Align2::CENTER_CENTER,
                "Preview failed",
                egui::FontId::proportional(13.),
                GOLD,
            );
            overlay
                .interact(
                    body,
                    overlay.id().with("error"),
                    egui::Sense::click_and_drag(),
                )
                .on_hover_text(error);
        } else if let Some(image) = xgc_host::window::fit_viewport(body, pic.size) {
            panel.image(
                pic.handle,
                image,
                Rect::from_min_max(egui::Pos2::ZERO, pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        }
        let select = overlay
            .interact(
                body,
                overlay.id().with("image"),
                egui::Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("Locate #{id} {title}"))
            .clicked();
        let top = Rect::from_min_size(rect.min, vec2(rect.width(), 32.));
        overlay.painter().rect_filled(
            top,
            egui::Rounding {
                nw: 4.,
                ne: 4.,
                ..Default::default()
            },
            BAR,
        );
        overlay
            .painter()
            .rect_stroke(rect, 4., egui::Stroke::new(1., BORDER));
        let mut row = overlay.new_child(
            egui::UiBuilder::new()
                .max_rect(top.shrink2(vec2(4., 0.)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        row.spacing_mut().item_spacing.x = 3.;
        icon(&mut row, Icon::Camera, BLUE);
        let title_width = (row.available_width() - 162.).max(40.);
        row.add_sized(vec2(title_width, 26.), egui::Label::new(&title).truncate())
            .on_hover_text(format!("#{id} {title}"));
        egui::ComboBox::from_id_salt("preview-aspect")
            .width(92.)
            .selected_text(preview.aspect.label())
            .show_ui(&mut row, |ui| {
                for a in [
                    Aspect::Game,
                    Aspect::Classic,
                    Aspect::Square,
                    Aspect::Portrait,
                ] {
                    ui.selectable_value(&mut preview.aspect, a, a.label());
                }
            })
            .response
            .on_hover_text(
                "Preview aspect ratio. Keeps vertical FOV and leaves the project unchanged.",
            );
        let pinned = preview.pinned == Some(id);
        if tool(&mut row, Icon::Pin, "", INK, pinned)
            .on_hover_text(if pinned { "Unpin" } else { "Pin" })
            .clicked()
        {
            preview.pinned = (!pinned).then_some(id);
        }
        if tool(&mut row, Icon::Close, "", MUTED, false)
            .on_hover_text("Close Preview")
            .clicked()
        {
            preview.pinned = None;
            preview.hidden = self.state.selected();
        }
        if select {
            self.reveal_object(id);
        }
    }
}
