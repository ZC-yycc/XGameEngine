//! 编辑时只把选中的发射器和世界变换交给粒子系统，不创建游戏宿主或推进关卡。
use super::{egui, theme::*, EditorApp, EditorState, EntityId};
use std::time::Duration;
use xgc_host::FixedStepClock;
use xgc_sim::{ParticleSystem, FIXED_DT};
use xgc_world::{GlobalTransform, ParticleEmitter, ParticleQuad, World};

pub(super) struct Preview {
    entity: EntityId,
    world: World,
    system: ParticleSystem,
    frame: u32,
    target: u32,
    timeline_end: u32,
    running: bool,
    clock: FixedStepClock,
    last: Option<f64>,
    last_pass: Option<u64>,
}

fn selected(state: &EditorState) -> Option<(EntityId, &ParticleEmitter, GlobalTransform)> {
    if state.is_playing() {
        return None;
    }
    let id = state.selected()?;
    let world = state.world();
    let key = world.key(id)?;
    Some((id, world.get(key)?, *world.get(key)?))
}

impl Preview {
    pub(super) fn is_selected(&self, state: &EditorState) -> bool {
        !state.is_playing() && state.selected() == Some(self.entity)
    }

    fn new(entity: EntityId, emitter: &ParticleEmitter, pose: GlobalTransform) -> Self {
        let mut world = World::new();
        // 独立世界不复用主世界的句柄，但发射器身份要和作者看到的一致。
        world.reserve_entity_ids(entity.raw());
        world.spawn((emitter.clone(), pose));
        Self {
            entity,
            world,
            system: ParticleSystem::new(),
            frame: 0,
            target: 0,
            timeline_end: 600,
            running: false,
            clock: FixedStepClock::new(FIXED_DT),
            last: None,
            last_pass: None,
        }
    }

    fn matches(&self, emitter: &ParticleEmitter, pose: GlobalTransform) -> bool {
        let Some((_, key)) = self.world.entity_keys().next() else {
            return false;
        };
        self.world.get(key) == Some(emitter) && self.world.get(key) == Some(&pose)
    }

    pub(super) fn seek(&mut self, frame: u32, running: bool) {
        if frame < self.frame {
            self.system.clear();
            self.frame = 0;
        }
        self.target = frame;
        self.running = running;
        self.clock.reset();
        self.last = None;
    }

    fn advance(&mut self, ctx: &egui::Context, blocked: bool) {
        if blocked {
            self.last = None;
            return;
        }
        // 检查器先画本帧计数，沉浸模式或参数提交后由视口补算。两处不能对同一预览重复追帧。
        let pass = ctx.cumulative_pass_nr();
        if self.last_pass.replace(pass) == Some(pass) {
            return;
        }
        let now = ctx.input(|i| i.time);
        if self.running && self.target == self.frame {
            let dt = (now - self.last.replace(now).unwrap_or(now)).clamp(0., 1.);
            let (steps, wait) = self.clock.advance(Duration::from_secs_f64(dt));
            self.target = self.target.saturating_add(steps);
            ctx.request_repaint_after(wait);
        }
        // 拖动进度或修改参数后分批追到指定帧。重算期间不用墙钟时间额外推进。
        for _ in self.frame..self.frame.saturating_add(12).min(self.target) {
            self.system.update(FIXED_DT, &self.world);
            self.frame += 1;
        }
        self.timeline_end = self.timeline_end.max(self.target);
        if self.frame < self.target || (self.running && self.last.is_none()) {
            ctx.request_repaint();
        }
    }

    pub(super) fn quads(&self) -> &[ParticleQuad] {
        self.system.quads()
    }

    fn bounds(&self, pose: GlobalTransform) -> ([f32; 3], [f32; 3]) {
        let mut min = pose.position;
        let mut max = pose.position;
        for quad in self.quads() {
            for i in 0..3 {
                min[i] = min[i].min(quad.position[i] - quad.size);
                max[i] = max[i].max(quad.position[i] + quad.size);
            }
        }
        (min, max)
    }
}

