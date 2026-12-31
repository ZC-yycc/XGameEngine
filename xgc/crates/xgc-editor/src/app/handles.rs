//! 手柄只在松手时写回编辑世界。拖动预览不占历史，取消也不会截掉重做分支。
mod shape;
use super::{egui, personal::Tools, theme, EditorApp, EntityId, GizmoMode};
use crate::gizmo::Drag;
use crate::transform_ops::drag::{Gizmo, TransformDrag};
use xgc_world::{GlobalTransform, Transform};

#[derive(Default, Clone, Copy)]
pub(super) struct Coordinates {
    local: bool,
    center: bool,
}

impl Coordinates {
    fn local(self, mode: GizmoMode) -> bool {
        self.local || mode == GizmoMode::Scale
    }

    pub fn controls(&mut self, ui: &mut egui::Ui, mode: GizmoMode) {
        let origin = if self.center { "Center" } else { "Pivot" };
        if ui
            .selectable_label(self.center, origin)
            .on_hover_text("Use branch bounds or the object pivot. Without a mesh, use the pivot.")
            .clicked()
        {
            self.center = !self.center;
        }
        let locked = mode == GizmoMode::Scale;
        if ui
            .add_enabled(
                !locked,
                egui::SelectableLabel::new(
                    self.local(mode),
                    if self.local(mode) { "Local" } else { "World" },
                ),
            )
            .on_hover_text("Switch between world axes and the object's rotated axes")
            .on_disabled_hover_text(
                "Scale uses local axes. Drag the center diamond to scale uniformly.",
            )
            .clicked()
        {
            self.local = !self.local;
        }
    }
}

impl Drag {
    fn feedback(&self, tools: &Tools) -> String {
        let space = if self.preview.shape().local {
            "Local"
        } else {
            "World"
        };
        let axis = self.handle.axis.map_or("XYZ", |i| ["X", "Y", "Z"][i]);
        let (value, step) = match self.preview.shape().mode {
            GizmoMode::Translate => (
                format!("{:+.3} m", self.preview.applied()),
                format!("{} m", tools.grid),
            ),
            GizmoMode::Rotate => (
                format!("{:+.2}°", self.preview.applied()),
                format!("{}°", tools.angle_step),
            ),
            GizmoMode::Scale => (
                format!("{:.2}×", self.preview.applied() + 1.),
                format!("{}×", tools.scale_step),
            ),
        };
        format!(
            "{space} {axis}    {value}    Snap {}    Esc to cancel",
            if tools.snap { &step } else { "off" }
        )
    }
}

