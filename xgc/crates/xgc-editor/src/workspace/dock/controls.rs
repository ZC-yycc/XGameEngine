use super::*;
use xgc_ui::{input::MouseButton, Button};

pub(super) fn width(t: &mut Tree, id: Widget, w: f64) -> Result<(), String> {
    t.set_layout(
        id,
        LayoutSpec {
            width: Length::Fixed(w),
            ..Default::default()
        },
    )?;
    Ok(())
}

impl Dock {
    pub(super) fn action(
        &mut self,
        t: &mut Tree,
        parent: Widget,
        icon: Icon,
        name: &str,
        command: Command,
    ) -> Result<Widget, String> {
        let button = t.mount(parent, Button::default())?;
        t.bind(
            button,
            Binding {
                role: Role::Button,
                name: name.to_owned(),
                draggable: true,
                ..Default::default()
            },
        )?;
        self.colors.insert(
            button,
            Look {
                icon: Some(icon),
                face: Face::Column,
                ..Default::default()
            },
        );
        width(t, button, 28.)?;
        let actions = self.events.clone();
        t.on_input(button, move |e| {
            if e.phase == Phase::Target && matches!(e.action, Action::Activate { .. }) {
                actions.borrow_mut().push(command);
                return Reply::Handled;
            }
            Reply::Pass
        })?;
        Ok(button)
    }

    pub(super) fn title(&mut self, t: &mut Tree, parent: Widget, id: Id) -> Result<Widget, String> {
        let button = t.mount(parent, Button::new(id.title().as_ref()))?;
        t.bind(
            button,
            Binding {
                role: Role::Button,
                draggable: true,
                ..Default::default()
            },
        )?;
        let actions = self.events.clone();
        let pointer = self.pointer.clone();
        let mut dragging = false;
        t.on_input(button, move |e| {
            if e.phase != Phase::Target {
                return Reply::Pass;
            }
            match *e.action {
                Action::Activate { double } => {
                    actions.borrow_mut().push(Command::Select(id, double))
                }
                Action::DragStart => dragging = true,
                Action::Move(point) if dragging => *pointer.borrow_mut() = Some((id, point)),
                Action::Up { point, .. } if dragging => {
                    dragging = false;
                    pointer.borrow_mut().take();
                    actions.borrow_mut().push(Command::Drop(id, point));
                }
                Action::Cancel | Action::DragEnd { .. } => {
                    dragging = false;
                    pointer.borrow_mut().take();
                }
                _ => return Reply::Pass,
            }
            Reply::Handled
        })?;
        Ok(button)
    }

    pub(super) fn divider(
        &self,
        t: &mut Tree,
        frame: Widget,
        axis: Axis,
        a: Id,
        b: Id,
    ) -> Result<(), String> {
        let events = self.events.clone();
        let mut start = None;
        t.on_input(frame, move |e| {
            if e.phase != Phase::Target || e.target.part != Part::Divider {
                return Reply::Pass;
            }
            match *e.action {
                Action::Down {
                    button: MouseButton::Left,
                    point,
                } => {
                    start = Some(point[axis as usize]);
                    return Reply::Pass;
                }
                Action::Up { point, .. } if start.is_some() => {
                    let distance = point[axis as usize] - start.take().unwrap();
                    events
                        .borrow_mut()
                        .push(Command::Resize(a, b, frame, distance.into()));
                }
                Action::Cancel => start = None,
                _ => return Reply::Pass,
            }
            Reply::Handled
        })
    }
}
