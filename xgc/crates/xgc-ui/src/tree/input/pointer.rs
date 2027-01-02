use super::{
    body, Action, ButtonChange, Clicks, Drag, Hit, MouseButton, Part, WidgetId, WidgetTree,
};
use crate::layout::Damage;

#[derive(Clone, Copy)]
struct Release {
    point: [f32; 2],
    seconds: f64,
    click: bool,
    dest: Option<(WidgetId, WidgetId, [f32; 2])>,
}
#[derive(Clone, Copy)]
pub(super) struct Press {
    end: Option<Release>,
    pub hit: Hit,
    origin: [f32; 2],
    crossed: bool,
    dragging: bool,
}

fn pixel(point: [f32; 2]) -> Option<[u32; 2]> {
    point
        .iter()
        .all(|v| v.is_finite() && *v >= 0.)
        .then(|| point.map(|v| v as u32))
}

impl WidgetTree {
    fn pointer_hit(&self, point: [f32; 2]) -> Option<Hit> {
        let hit = self.hit_test(pixel(point)?)?;
        self.available(hit.widget).then_some(hit)
    }

    pub fn captured(&self) -> Option<Hit> {
        self.input
            .capture
            .filter(|p| p.end.is_none())
            .map(|p| p.hit)
    }
    pub fn dragging(&self) -> Option<WidgetId> {
        self.input
            .capture
            .filter(|p| p.dragging && p.end.is_none())
            .map(|p| p.hit.widget)
    }

    pub fn cancel_pointer(&mut self) {
        self.input.clicks = Clicks::default();
        if let Some(press) = self.input.capture.take() {
            self.input.interrupted = true;
            self.queue(press.hit.widget, Damage::PAINT);
            self.send(press.hit, Action::Cancel);
        }
    }

    /// 输入点和命中区域均是客户区物理像素。拖动及双击的距离阈值使用逻辑单位。
    pub fn press(&mut self, button: MouseButton, point: [f32; 2]) -> bool {
        if self.input.paused {
            return false;
        }
        if self.input.capture.is_some() {
            self.cancel_pointer();
            return true;
        }
        self.update_hover(pixel(point));
        self.input.clicks.advance();
        let Some(hit) = self.pointer_hit(point) else {
            return self.close_popup();
        };
        let handled = self.send(hit, Action::Down { button, point });
        if button != MouseButton::Left || handled {
            return handled || self.popup().is_some();
        }
        // 可拖动的数值输入仍须正常获得文字焦点，编辑中只允许拖选文字。
        if hit.part == Part::Body
            && (self.role(hit.widget) == Some(super::Role::Text)
                || !self.binding(hit.widget).is_some_and(|b| b.draggable))
        {
            self.set_focus(self.focusable(hit.widget).then_some(hit.widget));
            self.point_field(hit.widget, point, false);
        }
        self.input.capture = Some(Press {
            end: None,
            hit,
            origin: point,
            crossed: false,
            dragging: false,
        });
        self.queue(hit.widget, Damage::PAINT);
        true
    }

    fn drag_threshold(&mut self, point: [f32; 2]) {
        let Some(mut p) = self.input.capture else {
            return;
        };
        let d = (point[0] - p.origin[0]).hypot(point[1] - p.origin[1]);
        if p.end.is_none() && !p.crossed && d >= 4. * self.input_scale() {
            p.crossed = true;
            p.dragging = p.hit.part == Part::Body
                && self.binding(p.hit.widget).is_some_and(|b| b.draggable)
                && !(self.draft().is_some() && self.focused() == Some(p.hit.widget));
            self.input.capture = Some(p);
            if p.dragging {
                self.send(p.hit, Action::DragStart);
            }
        }
    }

    pub fn pointer_moved(&mut self, point: [f32; 2]) -> bool {
        if point.iter().any(|v| !v.is_finite()) {
            self.cancel_pointer();
            self.update_hover(None);
            return true;
        }
        self.update_hover(pixel(point));
        self.drag_threshold(point);
        if let Some(target) = self.captured().or_else(|| self.pointer_hit(point)) {
            let handled = self.send(target, Action::Move(point));
            if !handled && self.captured().is_some() && target.part == Part::Body {
                self.point_field(target.widget, point, true);
            }
            return handled || self.captured().is_some() || self.popup().is_some();
        }
        self.popup().is_some()
    }