impl EditorApp<'_> {
    pub(super) fn update_drag(&mut self, ctx: &egui::Context) {
        let Some(drag) = self.gizmo.as_mut() else {
            return;
        };
        let (cancel, released_at, cursor) = ctx.input(|i| {
            let canceled = !i.focused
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
                });
            // 松键后的悬停、另一键和新手势都不能改写本次松键的落点。
            let release = i.raw.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } => Some(*pos),
                _ => None,
            });
            (
                canceled || !i.pointer.primary_down() && release.is_none(),
                release.map(Into::into),
                i.pointer.interact_pos().map(Into::into),
            )
        });
        if cancel
            || !drag.preview.current(&self.state)
            || self.prompt.is_some()
            || self.hud.is_some()
            || self.placement.is_some()
            || self.windows.maximized()
        {
            // 工具栏在本帧稍后才处理快捷键，不能让同一次 Esc 又清掉选择或关闭窗口。
            ctx.input_mut(|i| i.consume_key(i.modifiers, egui::Key::Escape));
            self.status = Some("Transform canceled".into());
            self.gizmo = None;
            ctx.request_repaint();
            return;
        }
        let step = self.tools.snap.then_some(match drag.preview.shape().mode {
            GizmoMode::Translate => self.tools.grid,
            GizmoMode::Rotate => self.tools.angle_step,
            GizmoMode::Scale => self.tools.scale_step,
        });
        if let Err(error) = drag.update(cursor, released_at, step) {
            self.status = Some(error);
            self.gizmo = None;
            ctx.request_repaint();
            return;
        }
        if released_at.is_some() {
            if let Err(error) = self.gizmo.take().unwrap().preview.commit(&mut self.state) {
                self.status = Some(error);
            }
            ctx.request_repaint();
        }
    }

    fn handle_shape(
        &mut self,
        entity: EntityId,
        start: GlobalTransform,
        rect: egui::Rect,
        view: xgc_render::Mat4,
    ) -> Option<Gizmo> {
        let center = if self.coordinates.center {
            let ids = self.tree.branch(&self.state, entity);
            let bounds = self
                .viewport
                .as_mut()?
                .renderer
                .selection_bounds(self.state.world(), &ids);
            match bounds {
                Ok(Some(b)) => b.center(),
                Ok(None) => start.position,
                Err(_) => {
                    self.status =
                        Some("Cannot measure selection bounds. Switch to Pivot to edit.".into());
                    return None;
                }
            }
        } else {
            start.position
        };
        let mode = self.gizmo_mode;
        let length = self.orbit.handle_length(view, center, rect.height());
        Some(Gizmo::new(
            mode,
            self.coordinates.local,
            start,
            center,
            length,
        ))
    }

    pub(super) fn paint_gizmo(
        &mut self,
        painter: &egui::Painter,
        rect: egui::Rect,
        response: &egui::Response,
        size: [u32; 2],
    ) {
        let ctx = &response.ctx;
        self.update_drag(ctx);
        let Some(entity) = self.state.selected() else {
            return;
        };
        let view = self.orbit.view(size).0;
        let mut hint = None;
        if self.gizmo.is_none() {
            let world = self.state.world();
            let Some(key) = world.key(entity) else { return };
            let Some(&original) = world.get::<Transform>(key) else {
                return;
            };
            let start = world
                .get::<GlobalTransform>(key)
                .copied()
                .unwrap_or_else(|| GlobalTransform::from_local(&original));
            let Some(shape) = self.handle_shape(entity, start, rect, view) else {
                return;
            };
            let pressed = response.drag_started_by(egui::PointerButton::Primary);
            let pointer = if pressed {
                ctx.input(|i| i.pointer.press_origin())
            } else {
                response.hover_pos()
            };
            let picked = shape.paint(painter, rect, view, pointer, None);
            if let (Some(handle), Some(last)) = (picked, pointer) {
                if pressed {
                    let preview =
                        match TransformDrag::begin(&self.state, entity, shape, handle.axis) {
                            Ok(preview) => preview,
                            Err(error) => {
                                self.status = Some(error);
                                return;
                            }
                        };
                    self.status = None;
                    self.gizmo = Some(Drag {
                        preview,
                        handle,
                        last: last.into(),
                    });
                    self.update_drag(ctx);
                    ctx.request_repaint();
                } else {
                    let name = handle.axis.map_or("XYZ", |i| ["X", "Y", "Z"][i]);
                    let action = match self.gizmo_mode {
                        GizmoMode::Translate => "Move",
                        GizmoMode::Rotate => "Rotate",
                        GizmoMode::Scale if handle.axis.is_none() => "Scale uniformly",
                        GizmoMode::Scale => "Scale",
                    };
                    hint = Some(format!("{action}   {name}"));
                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                }
            }
        } else if let Some(drag) = &self.gizmo {
            let mut shape = drag.preview.shape();
            if shape.mode == GizmoMode::Translate {
                let axis = shape.axes[drag.handle.axis.unwrap()];
                for (c, d) in shape.center.iter_mut().zip(axis) {
                    *c += d * drag.preview.applied();
                }
            }
            shape.paint(painter, rect, view, None, Some(drag.handle));
        }
        if let Some(drag) = &self.gizmo {
            hint = Some(drag.feedback(&self.tools));
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if let Some(hint) = hint {
            let galley = painter.layout(
                hint,
                egui::FontId::proportional(14.),
                theme::INK,
                (rect.width() - 32.).max(24.),
            );
            let pos = rect.center_top() + egui::vec2(-galley.size().x * 0.5, 14.);
            painter.rect_filled(
                egui::Rect::from_min_size(pos, galley.size()).expand2(egui::vec2(9., 5.)),
                4.,
                theme::BASE,
            );
            painter.galley(pos, galley, theme::INK);
        }
    }
}