impl EditorApp<'_> {
    pub(super) fn advance_particles(&mut self, ctx: &egui::Context) {
        let Some(view) = self.particle_preview.as_mut() else {
            return;
        };
        let Some((_, emitter, pose)) = selected(&self.state).filter(|s| s.0 == view.entity) else {
            self.particle_preview = None;
            return;
        };
        if !view.matches(emitter, pose) {
            let mut next = Preview::new(view.entity, emitter, pose);
            next.timeline_end = view.timeline_end;
            next.seek(view.target, view.running);
            *view = next;
            ctx.request_repaint();
        }
        view.advance(ctx, self.prompt.is_some());
    }

    pub(super) fn particle_controls(&mut self, ui: &mut egui::Ui) {
        let Some((id, emitter, pose)) = selected(&self.state) else {
            return;
        };
        let view = &mut self.particle_preview;
        if view.as_ref().is_some_and(|p| p.entity != id) {
            *view = None;
        }
        let preview = || Preview::new(id, emitter, pose);
        ui.push_id(("particles", id), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                let (label, icon) = match view.as_ref() {
                    None => ("Preview", Icon::Play),
                    Some(p) if p.running => ("Freeze", Icon::Pause),
                    Some(_) => ("Resume", Icon::Play),
                };
                ui.allocate_ui(egui::vec2(90., 27.), |ui| {
                    ui.set_width(90.);
                    if tool(ui, icon, label, BLUE, false)
                        .on_hover_text("Simulate the selected emitter without scripts or physics")
                        .clicked()
                    {
                        let p = view.get_or_insert_with(preview);
                        p.seek(p.target, !p.running);
                    }
                });
                if ui
                    .button("Restart")
                    .on_hover_text("Replay from frame 0 with the same seed")
                    .clicked()
                {
                    view.get_or_insert_with(preview).seek(0, true);
                }
                if ui
                    .button("Tick")
                    .on_hover_text("Advance one fixed step and pause")
                    .clicked()
                {
                    let p = view.get_or_insert_with(preview);
                    p.seek(p.frame.saturating_add(1), false);
                }
                if ui
                    .add_enabled(view.is_some(), egui::Button::new("Reset"))
                    .clicked()
                {
                    *view = None;
                }
                if ui
                    .add_enabled(
                        view.as_ref().is_some_and(|p| !p.quads().is_empty()),
                        egui::Button::new("Frame"),
                    )
                    .on_hover_text("Frame live particles")
                    .clicked()
                {
                    if let Some(p) = view {
                        self.orbit.focus_bounds(&self.state,id, p.bounds(pose));
                    }
                }
            });
            ui.horizontal(|ui| {
                let mut target = view.as_ref().map_or(0, |p| p.target);
                ui.spacing_mut().slider_width = (ui.available_width() - 154.).max(64.);
                let end = view.as_ref().map_or(600, |p| p.timeline_end);
                if ui
                    .add(egui::Slider::new(&mut target, 0..=end).show_value(false))
                    .on_hover_text("Drag to seek and pause. The first 10 seconds are available immediately. Play to extend the range.")
                    .changed()
                {
                    view.get_or_insert_with(preview).seek(target, false);
                    ui.ctx().request_repaint();
                }
                let (frame, count) = view.as_mut().map_or((0, 0), |p| {
                    p.advance(ui.ctx(), self.prompt.is_some());
                    target = p.target;
                    (p.frame, p.quads().len())
                });
                ui.label(format!("{:.2} s", frame as f64 * f64::from(FIXED_DT)))
                    .on_hover_text(format!("Frame {frame} of {target}"));
                ui.colored_label(MUTED, format!("{count} live"))
                    .on_hover_text("Live particles");
            });
        });
    }
}
