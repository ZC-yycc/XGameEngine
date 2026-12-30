//! 页签、常驻面板标题和底部入口共用拖动。落点只在拖动时绘制，不拦截其他手势。
use super::{panels::Placement, Change, EditorApp, Tab, Windows, Zone, ACTIVE, BLUE, INK, PANEL};
use crate::app::game::{Dock, ViewDrag};
use eframe::egui::{self, vec2, Align2, Context, DragAndDrop, Rect, Response, Ui};

impl Tab {
    pub(super) fn resident(self) -> bool {
        matches!(
            self,
            Tab::Hierarchy | Tab::Inspector | Tab::Log | Tab::Assets
        )
    }
}

impl Windows {
    pub(in crate::app) fn inspector_title(&self) -> impl FnOnce(&mut Ui) {
        let title = if self.visible(Tab::Inspector) {
            "Components"
        } else {
            "Inspector"
        };
        self.panel_title(Tab::Inspector, title)
    }

    pub(in crate::app) fn panel_title(
        &self,
        tab: Tab,
        label: &'static str,
    ) -> impl FnOnce(&mut Ui) {
        let active = self.home(tab) && !self.maximized();
        move |ui| {
            if active {
                let title = egui::RichText::new(label).strong();
                let handle = ui.add(
                    egui::Label::new(title)
                        .selectable(false)
                        .sense(egui::Sense::drag()),
                );
                handle.dnd_set_drag_payload(tab);
                handle.on_hover_text("Drag to a tab or a highlighted dock");
            } else {
                ui.strong(label);
            }
        }
    }

    pub(in crate::app) fn panel_handle(&self, response: Response, tab: Tab) -> Response {
        if self.maximized() {
            return response;
        }
        let handle = response.interact(egui::Sense::drag());
        crate::app::clicks::title_drag(&handle, tab);
        handle.on_hover_text("Drag to a tab or a highlighted dock")
    }
}

