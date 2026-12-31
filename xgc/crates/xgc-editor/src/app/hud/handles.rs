//! 手柄命中在屏幕空间完成，位移始终从按下位置换算成画布像素。松手前只修改临时快照。
use super::*;
use crate::hud_ops::{hit, Handle, View};
use crate::workspace_input::Drag as PointerDrag;
use egui::{emath::RectTransform, CursorIcon, PointerButton, Stroke, Vec2};

#[cfg(test)]
mod tests;

pub(super) fn transform(image: Rect, size: [u32; 2]) -> RectTransform {
    RectTransform::from_to(
        Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, size[1] as f32)),
        image,
    )
}

fn anchors(parent: Rect, e: &UiElement) -> [Pos2; 2] {
    [e.anchor_min, e.anchor_max].map(|v| parent.min + parent.size() * Vec2::from(v))
}

fn grips(target: Rect, parent: Rect, e: &UiElement, anchor_mode: bool) -> Vec<(Pos2, Handle)> {
    if anchor_mode {
        let [a, b] = anchors(parent, e);
        if a == b {
            return vec![(a, Handle::AnchorPair)];
        }
        return vec![(a, Handle::AnchorMin), (b, Handle::AnchorMax)];
    }
    let mut result = Vec::with_capacity(8);
    for x in [-1, 0, 1] {
        for y in [-1, 0, 1] {
            match (x, y) {
                (0, 0) => continue,
                (0, _) if target.width() < 14. => continue,
                (_, 0) if target.height() < 14. => continue,
                _ => {}
            }
            // 手柄放在框外，避免缩小后压住行首和行尾的字形。
            let outward = if x == 0 {
                vec2(0., y as f32)
            } else {
                vec2(x as f32, 0.)
            };
            result.push((
                target.center() + target.size() * vec2(x as f32, y as f32) * 0.5 + outward * 3.,
                Handle::Edge([x, y]),
            ));
        }
    }
    result
}

impl Canvas {
    fn pick(
        &self,
        tree: &UiLayoutTree,
        world: &World,
        id: EntityId,
        image: Rect,
        pos: Pos2,
    ) -> Option<(EntityId, Handle)> {
        let to = transform(image, self.size);
        let r = to.transform_rect(rect(tree.get(id)?.rect));
        let parent = to.transform_rect(rect(tree.parent_rect(id)?));
        let e = element(world, id)?;
        if let Some((_, kind)) = grips(r, parent, e, self.anchors)
            .into_iter()
            .filter(|(p, _)| p.distance(pos) < if self.anchors { 7. } else { 5. })
            .min_by(|a, b| a.0.distance_sq(pos).total_cmp(&b.0.distance_sq(pos)))
        {
            return Some((id, kind));
        }
        if !image.contains(pos) {
            return None;
        }
        // 小字号控件有时放不下中点手柄，沿边仍能调整单轴尺寸，中心留给移动。
        if !self.anchors && r.expand(3.).contains(pos) {
            let edge = |v: f32, min: f32, max: f32| {
                let reach = ((max - min) * 0.2).min(3.);
                if (v - min).abs() <= reach {
                    -1
                } else if (v - max).abs() <= reach {
                    1
                } else {
                    0
                }
            };
            let side = [
                edge(pos.x, r.left(), r.right()),
                edge(pos.y, r.top(), r.bottom()),
            ];
            if side != [0, 0] {
                return Some((id, Handle::Edge(side)));
            }
        }
        hit(tree, world, (to.inverse() * pos).into()).map(|entity| (entity, Handle::Move))
    }