    pub fn wheel(&mut self, point: [f32; 2], delta: [f32; 2]) -> bool {
        if self.menu_wheel(delta[1]) {
            return true;
        }
        self.pointer_hit(point)
            .is_some_and(|h| self.send(h, Action::Scroll(delta)))
            || self.popup().is_some()
    }

    fn receiver(&self, point: [f32; 2]) -> Option<WidgetId> {
        let hit = self.pointer_hit(point)?;
        if hit.part != Part::Body {
            return None;
        }
        let mut id = hit.widget;
        loop {
            if self.binding(id).is_some_and(|b| b.accepts_drop) {
                return Some(id);
            }
            if id == self.scope() {
                return None;
            }
            id = self.parent(id).ok()??;
        }
    }

    fn deliver(&mut self, id: WidgetId, source: WidgetId, point: [f32; 2]) -> bool {
        self.available(id)
            && self.binding(id).is_some_and(|b| b.accepts_drop)
            && self.send(body(id), Action::Drop { source, point })
    }

    /// 在松手处冻结已显示的目标。之后的悬停不改落点，同批的取消仍有优先权。
    pub fn release(
        &mut self,
        button: MouseButton,
        point: [f32; 2],
        seconds: f64,
        other: Option<(&WidgetTree, [f32; 2])>,
    ) -> bool {
        self.update_hover(pixel(point));
        if self.input.capture.is_none() {
            if button != MouseButton::Left {
                if let Some(h) = self.pointer_hit(point) {
                    return self.send(h, Action::Up { button, point }) || self.popup().is_some();
                }
            }
            return self.popup().is_some();
        }
        let change = if button == MouseButton::Left {
            ButtonChange::PrimaryUp(point)
        } else {
            ButtonChange::Other
        };
        if self.pending().is_some()
            || !seconds.is_finite()
            || !matches!(
                Drag::resolve(self.input.paused, false, [change].into_iter()),
                Drag::Release(_)
            )
        {
            self.cancel_pointer();
            return true;
        }
        self.drag_threshold(point);
        let press = self.input.capture.unwrap();
        let click = !press.crossed && other.is_none() && self.pointer_hit(point) == Some(press.hit);
        let dest = if press.dragging {
            match other {
                Some((target, local)) if self.popup().is_none() && target.popup().is_none() => {
                    target.receiver(local).map(|id| (target.root, id, local))
                }
                Some(_) => None,
                None => self.receiver(point).map(|id| (self.root, id, point)),
            }
        } else {
            None
        };
        self.input.capture.as_mut().unwrap().end = Some(Release {
            point,
            seconds,
            click,
            dest,
        });
        true
    }

    fn pending(&self) -> Option<Release> {
        self.input.capture?.end
    }

    pub(crate) fn release_pending(&self) -> bool {
        self.pending().is_some()
    }

    pub(crate) fn drop_window(&self) -> Option<WidgetId> {
        let (root, _, _) = self.pending()?.dest?;
        (root != self.root).then_some(root)
    }

    /// 一次输入批消费至多一个释放。原生窗口在新手势开始前或事件循环批末调用。
    /// 接收窗、接收控件或其代次失效时拒绝提交，不重新命中另一个目标。
    pub fn finish_input_batch(&mut self, other: Option<&mut WidgetTree>) -> bool {
        self.input.interrupted = false;
        let Some(end) = self.pending() else {
            return false;
        };
        let p = self.input.capture.take().unwrap();
        self.queue(p.hit.widget, Damage::PAINT);
        let consumed = self.send(
            p.hit,
            Action::Up {
                button: MouseButton::Left,
                point: end.point,
            },
        );
        if p.dragging {
            let source = p.hit.widget;
            let accepted = !consumed
                && end.dest.is_some_and(|(window, id, point)| {
                    if window == self.root {
                        self.deliver(id, source, point)
                    } else {
                        other.is_some_and(|t| {
                            t.root == window && t.popup().is_none() && t.deliver(id, source, point)
                        })
                    }
                });
            self.send(p.hit, Action::DragEnd { accepted });
        } else if !consumed && end.click {
            let distance = 5. * self.input_scale();
            let double = self
                .input
                .clicks
                .twice(p.hit, end.point, end.seconds, 0.4, distance);
            self.activate(p.hit, double);
        }
        true
    }
}