impl EditorApp<'_> {
    // 同一帧的各停靠区必须看到同一份布局，尤其不能在松开鼠标的那一帧画两次同一页。
    pub(in crate::app) fn begin_windows(&mut self, ctx: &Context) {
        match self.windows.change.take() {
            Some(Change::Place(tab, zone, anchor)) => {
                self.windows.groups.place(tab, zone, anchor);
                self.windows.zoom = None;
            }
            Some(Change::Zoom(tab)) => self.windows.zoom = tab,
            Some(Change::Home(tab)) => self.place_panel(ctx, tab, Placement::Home),
            Some(Change::View(dock, game)) if self.game.dock != Dock::Closed && !self.immersive => {
                self.game.dock = dock;
                self.game.active = game;
                self.game.release_focus(ctx);
            }
            Some(Change::View(..)) | None => {}
        }
        let width = ctx.screen_rect().width();
        self.windows.compact = width < 1000. || (width < 1280. && self.windows.groups.both_sides());
    }

    pub(in crate::app) fn view_targets(&mut self, ctx: &Context, bounds: Rect) {
        let Some(drag) = DragAndDrop::payload::<ViewDrag>(ctx) else {
            return;
        };
        if self.immersive
            || self.prompt.is_some()
            || !ctx.input(|i| i.focused)
            || self.hud.is_some()
            || self.game.dock == Dock::Closed
        {
            DragAndDrop::clear_payload(ctx);
            return;
        }
        let Some(pos) = ctx.pointer_interact_pos() else {
            return;
        };
        let side = self.game.split_axis(bounds, true);
        let vertical = self.game.split_axis(bounds, false);
        let game = drag.0;
        let split = self.game.scene_visible && self.game.image.is_some();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("viewport-drops"),
        ));
        // 落点以被拖动的标题命名，停靠状态统一记录 Game 在哪一边。
        let left = bounds.left_center() + vec2(63., 0.);
        let right = bounds.right_center() - vec2(63., 0.);
        let above = bounds.center_top() + vec2(0., 25.);
        let below = bounds.center_bottom() - vec2(0., 25.);
        let size = vec2(122., 46.);
        let corner =
            vertical.is_some() && (pos.y < bounds.top() + 48. || pos.y > bounds.bottom() - 48.);
        for (center, dock, caption) in [
            (
                left,
                if game { Dock::Left } else { Dock::Right },
                if game { "Game Left" } else { "Scene Left" },
            ),
            (
                right,
                if game { Dock::Right } else { Dock::Left },
                if game { "Game Right" } else { "Scene Right" },
            ),
            (
                above,
                if game { Dock::Top } else { Dock::Bottom },
                if game { "Game Above" } else { "Scene Above" },
            ),
            (
                below,
                if game { Dock::Bottom } else { Dock::Top },
                if game { "Game Below" } else { "Scene Below" },
            ),
        ] {
            let horizontal = dock.side_by_side();
            let axis = usize::from(!horizontal);
            let first = game == dock.game_first();
            let cut = if horizontal { side } else { vertical };
            let Some((at, _)) = cut else {
                continue;
            };
            if split && self.game.dock == dock {
                continue;
            }
            let rect = Rect::from_center_size(center, size);
            let edge = if first {
                pos[axis] - bounds.min[axis]
            } else {
                bounds.max[axis] - pos[axis]
            };
            let active = rect.contains(pos)
                || bounds.contains(pos)
                    && if horizontal {
                        !corner && edge < 46.
                    } else {
                        edge < 48.
                    };
            let mut preview = bounds;
            if first {
                preview.max[axis] = at - 3.;
            } else {
                preview.min[axis] = at + 3.;
            }
            if active {
                self.drop_view(ctx, &painter, preview, dock, game);
            }
            target(&painter, rect, caption, active);
        }
        if split {
            let rect = Rect::from_center_size(bounds.center(), size);
            let active = rect.contains(pos);
            if active {
                self.drop_view(ctx, &painter, bounds, Dock::Tabs, game);
            }
            target(&painter, rect, "Join Tabs", active);
        }
    }

    fn drop_view(
        &mut self,
        ctx: &Context,
        painter: &egui::Painter,
        preview: Rect,
        dock: Dock,
        game: bool,
    ) {
        painter.rect_filled(preview, 0., BLUE.gamma_multiply(0.28));
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        if ctx.input(|i| i.pointer.primary_released()) {
            self.windows.change = Some(Change::View(dock, game));
            DragAndDrop::clear_payload(ctx);
            ctx.request_repaint();
        }
    }

    pub(in crate::app) fn panel_targets(&mut self, ctx: &Context, bounds: Rect) {
        let Some(tab) = DragAndDrop::payload::<Tab>(ctx) else {
            return;
        };
        if self.windows.maximized()
            || self.immersive
            || self.prompt.is_some()
            || self.windows.change.is_some()
            || !ctx.input(|i| i.focused)
        {
            DragAndDrop::clear_payload(ctx);
            return;
        }
        let Some(pos) = ctx.pointer_interact_pos() else {
            return;
        };
        let owner = self.windows.groups.owner(*tab);
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("panel-drops"),
        ));
        let right = bounds.right_center() - vec2(63., 0.);
        let bottom = bounds.center_bottom() - vec2(0., 25.);
        // 已经停靠的常驻面板仍可从左缘回到原位。上段单独留给左侧工具区。
        let home = tab.resident() && owner.is_some();
        let split = if home && owner != Some(Zone::Left) && !self.windows.compact {
            bounds.top() + bounds.height() * 0.38
        } else if home {
            bounds.top()
        } else {
            bounds.bottom()
        };
        let mut left = Rect::from_min_max(bounds.left_top(), bounds.left_bottom() + vec2(46., 0.));
        let mut restore = left;
        left.max.y = split;
        restore.min.y = split;
        for (center, label, zone) in [
            (right, "Dock Right", Some(Zone::Right)),
            (bottom, "Dock Bottom", Some(Zone::Bottom)),
            (left.center() + vec2(40., 0.), "Dock Left", Some(Zone::Left)),
            (restore.center() + vec2(40., 0.), "Home", None),
        ] {
            if owner == zone
                || (zone.is_none() && !home)
                || (matches!(zone, Some(Zone::Right | Zone::Left)) && self.windows.compact)
            {
                continue;
            }
            let rect = Rect::from_center_size(center, vec2(122., 46.));
            let strip = match zone {
                Some(Zone::Right) => {
                    Rect::from_min_max(bounds.right_top() - vec2(46., 0.), bounds.right_bottom())
                }
                Some(Zone::Bottom) => {
                    Rect::from_min_max(bounds.left_bottom() - vec2(0., 48.), bounds.right_bottom())
                }
                Some(Zone::Left) => left,
                None => restore,
            };
            let active = rect.contains(pos)
                || (strip.contains(pos)
                    && (zone != Some(Zone::Left) || pos.y < split)
                    && (zone == Some(Zone::Bottom) || pos.y < bounds.bottom() - 48.));
            if active {
                painter.rect_filled(strip, 0., BLUE.gamma_multiply(0.28));
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            target(&painter, rect, label, active);
            if active && ctx.input(|i| i.pointer.primary_released()) {
                DragAndDrop::clear_payload(ctx);
                self.windows.change = Some(match zone {
                    Some(target) => Change::Place(*tab, target, None),
                    None => Change::Home(*tab),
                });
                ctx.request_repaint();
            }
        }
    }
}

fn target(painter: &egui::Painter, rect: Rect, label: &str, active: bool) {
    painter.rect_filled(rect, 4., if active { ACTIVE } else { PANEL });
    painter.rect_stroke(
        rect,
        4.,
        egui::Stroke::new(if active { 2. } else { 1. }, BLUE),
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(13.),
        INK,
    );
}
