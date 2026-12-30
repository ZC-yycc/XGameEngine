//! 时间轴预览只向 Scene 提供机位和独立粒子序列，不运行脚本、分发事件或接管游戏机位。
use super::{egui, EditorApp, Tab, Ui, Windows, GOLD, MUTED};
use crate::EditorState;
use std::time::Duration;
use xgc_base::EntityId;
use xgc_host::FixedStepClock;
use xgc_sim::{ParticleSystem, FIXED_DT};
use xgc_world::{
    Camera, CameraCut, Command, Component, ComponentData, Cutscene, CutsceneTracks, ParticleQuad,
    Value, World,
};
mod controls;

struct Preview {
    particles: ParticleSystem,
    next: u32,
    revision: u64,
    camera: Option<EntityId>,
    running: bool,
    last: Option<f64>,
    clock: FixedStepClock,
}

impl Preview {
    fn new(revision: u64) -> Self {
        Self {
            particles: ParticleSystem::new(),
            next: 0,
            revision,
            camera: None,
            running: false,
            last: None,
            clock: FixedStepClock::new(FIXED_DT),
        }
    }
    fn advance(&mut self, ui: &Ui, world: &World, c: &CutsceneTracks, frame: &mut u32) {
        if self.revision != world.revision() || *frame + 1 < self.next {
            *self = Self::new(world.revision());
        }
        if self.running
            && self.next == *frame + 1
            && ui.ctx().output(|o| o.num_completed_passes == 0)
        {
            let now = ui.input(|i| i.time);
            let elapsed = (now - self.last.replace(now).unwrap_or(now)).clamp(0., 1.);
            let (steps, wait) = self.clock.advance(Duration::from_secs_f64(elapsed));
            *frame = frame.saturating_add(steps).min(c.length - 1);
            self.running = *frame < c.length - 1;
            ui.ctx().request_repaint_after(wait);
        }
        for i in self.next..self.next.saturating_add(12).min(*frame + 1) {
            for burst in c.bursts.iter().filter(|k| k.frame == i) {
                self.particles
                    .request_burst(EntityId::from_raw(burst.emitter), burst.count);
            }
            self.particles.update(FIXED_DT, world);
            self.camera = c.camera_at(i);
            self.next += 1;
        }
        if self.next <= *frame || self.running && self.last.is_none() {
            ui.ctx().request_repaint();
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    owner: Option<(Option<String>, EntityId)>,
    frame: u32,
    preview: Option<Box<Preview>>,
    controls: controls::Controls,
    error: Option<String>,
}

impl Windows {
    pub(in crate::app) fn timeline_image(
        &self,
        state: &EditorState,
    ) -> Option<(EntityId, &[ParticleQuad])> {
        if !self.visible(Tab::Timeline) || state.is_playing() {
            return None;
        }
        let p = self.timeline.preview.as_ref()?;
        let (scene, id) = self.timeline.owner.as_ref()?;
        if scene.as_deref() != state.current_scene()
            || state.selected() != Some(*id)
            || p.revision != state.world().revision()
        {
            return None;
        }
        Some((p.camera?, p.particles.quads()))
    }
}

impl EditorApp<'_> {
    pub(super) fn timeline_panel(&mut self, ui: &mut Ui) {
        let panel = &mut self.windows.timeline;
        if self.state.is_playing() {
            panel.preview = None;
            ui.colored_label(MUTED, "Stop Play to edit the timeline.");
            return;
        }
        if self.hud.is_some() {
            panel.preview = None;
            ui.colored_label(MUTED, "Exit HUD editing to preview a timeline.");
            return;
        }
        let world = self.state.world();
        let owner = self
            .state
            .selected()
            .map(|id| (self.state.current_scene().map(str::to_owned), id));
        if panel.owner != owner {
            *panel = Panel {
                owner,
                ..Default::default()
            };
        }
        let Some((_, id)) = panel.owner.as_ref() else {
            ui.colored_label(
                MUTED,
                "Select one scene object to create or edit its timeline.",
            );
            return;
        };
        let id = *id;
        let Some(key) = world.key(id) else {
            panel.preview = None;
            return;
        };
        let Some(clip) = world.get::<Cutscene>(key) else {
            panel.preview = None;
            let camera = world.active_camera();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(camera.is_some(), egui::Button::new("Create Timeline"))
                    .clicked()
                {
                    let data = CutsceneTracks {
                        length: 180,
                        cameras: vec![CameraCut {
                            frame: 0,
                            camera: camera.unwrap().0.raw(),
                        }],
                        bursts: vec![],
                        events: vec![],
                    };
                    let component = ComponentData::from_component(&Cutscene {
                        tracks: data.encode(),
                    });
                    self.status = self
                        .state
                        .apply_command(Command::AddComponent {
                            entity: id,
                            component,
                        })
                        .err();
                    ui.ctx().request_repaint();
                }
                if camera.is_none() {
                    ui.colored_label(GOLD, "Add an active camera with a world transform.");
                } else {
                    ui.colored_label(
                        MUTED,
                        format!("Use the active camera for the first shot on #{}", id.raw()),
                    );
                }
            });
            return;
        };
        let mut c = if clip.tracks.is_empty() {
            CutsceneTracks {
                length: 180,
                cameras: vec![],
                bursts: vec![],
                events: vec![],
            }
        } else {
            match CutsceneTracks::parse(&clip.tracks) {
                Ok(c) => c,
                Err(e) => {
                    panel.preview = None;
                    ui.colored_label(GOLD, format!("{e}. Check tracks in Inspector."));
                    return;
                }
            }
        };
        panel.frame = panel.frame.min(c.length.saturating_sub(1));
        let mut edit = false;
        let mut status = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.push_id(id, |ui| {
                    let error = c.validate(world).err();
                    if error.is_some() {
                        panel.preview = None;
                    }
                    status = Some(panel.transport(ui, &c, world, id, error.is_none()));
                    edit = panel.controls.draw(
                        ui,
                        &mut c,
                        &mut panel.frame,
                        world,
                        &mut panel.preview,
                    );
                    if let Some(e) = error.as_ref().or(panel.error.as_ref()) {
                        ui.colored_label(GOLD, e);
                    }
                });
            });
        if edit {
            panel.error = self
                .state
                .edit_field(id, Cutscene::ID.0, "tracks", Value::String(c.encode()))
                .err();
            ui.ctx().request_repaint();
        }
        if let Some(p) = &mut panel.preview {
            if c.validate(self.state.world()).is_ok() && panel.error.is_none() {
                p.advance(ui, self.state.world(), &c, &mut panel.frame);
            } else {
                panel.preview = None;
            }
        }
        if let Some((painter, at)) = status {
            let (title, color) = if let Some(p) = &panel.preview {
                (
                    format!(
                        "Scene preview   Frame {}   {} live",
                        p.next.saturating_sub(1),
                        p.particles.quads().len()
                    ),
                    GOLD,
                )
            } else {
                ("Preview never triggers game events.".to_owned(), MUTED)
            };
            painter.text(
                at,
                egui::Align2::LEFT_CENTER,
                title,
                egui::FontId::proportional(13.),
                color,
            );
        }
        if panel.preview.is_some() {
            if self.windows.maximized() {
                if self.viewport.is_none() {
                    return;
                }
                if self
                    .viewport
                    .as_ref()
                    .is_some_and(|v| v.size != self.game.size)
                {
                    ui.ctx().request_repaint();
                    return;
                }
                if let Err(e) = self.render_viewport() {
                    ui.colored_label(GOLD, e);
                } else if let Some(rect) =
                    xgc_host::window::fit_viewport(ui.available_rect_before_wrap(), self.game.size)
                {
                    let id = self.viewport.as_ref().unwrap().id;
                    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
                    ui.painter().image(id, rect, uv, egui::Color32::WHITE);
                }
            } else if !self.game.scene_visible && ui.button("Show Scene").clicked() {
                self.game.show_scene();
            }
        }
    }
}

