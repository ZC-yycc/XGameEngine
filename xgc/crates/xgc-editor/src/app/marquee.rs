//! 从空白区域起拖，手柄和预览优先。拖动期间只画范围，释放时才读取一次当前姿态。
use super::{theme::*, EditorApp, EntityId};
use eframe::egui::{self, Pos2, Rect};
use std::collections::HashSet;

pub(super) struct Marquee {
    origin: Pos2,
    rect: Rect,
    revision: u64,
    view: xgc_render::Mat4,
    selection: Vec<EntityId>,
}

fn combine(
    mut previous: Vec<EntityId>,
    hits: Vec<EntityId>,
    mods: egui::Modifiers,
) -> Vec<EntityId> {
    let toggle = mods.command || mods.ctrl;
    if !toggle && !mods.shift {
        return hits;
    }
    let old: HashSet<_> = previous.iter().copied().collect();
    if toggle {
        let inside: HashSet<_> = hits.iter().copied().collect();
        previous.retain(|id| !inside.contains(id));
    }
    previous.extend(hits.into_iter().filter(|id| !old.contains(id)));
    previous
}

impl EditorApp<'_> {
    pub(super) fn box_select(
        &mut self,
        painter: &egui::Painter,
        res: &egui::Response,
        size: [u32; 2],
        drag_started: bool,
    ) {
        let rect = res.rect;
        let camera = self.orbit.view(size);
        let ctx = &res.ctx;
        let cancel = ctx.input(|i| {
            !i.focused
                || i.viewport().close_requested()
                || i.raw.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: egui::Key::Escape,
                            pressed: true,
                            ..
                        } | egui::Event::WindowFocused(false)
                    )
                })
        });
        if cancel
            || self.gizmo.is_some()
            || self.placement.is_some()
            || self.precise_open()
            || self.pending_name()
            || self.prompt.is_some()
            || self.windows.exporting()
            || ctx.memory(|m| m.any_popup_open())
        {
            self.marquee = None;
            return;
        }
        if drag_started {
            if let Some(origin) = ctx
                .input(|i| i.pointer.press_origin())
                .filter(|p| rect.contains(*p))
            {
                self.marquee = Some(Marquee {
                    origin,
                    rect,
                    revision: self.state.world().revision(),
                    view: camera.0,
                    selection: self.state.selection(),
                });
            }
        }
        let Some(drag) = self.marquee.take() else {
            return;
        };
        if drag.rect != rect
            || drag.view != camera.0
            || drag.revision != self.state.world().revision()
            || drag.selection != self.state.selection()
        {
            return;
        }
        let Some(cursor) = ctx.input(super::clicks::primary_pos) else {
            if ctx.input(|i| i.pointer.primary_down()) {
                self.marquee = Some(drag);
            }
            return;
        };
        let area = Rect::from_two_pos(drag.origin, rect.clamp(cursor));
        if ctx.input(|i| i.pointer.primary_down()) {
            painter.rect_filled(area, 0., BLUE.gamma_multiply(0.15));
            painter.rect_stroke(area, 0., egui::Stroke::new(1.5, BLUE));
            let label = "Select enclosed meshes    Shift add    Ctrl toggle    Esc cancel";
            let galley = painter.layout(
                label.into(),
                egui::FontId::proportional(13.),
                INK,
                (rect.width() - 26.).max(1.),
            );
            let origin = rect.left_top() + egui::vec2(7., 7.);
            painter.rect_filled(
                Rect::from_min_size(origin, galley.size() + egui::vec2(12., 8.)),
                3.,
                BASE,
            );
            painter.galley(origin + egui::vec2(6., 4.), galley, INK);
            self.marquee = Some(drag);
            return;
        }
        if !ctx.input(|i| i.pointer.primary_released()) || area.width() < 3. || area.height() < 3. {
            return;
        }
        let Some(viewport) = &mut self.viewport else {
            return;
        };
        let ndc = |point: Pos2| {
            let p = (point - rect.min) / rect.size();
            [2. * p.x - 1., 1. - 2. * p.y]
        };
        let min = ndc(area.left_bottom());
        let max = ndc(area.right_top());
        let result =
            viewport
                .renderer
                .enclosed_meshes(self.state.world(), camera, min, max, |id| {
                    self.tree.pickable(id)
                });
        match result {
            Ok(hits) => {
                let next = combine(drag.selection, hits, ctx.input(|i| i.modifiers));
                self.select_from_scene(next);
            }
            Err(_) => {
                self.status =
                    Some("Cannot read the mesh for box selection. Check project assets.".into())
            }
        }
        ctx.request_repaint();
    }
}