    pub(super) fn interact(
        &mut self,
        response: &egui::Response,
        state: &mut EditorState,
        tree: &UiLayoutTree,
        id: EntityId,
        image: Rect,
    ) -> Result<Option<EntityId>, String> {
        let ctx = &response.ctx;
        let button = PointerButton::Primary;
        let view = View {
            image: [image.left(), image.top(), image.width(), image.height()],
            size: self.size,
        };
        if ctx.input(crate::app::clicks::interrupted)
            || self
                .drag
                .as_ref()
                .is_some_and(|d| !d.current(state) || !d.same_view(view))
        {
            self.drag = None;
            return Ok(None);
        }
        let world = state.world();
        if let Some(p) = response.hover_pos() {
            if let Some((_, handle)) = self.pick(tree, world, id, image, p) {
                ctx.set_cursor_icon(match handle {
                    Handle::Edge([0, _]) => CursorIcon::ResizeVertical,
                    Handle::Edge([_, 0]) => CursorIcon::ResizeHorizontal,
                    Handle::Edge([x, y]) if x == y => CursorIcon::ResizeNwSe,
                    Handle::Edge(_) => CursorIcon::ResizeNeSw,
                    _ => CursorIcon::Move,
                });
            }
        }
        // 只按主键释放事件提交，不能使用本帧最后一次悬停位置。
        if let Some(drag) = &mut self.drag {
            match ctx.input(crate::app::clicks::drag) {
                PointerDrag::Held => {
                    if let Some(point) = response.interact_pointer_pos() {
                        if !drag.update(point.into()) {
                            self.drag = None;
                        }
                    }
                }
                PointerDrag::Release(point) if response.drag_stopped_by(button) => {
                    if let Some(drag) = self.drag.take() {
                        drag.finish(state, point)?;
                    }
                    ctx.request_repaint();
                }
                _ => {
                    self.drag = None;
                    ctx.request_repaint();
                }
            }
            return Ok(None);
        }
        if response.clicked_by(button) {
            return Ok(ctx
                .input(crate::app::clicks::release)
                .filter(|p| response.interact_rect.contains(*p))
                .and_then(|p| self.pick(tree, world, id, image, p))
                .map(|(target, _)| target)
                .filter(|target| *target != id));
        }
        if response.drag_started_by(button) {
            let Some(origin) = ctx.input(|i| i.pointer.press_origin()) else {
                return Ok(None);
            };
            let Some((target, mut handle)) = self.pick(tree, world, id, image, origin) else {
                return Ok(None);
            };
            if target != id {
                // 改选与移动分开，防止按住上层子项时误改原选择或遮挡对象。
                return Ok(Some(target));
            }
            if handle == Handle::AnchorPair && ctx.input(|i| i.modifiers.shift) {
                handle = Handle::AnchorMax;
            }
            let mut drag = Drag::begin(state, tree, handle, origin.into(), view)?;
            if let Some(point) = response.interact_pointer_pos() {
                if drag.update(point.into()) {
                    self.drag = Some(drag);
                }
            }
        }
        Ok(None)
    }

    pub(super) fn handles(
        &self,
        p: &egui::Painter,
        tree: &UiLayoutTree,
        world: &World,
        id: EntityId,
        image: Rect,
    ) {
        let (Some(layout), Some(parent), Some(e)) =
            (tree.get(id), tree.parent_rect(id), element(world, id))
        else {
            return;
        };
        let to = transform(image, self.size);
        let target = to.transform_rect(rect(layout.rect));
        let parent = to.transform_rect(rect(parent));
        if !target.is_finite() || !target.is_positive() {
            return;
        }
        let color = if geometry_issue(layout, self.size).is_some() {
            GOLD
        } else {
            BLUE
        };
        if self.anchors {
            p.rect_stroke(parent, 0., Stroke::new(1., INK));
            let [a, b] = anchors(parent, e);
            // 辅助线止于选框最近的边，避免从标题上斜穿过去。
            for anchor in [a, b] {
                let stop = target.clamp(anchor);
                let corner = pos2(anchor.x, stop.y);
                p.line_segment([anchor, corner], Stroke::new(1., GOLD));
                p.line_segment([corner, stop], Stroke::new(1., GOLD));
                if a == b {
                    break;
                }
            }
            if a != b {
                p.rect_stroke(Rect::from_two_pos(a, b), 0., Stroke::new(1., GOLD));
            }
        }
        p.rect_stroke(target.expand(1.), 0., Stroke::new(1.5, color));
        for (point, kind) in grips(target, parent, e, self.anchors) {
            if matches!(kind, Handle::Edge(_)) {
                let handle = Rect::from_center_size(point, Vec2::splat(5.));
                p.rect_filled(handle, 1., INK);
                p.rect_stroke(handle, 1., Stroke::new(1.2, BLUE));
            } else {
                p.circle(point, 5., GOLD, Stroke::new(1.5, BASE));
            }
        }
    }
}
