//! 分发期间只收集用户意图，分发结束后由面板重新核对目标并提交。
use super::{Id, Tree};
use std::{cell::RefCell, rc::Rc};
use xgc_ui::{
    input::{Action, Key, MouseButton, NamedKey, Phase, Reply},
    layout::{Axis, Part},
    Button, Toggle,
};
pub(super) type Queue = Rc<RefCell<Vec<(Id, Intent)>>>;
pub(super) enum Intent {
    Press,
    Submit(String),
    Step(i32),
    Scrub { delta: f32, finish: bool },
    Discard,
    Choose(usize),
    Wheel(f32),
    Drag(f32),
    Page(f32),
}

pub(super) fn listen(t: &mut Tree, id: Id, number: bool, events: Queue) -> Result<(), String> {
    let mut start = 0.;
    let mut dragging = false;
    let clickable = t.get::<Button>(id).is_some() || t.get::<Toggle>(id).is_some();
    t.on_input(id, move |e| {
        if e.phase != Phase::Target {
            return Reply::Pass;
        }
        let intent = match e.action {
            Action::Down {
                button: MouseButton::Left,
                point,
            } if number => {
                start = point[0];
                dragging = false;
                return Reply::Pass;
            }
            Action::DragStart if number => {
                dragging = true;
                return Reply::Pass;
            }
            Action::Move(point) | Action::Up { point, .. } if dragging => {
                let finish = matches!(e.action, Action::Up { .. });
                dragging = !finish;
                let event = Intent::Scrub {
                    delta: point[0] - start,
                    finish,
                };
                // 同一批只需最后一个样本。释放坐标也可能是唯一跨过阈值的样本。
                let mut queue = events.borrow_mut();
                if matches!(queue.last(),Some((last,Intent::Scrub{finish:false,..})) if *last==id) {
                    queue.pop();
                }
                queue.push((id, event));
                return Reply::Handled;
            }
            Action::Cancel if dragging => {
                dragging = false;
                Intent::Discard
            }
            Action::Activate { .. } if clickable => Intent::Press,
            Action::Choose(i) => Intent::Choose(*i),
            Action::Submit(s) => Intent::Submit(s.clone()),
            Action::Key(key) if number && key.pressed && key.modifiers.is_empty() => {
                let n = match key.key {
                    Key::Named(NamedKey::ArrowUp) => 1,
                    Key::Named(NamedKey::ArrowDown) => -1,
                    _ => return Reply::Pass,
                };
                events.borrow_mut().push((id, Intent::Step(n)));
                return Reply::Handled;
            }
            _ => return Reply::Pass,
        };
        events.borrow_mut().push((id, intent));
        Reply::Pass
    })
}

pub(super) fn scroll(t: &mut Tree, id: Id, events: Queue) -> Result<(), String> {
    let mut last = None;
    t.on_input(id, move |e| {
        if e.phase == Phase::Capture {
            return Reply::Pass;
        }
        if let Action::Scroll([_, y]) = e.action {
            if y.is_finite() {
                events.borrow_mut().push((id, Intent::Wheel(*y)))
            }
            return Reply::Handled;
        }
        if e.phase != Phase::Target {
            return Reply::Pass;
        }
        match (e.target.part, e.action) {
            (
                Part::Thumb(Axis::Vertical),
                Action::Down {
                    button: MouseButton::Left,
                    point,
                },
            ) => last = Some(point[1]),
            (
                Part::Track(Axis::Vertical),
                Action::Down {
                    button: MouseButton::Left,
                    point,
                },
            ) => events.borrow_mut().push((id, Intent::Page(point[1]))),
            (_, Action::Move(point) | Action::Up { point, .. }) if last.is_some() => {
                let start = last.replace(point[1]).unwrap();
                events
                    .borrow_mut()
                    .push((id, Intent::Drag(point[1] - start)));
                if matches!(e.action, Action::Up { .. }) {
                    last = None
                }
            }
            (_, Action::Cancel) => last = None,
            _ => {}
        }
        Reply::Pass
    })
}

pub(super) fn scrolling(t: &mut Tree, root: Id, events: &[(Id, Intent)]) -> Result<(), String> {
    let Some(g) = t.geometry(root) else {
        return Ok(());
    };
    let Some(bar) = g.bars[1] else { return Ok(()) };
    let mut offset = g.offset;
    let mut drag = 0.;
    let scale = t.view_metrics().unwrap().1;
    for (id, op) in events {
        if *id != root {
            continue;
        }
        match op {
            Intent::Wheel(d) => offset[1] -= f64::from(*d) / scale,
            Intent::Page(y) => {
                offset[1] += if *y < bar.thumb.min[1] as f32 {
                    -1.
                } else {
                    1.
                } * g.content.size()[1] as f64
                    / scale
            }
            Intent::Drag(d) => drag += f64::from(*d),
            _ => {}
        }
    }
    if drag != 0. {
        t.drag_thumb(root, Axis::Vertical, drag)?;
    } else if offset != g.offset {
        t.scroll_to(root, offset)?;
    }
    Ok(())
}
