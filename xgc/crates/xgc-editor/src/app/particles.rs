//! 粒子预览控件只转发操作和刷新时机。
use super::{egui, theme::*, EditorApp};
use crate::particle_ops::{selected, Preview, INITIAL_END};
use xgc_sim::FIXED_DT;

fn advance(ctx: &egui::Context, view: &mut Preview, blocked: bool) {
    // 同一帧内布局可执行多次，用首轮序号作为帧标识。
    let frame_id = ctx
        .cumulative_pass_nr()
        .saturating_sub(ctx.output(|o| o.num_completed_passes as u64));
    if let Some(wait) = view.advance(frame_id, ctx.input(|i| i.time), blocked) {
        ctx.request_repaint_after(wait);
    }
}

impl EditorApp<'_> {
    pub(super) fn advance_particles(&mut self, ctx: &egui::Context) {
        if Preview::sync(&mut self.particle_preview, &self.state) {
            ctx.request_repaint();
        }
        if let Some(view) = &mut self.particle_preview {
            advance(ctx, view, self.prompt.is_some());
        }
    }

    pub(super) fn particle_controls(&mut self, ui: &mut egui::Ui) {
        let Some((id, emitter, pose)) = selected(&self.state) else {
            return;
        };
        let view = &mut self.particle_preview;
        if view.as_ref().is_some_and(|p| !p.is_selected(&self.state)) {
            *view = None;
        }
        let preview = || Preview::new(&self.state, id, emitter, pose);
        ui.push_id(("particles", id), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                let (label, icon) = match view.as_ref() {
                    None => ("Preview", Icon::Play),
                    Some(p) if p.running() => ("Freeze", Icon::Pause),
                    Some(_) => ("Resume", Icon::Play),
                };
                ui.allocate_ui(egui::vec2(90., 27.), |ui| {
                    ui.set_width(90.);
                    if tool(ui, icon, label, BLUE, false)
                        .on_hover_text("Simulate the selected emitter without scripts or physics")
                        .clicked()
                    {
                        let p = view.get_or_insert_with(preview);
                        p.seek(p.target(), !p.running());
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
                    p.seek(p.frame().saturating_add(1), false);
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
                let mut target = view.as_ref().map_or(0, |p| p.target());
                ui.spacing_mut().slider_width = (ui.available_width() - 154.).max(64.);
                let end = view.as_ref().map_or(INITIAL_END, |p| p.timeline_end());
                if ui
                    .add(egui::Slider::new(&mut target, 0..=end).show_value(false))
                    .on_hover_text("Drag to seek and pause. The first 10 seconds are available immediately. Play to extend the range.")
                    .changed()
                {
                    view.get_or_insert_with(preview).seek(target, false);
                    ui.ctx().request_repaint();
                }
                let (frame, count) = view.as_mut().map_or((0, 0), |p| {
                    advance(ui.ctx(), p, self.prompt.is_some());
                    target = p.target();
                    (p.frame(), p.quads().len())
                });
                ui.label(format!("{:.2} s", frame as f64 * f64::from(FIXED_DT)))
                    .on_hover_text(format!("Frame {frame} of {target}"));
                ui.colored_label(MUTED, format!("{count} live"))
                    .on_hover_text("Live particles");
            });
        });
    }
}
