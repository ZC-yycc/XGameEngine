//! 手柄命中在屏幕空间完成，位移始终从按下位置换算成画布像素。松手前只修改临时快照。
use super::*;
use egui::{emath::RectTransform, CursorIcon, PointerButton, Stroke, Vec2};
use xgc_world::Command;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Handle {
    Move,
    Edge([i8; 2]),
    AnchorMin,
    AnchorMax,
    AnchorPair,
}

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

fn hit(tree: &UiLayoutTree, world: &World, pos: Pos2) -> Option<EntityId> {
    // 和渲染器一样只看有布局的对象，后绘制的实体在重叠区域优先。
    tree.resolved()
        .filter_map(|(key, l)| {
            (world.has::<UiLayout>(key)
                && l.visible
                && rect(l.rect).intersect(rect(l.clip)).contains(pos))
            .then(|| world.entity(key))?
        })
        .last()
}

pub(super) struct Drag {
    id: EntityId,
    revision: u64,
    origin: Pos2,
    image: Rect,
    handle: Handle,
    parent: Rect,
    initial: UiElement,
    initial_size: Vec2,
    pub(super) preview: World,
}

impl Drag {
    pub(super) fn current(&self, state: &EditorState) -> bool {
        state.selected() == Some(self.id)
            && state.world().revision() == self.revision
            && !state.is_playing()
    }

    fn update(&mut self, pos: Pos2, size: [u32; 2]) {
        let Some(k) = self.preview.key(self.id) else {
            return;
        };
        let Some(e) = self.preview.get_mut::<UiElement>(k) else {
            return;
        };
        let delta = ((pos - self.origin) * vec2(size[0] as f32, size[1] as f32)
            / self.image.size())
        .round();
        let base = &self.initial;
        for i in 0..2 {
            let (mut min, mut max) = (base.offset_min[i], base.offset_max[i]);
            let (mut a, mut b) = (base.anchor_min[i], base.anchor_max[i]);
            let span = self.parent.size()[i];
            match self.handle {
                Handle::Move => {
                    min += delta[i];
                    max += delta[i];
                }
                Handle::Edge(edge) => match edge[i] {
                    -1 => min += delta[i].min(self.initial_size[i] - 1.),
                    1 => max += delta[i].max(1. - self.initial_size[i]),
                    _ => {}
                },
                kind if span > 0. && delta[i] != 0. => {
                    // 抵消锚点在父框上的位移，当前画幅不跳动，其他画幅按新锚点求解。
                    let snap = |v: f32| {
                        [0., 0.5, 1.]
                            .into_iter()
                            .find(|n| (v - n).abs() * span <= 3.)
                            .unwrap_or(v)
                            .clamp(0., 1.)
                    };
                    let step = delta[i] / span;
                    match kind {
                        Handle::AnchorMin => a = snap(a + step).min(b),
                        Handle::AnchorMax => b = snap(b + step).max(a),
                        _ => {
                            a = snap(a + step);
                            b = a;
                        }
                    }
                    min += (base.anchor_min[i] - a) * span;
                    max += (base.anchor_max[i] - b) * span;
                }
                _ => {}
            }
            e.offset_min[i] = min;
            e.offset_max[i] = max;
            e.anchor_min[i] = a;
            e.anchor_max[i] = b;
        }
    }

    fn commit(self, state: &mut EditorState) -> Result<(), String> {
        if !self.current(state) {
            return Ok(());
        }
        let Some(next) = element(&self.preview, self.id) else {
            return Ok(());
        };
        let mut commands = Vec::new();
        for name in ["anchor_min", "anchor_max", "offset_min", "offset_max"] {
            let Some(value) = next.get_field(name) else {
                continue;
            };
            if self.initial.get_field(name).as_ref() != Some(&value) {
                commands.push(Command::SetField {
                    entity: self.id,
                    component: UiElement::ID,
                    field: name.into(),
                    value,
                });
            }
        }
        if !commands.is_empty() {
            let plan = state.world().plan(commands);
            state.apply_edit_plan(&plan)?;
        }
        Ok(())
    }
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
        hit(tree, world, to.inverse() * pos).map(|entity| (entity, Handle::Move))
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
        if !ctx.input(|i| i.focused)
            || self
                .drag
                .as_ref()
                .is_some_and(|d| !d.current(state) || d.image != image)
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
        if response.clicked_by(button) {
            return Ok(response
                .interact_pointer_pos()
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
            let mut preview = world.empty_with_same_components();
            preview.restore_snapshot(&world.snapshot())?;
            self.drag = Some(Drag {
                id,
                origin,
                handle,
                image,
                revision: world.revision(),
                preview,
                initial: element(world, id).unwrap().clone(),
                parent: rect(tree.parent_rect(id).unwrap()),
                initial_size: rect(tree.get(id).unwrap().rect).size(),
            });
        }
        if let Some(drag) = &mut self.drag {
            if let Some(point) = response.interact_pointer_pos() {
                drag.update(point, self.size);
            }
            if response.drag_stopped_by(button) {
                if let Some(drag) = self.drag.take() {
                    drag.commit(state)?;
                }
                ctx.request_repaint();
            } else if !ctx.input(|i| i.pointer.primary_down()) {
                self.drag = None;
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
        let color = if inspector::geometry_issue(layout, self.size).is_some() {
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
