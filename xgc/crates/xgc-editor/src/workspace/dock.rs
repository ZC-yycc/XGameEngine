//! 停靠树的可见部分直接使用控件树的分隔容器。正文始终以同一个根控件挂载。
mod controls;
mod drops;
mod picker;
mod strip;
use super::{Node, PanelId as Id, Place, Side, Workspace};
pub use drops::Hint;
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use xgc_ui::{
    draw::Icon,
    input::{Action, Binding, Phase, Reply, Role},
    layout::{Axis, Flow, LayoutSpec, Length, Part, Pixels},
    visual::{Face, Look},
    Container, WidgetId as Widget, WidgetTree as Tree,
};

type Measure<'a> = dyn FnMut(&str, f64) -> [f64; 2] + 'a;
type DragPoint = Rc<RefCell<Option<(Id, [f32; 2])>>>;
type Queue = Rc<RefCell<Vec<Command>>>;

#[derive(Clone, Copy)]
enum Command {
    Select(Id, bool),
    Page(Id, bool),
    Find(Id),
    Zoom(Id),
    Close(Id),
    Drop(Id, [f32; 2]),
    Resize(Id, Id, Widget, f64),
}

struct Group {
    frame: Widget,
    tabs: Vec<(Id, Widget)>,
    arrows: [Widget; 2],
    widths: Vec<f64>,
    budget: f64,
    first: usize,
    end: usize,
    active: Id,
}

pub struct Dock {
    window: super::WindowId,
    root: Widget,
    parking: Widget,
    content: Option<Widget>,
    bodies: HashMap<Id, Widget>,
    groups: Vec<Group>,
    colors: HashMap<Widget, Look<'static>>,
    events: Queue,
    pointer: DragPoint,
    departure: Option<(Id, [f32; 2])>,
    picker: Option<picker::Picker>,
    scrolling: Option<(Widget, f64)>,
    scrolled: bool,
    presented: Option<Node>,
    width: f64,
    zoomed: bool,
}

impl Dock {
    pub fn mount(t: &mut Tree, parent: Widget, window: super::WindowId) -> Result<Self, String> {
        let root = t.mount(parent, Container::default())?;
        t.set_layout(
            root,
            LayoutSpec {
                flow: Flow::Stack,
                height: Length::Fill(1.),
                ..Default::default()
            },
        )?;
        let parking = t.mount(root, Container::default())?;
        t.set_layout(
            parking,
            LayoutSpec {
                width: Length::Fixed(0.),
                height: Length::Fixed(0.),
                ..Default::default()
            },
        )?;
        Ok(Self {
            window,
            root,
            parking,
            content: None,
            bodies: HashMap::new(),
            groups: Vec::new(),
            colors: HashMap::new(),
            events: Queue::default(),
            pointer: Default::default(),
            departure: None,
            picker: None,
            scrolling: None,
            scrolled: false,
            presented: None,
            width: 0.,
            zoomed: false,
        })
    }
    /// 正文按首次显示创建。移动、隐藏或重新打开时原有子控件保持身份。
    pub fn body(&self, id: Id) -> Option<Widget> {
        self.bodies.get(&id).copied()
    }

    pub fn tab(&self, id: Id) -> Option<Widget> {
        self.groups
            .iter()
            .flat_map(|g| g.tabs.iter())
            .find(|(k, _)| *k == id)
            .map(|(_, x)| *x)
    }