impl Panel {
    fn transport(
        &mut self,
        ui: &mut Ui,
        c: &CutsceneTracks,
        world: &World,
        id: EntityId,
        valid: bool,
    ) -> (egui::Painter, egui::Pos2) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.strong(format!("#{}", id.raw()));
            ui.add_enabled_ui(valid, |ui| {
                let label = match &self.preview {
                    None => "Preview",
                    Some(p) if p.running => "Freeze",
                    _ => "Resume",
                };
                if ui.button(label).clicked() {
                    let p = self
                        .preview
                        .get_or_insert_with(|| Box::new(Preview::new(world.revision())));
                    p.running = !p.running;
                    p.last = None;
                    if p.running && self.frame >= c.length - 1 {
                        self.frame = 0;
                        **p = Preview::new(world.revision());
                        p.running = true;
                    }
                }
                if ui.button("Replay").clicked() {
                    self.frame = 0;
                    let mut p = Preview::new(world.revision());
                    p.running = true;
                    self.preview = Some(Box::new(p));
                }
                if ui
                    .add_enabled(self.preview.is_some(), egui::Button::new("Skip"))
                    .on_hover_text("Go to the last frame without firing events")
                    .clicked()
                {
                    self.frame = c.length - 1;
                    if let Some(p) = &mut self.preview {
                        p.running = false;
                    }
                }
                if ui
                    .add_enabled(self.preview.is_some(), egui::Button::new("End Preview"))
                    .clicked()
                {
                    self.preview = None;
                }
            });
            // 先预留状态栏，再按本轮手势实际算到的帧绘制，避免先显示上一帧的计数。
            let (rect, r) = ui.allocate_exact_size(egui::vec2(244., 22.), egui::Sense::hover());
            r.on_hover_text("Game scripts and events are disabled");
            (ui.painter_at(rect), rect.left_center())
        })
        .inner
    }
}