    pub fn look(&self, id: Widget) -> Look<'static> {
        self.colors.get(&id).copied().unwrap_or_default()
    }

    /// 在控件输入批结束后调用。落点只取释放时的布局，重排完成后才允许下一批输入。
    pub fn sync<T>(
        &mut self,
        t: &mut Tree,
        w: &mut Workspace<T>,
        measure: &mut Measure<'_>,
        can_close: impl Fn(Id, &T) -> bool,
    ) -> Result<(), String> {
        self.dispatch(t, w, measure, can_close)?;
        self.project(t, w, measure)
    }

    pub(super) fn dispatch<T>(
        &mut self,
        t: &mut Tree,
        w: &mut Workspace<T>,
        measure: &mut Measure<'_>,
        can_close: impl Fn(Id, &T) -> bool,
    ) -> Result<bool, String> {
        let (size, scale, theme) = t.view_metrics().ok_or("Lay out the workspace first.")?;
        t.layout(size, scale, theme, measure)?;
        let mut error = None;
        let commands = std::mem::take(&mut *self.events.borrow_mut());
        let changed = !commands.is_empty() || self.picker.is_some();
        for action in commands {
            match action {
                Command::Find(active) => {
                    if let Some(group) = self.groups.iter().find(|g| g.active == active) {
                        self.open_picker(t, group.tabs.iter().map(|&(id, _)| id).collect())?;
                    }
                }
                Command::Page(active, next) => {
                    if let Some(id) = self.adjacent(active, next) {
                        w.show(id)?;
                    }
                }
                Command::Select(id, true) => w.toggle_zoom(id)?,
                Command::Select(id, false) => {
                    if w.zoomed(self.window) != Some(id) {
                        w.show(id)?
                    }
                }
                Command::Zoom(id) => w.toggle_zoom(id)?,
                Command::Close(id) => {
                    if let Err(message) = w.close(id, |state| can_close(id, state)) {
                        error = Some(message);
                    }
                }
                Command::Drop(id, p) => {
                    if let Some(hint) = self.target(t, id, p) {
                        w.place(id, hint.place)?;
                    } else if !self.zoomed
                        && p.iter().all(|n| n.is_finite())
                        && (0..2).any(|i| p[i] < 0. || p[i] >= size[i] as f32)
                    {
                        self.departure = Some((id, p));
                    }
                }
                Command::Resize(a, b, split, delta) => {
                    if t.drag_divider(split, delta)? {
                        self.presented = None;
                        if let Flow::Split { ratio, .. } = t.layout_spec(split)?.flow {
                            w.resize(a, b, ratio.clamp(0.01, 0.99))?;
                        }
                        t.layout(size, scale, theme, measure)?;
                    }
                }
            }
        }
        self.finish_scroll(t)?;
        t.layout(size, scale, theme, measure)?;
        let bounds = t
            .geometry(self.root)
            .ok_or("Missing workspace.")?
            .bounds
            .size();
        if self.picker.is_some() {
            self.update_picker(t, w, bounds, measure)?;
            t.layout(size, scale, theme, measure)?;
        }
        if let Some(message) = error {
            return Err(message);
        }
        Ok(changed)
    }

    pub(super) fn project<T>(
        &mut self,
        t: &mut Tree,
        w: &Workspace<T>,
        measure: &mut Measure<'_>,
    ) -> Result<(), String> {
        if self.picker.is_some() {
            return Ok(());
        }
        let (size, scale, theme) = t.view_metrics().ok_or("Lay out the workspace first.")?;
        let bounds = t
            .geometry(self.root)
            .ok_or("Missing workspace.")?
            .bounds
            .size();
        let next = w.layout(self.window, bounds, theme.divider);
        let zoomed = w.zoomed(self.window).is_some();
        if self.presented != next || self.width != bounds[0] || self.zoomed != zoomed {
            self.zoomed = zoomed;
            self.width = bounds[0];
            self.rebuild(t, next.as_ref(), measure)?;
            self.presented = next;
            t.layout(size, scale, theme, measure)?;
        }
        Ok(())
    }

    pub(super) fn take_departure(&mut self) -> Option<(Id, [f32; 2])> {
        self.departure.take()
    }
    pub(super) fn pointer(&self) -> Option<(Id, [f32; 2])> {
        *self.pointer.borrow()
    }
    pub(super) fn mounted(&self) -> impl Iterator<Item = Id> + '_ {
        self.bodies.keys().copied()
    }
    pub(super) fn move_body(
        &mut self,
        id: Id,
        t: &mut Tree,
        other: &mut Self,
        dest: &mut Tree,
    ) -> Result<(), String> {
        let body = self.bodies[&id];
        if other.bodies.contains_key(&id) {
            return Err("This panel already has a window.".into());
        }
        let visible = self.groups.iter().any(|g| g.active == id);
        t.set_branch_active(body, false)?;
        if let Err(message) = t.transfer_to(body, dest, other.parking) {
            if visible {
                t.set_branch_active(body, true)?;
            }
            return Err(message);
        }
        self.bodies.remove(&id);
        other.bodies.insert(id, body);
        Ok(())
    }
    fn rebuild(
        &mut self,
        t: &mut Tree,
        next: Option<&Node>,
        measure: &mut Measure<'_>,
    ) -> Result<(), String> {
        let visible = next.map(Node::visible).unwrap_or_default();
        // 标题跟随实例移动，保证切换活动项后第二次释放仍指向原控件。
        let mut titles = HashMap::new();
        for g in self.groups.drain(..) {
            for (id, title) in g.tabs {
                if t.captured().is_some_and(|hit| hit.widget == title) {
                    t.cancel_pointer();
                }
                t.move_to(title, self.parking, t.children(self.parking)?.len())?;
                titles.insert(id, title);
            }
            let Some(&body) = self.bodies.get(&g.active) else {
                continue;
            };
            if !visible.contains(&g.active) {
                t.set_branch_active(body, false)?;
            }

            t.move_to(body, self.parking, t.children(self.parking)?.len())?;
        }
        if let Some(content) = self.content.take() {
            t.destroy(content)?;
        }
        self.colors.clear();
        self.pointer.borrow_mut().take();
        if let Some(node) = next {
            self.content = Some(self.mount_node(t, self.root, node, &mut titles)?);
            let (size, scale, theme) = t.view_metrics().unwrap();
            t.layout(size, scale, theme, measure)?;
            let widths = self
                .groups
                .iter()
                .map(|g| t.geometry(g.frame).unwrap().bounds.size()[0])
                .collect::<Vec<_>>();
            for (i, width) in widths.into_iter().enumerate() {
                self.header(t, i, width, theme.font_size, measure)?;
            }
        }
        for title in titles.into_values() {
            t.destroy(title)?;
        }
        Ok(())
    }

    fn mount_node(
        &mut self,
        t: &mut Tree,
        parent: Widget,
        node: &Node,
        titles: &mut HashMap<Id, Widget>,
    ) -> Result<Widget, String> {
        let frame = t.mount(parent, Container::default())?;
        match node {
            Node::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                t.set_layout(
                    frame,
                    LayoutSpec {
                        flow: Flow::Split {
                            axis: *axis,
                            ratio: *ratio,
                        },
                        ..Default::default()
                    },
                )?;
                self.divider(t, frame, *axis, first.tabs()[0], second.tabs()[0])?;
                self.mount_node(t, frame, first, titles)?;
                self.mount_node(t, frame, second, titles)?;
            }
            Node::Tabs { ids, active } => {
                self.colors.insert(
                    frame,
                    Look {
                        face: Face::Panel,
                        ..Default::default()
                    },
                );
                let bar = t.mount(
                    frame,
                    Container {
                        gap: 0.,
                        padding: 2.,
                    },
                )?;
                t.set_layout(
                    bar,
                    LayoutSpec {
                        flow: Flow::Row,
                        height: Length::Fixed(32.),
                        ..Default::default()
                    },
                )?;
                self.colors.insert(
                    bar,
                    Look {
                        face: Face::Heading,
                        ..Default::default()
                    },
                );
                let mut tabs = Vec::new();
                for &id in ids {
                    let button = if let Some(title) = titles.remove(&id) {
                        t.move_to(title, bar, t.children(bar)?.len())?;
                        title
                    } else {
                        self.title(t, bar, id)?
                    };
                    self.colors.insert(
                        button,
                        Look {
                            face: Face::Column,
                            selected: *active == id,
                            ..Default::default()
                        },
                    );
                    tabs.push((id, button));
                }
                let spacer = t.mount(bar, Container::default())?;
                t.set_layout(
                    spacer,
                    LayoutSpec {
                        width: Length::Fill(1.),
                        ..Default::default()
                    },
                )?;
                let left = self.action(
                    t,
                    bar,
                    Icon::Previous,
                    "Previous tab",
                    Command::Page(*active, false),
                )?;
                let right =
                    self.action(t, bar, Icon::Next, "Next tab", Command::Page(*active, true))?;
                self.action(t, bar, Icon::Search, "Find tabs", Command::Find(*active))?;
                self.action(
                    t,
                    bar,
                    Icon::Full,
                    if self.zoomed { "Restore" } else { "Maximize" },
                    Command::Zoom(*active),
                )?;
                self.action(t, bar, Icon::Close, "Close", Command::Close(*active))?;
                self.groups.push(Group {
                    frame,
                    tabs,
                    arrows: [left, right],
                    first: 0,
                    end: 0,
                    widths: Vec::new(),
                    budget: 0.,
                    active: *active,
                });
                if let Some(body) = self.body(*active) {
                    t.move_to(body, frame, 1)?;
                    t.set_branch_active(body, true)?;
                } else {
                    let body = t.mount(frame, Container::default())?;
                    t.set_layout(
                        body,
                        LayoutSpec {
                            height: Length::Fill(1.),
                            ..Default::default()
                        },
                    )?;
                    self.bodies.insert(*active, body);
                }
            }
        }
        Ok(frame)
    }
}
