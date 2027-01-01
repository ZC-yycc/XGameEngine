//! 每个工作窗口只有一份本地状态。树只拥有位置，不拥有草稿、任务或视口。
mod dock;
pub use dock::{Dock, Hint};
mod node;
mod panel;
pub use node::Node;
pub use panel::{Kind, PanelId};
use std::collections::BTreeMap;
use xgc_ui::layout::{Axis, Theme};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Place {
    Before(PanelId),
    After(PanelId),
    Split(PanelId, Side),
    /// 允许放到当前工作区的空边缘，无需已有页签。
    Edge(Side),
}

struct Panel<T> {
    state: T,
    hidden: bool,
}

pub struct Workspace<T> {
    panels: BTreeMap<PanelId, Panel<T>>,
    root: Option<Node>,
    focus: Option<PanelId>,
    zoom: Option<PanelId>,
}

impl<T> Workspace<T> {
    pub fn new(mut init: impl FnMut(PanelId, Kind) -> T) -> Self {
        let mut w = Self {
            panels: BTreeMap::new(),
            root: None,
            focus: None,
            zoom: None,
        };
        for &kind in Kind::ALL {
            let id = w.primary(kind);
            w.register(kind, init(id, kind));
        }
        let group = |k| Node::group(&[w.primary(k)]);
        let views = Node::group(&[w.primary(Kind::Scene), w.primary(Kind::Game)]);
        let tools = Node::group(&[w.primary(Kind::Assets), w.primary(Kind::Log)]);
        let center = views.split(Axis::Horizontal, 0.7, group(Kind::Inspector));
        w.root = Some(
            group(Kind::Hierarchy)
                .split(Axis::Horizontal, 0.2, center)
                .split(Axis::Vertical, 0.7, tools),
        );
        w.focus = Some(w.primary(Kind::Scene));
        w
    }

    pub fn primary(&self, kind: Kind) -> PanelId {
        PanelId { kind, number: 1 }
    }

    pub fn register(&mut self, kind: Kind, state: T) -> PanelId {
        let number = 1 + self.panels.keys().filter(|p| p.kind == kind).count();
        let id = PanelId { kind, number };
        self.panels.insert(
            id,
            Panel {
                state,
                hidden: false,
            },
        );
        id
    }

    pub fn state(&self, id: PanelId) -> &T {
        &self.panels[&id].state
    }
    pub fn state_mut(&mut self, id: PanelId) -> &mut T {
        &mut self.panels.get_mut(&id).expect("Registered panel").state
    }

    pub fn root(&self) -> Option<&Node> {
        self.root.as_ref()
    }
    pub fn zoomed(&self) -> Option<PanelId> {
        self.zoom
    }
    pub fn open(&self, id: PanelId) -> bool {
        self.root().is_some_and(|node| node.contains(id))
    }
    pub fn hidden(&self, id: PanelId) -> bool {
        self.panels.get(&id).is_some_and(|p| p.hidden)
    }
    pub fn registered(&self) -> impl Iterator<Item = PanelId> + '_ {
        self.panels.keys().copied()
    }

    /// 由应用时钟每轮调用一次。隐藏和非活动窗口继续轮询，绘制阶段不推进任务。
    pub fn tick(&mut self, mut visit: impl FnMut(PanelId, &mut T)) {
        if let Some(tree) = self.root.as_ref() {
            for id in tree.tabs() {
                visit(id, self.state_mut(id));
            }
        }
    }

    pub fn view(&self, size: [f64; 2]) -> Option<Node> {
        self.layout(size, Theme::default().divider)
    }

    pub fn layout(&self, size: [f64; 2], divider: f64) -> Option<Node> {
        if !size.into_iter().all(|n| n.is_finite() && n > 0.)
            || !divider.is_finite()
            || divider < 0.
        {
            return None;
        }
        if let Some(id) = self.zoom {
            return Some(Node::group(&[id]));
        }
        let visible = self.root.clone()?.filter(&|id| !self.hidden(id))?;
        Some(visible.fit(size, divider, self.focus))
    }

    /// 菜单和页签检索都使用完整标题，重复窗口的序号参与匹配。
    pub fn search(&self, query: &str) -> Vec<PanelId> {
        let key = query.trim().to_ascii_lowercase();
        self.registered()
            .filter(|id| id.title().to_ascii_lowercase().contains(&key))
            .collect()
    }

    fn check(&self, id: PanelId) -> Result<(), String> {
        if self.panels.contains_key(&id) {
            Ok(())
        } else {
            Err("Unknown panel.".into())
        }
    }

    fn reveal(&mut self, id: PanelId) {
        self.panels.get_mut(&id).unwrap().hidden = false;
        self.focus = Some(id);
        self.restore();
    }

    pub fn show(&mut self, id: PanelId) -> Result<(), String> {
        self.check(id)?;
        if self.root.as_mut().is_some_and(|root| root.activate(id)) {
            self.reveal(id);
            return Ok(());
        }
        self.home(id)
    }

    pub fn home(&mut self, id: PanelId) -> Result<(), String> {
        use Kind::*;
        let (preferred, edge) = match id.kind {
            Hierarchy => (Hierarchy, Side::Left),
            Inspector => (Inspector, Side::Right),
            Game => (Scene, Side::Above),
            Scene => (Game, Side::Above),
            Assets => (Log, Side::Below),
            _ => (Assets, Side::Below),
        };
        let anchor = self.primary(preferred);
        let place = if anchor != id && self.open(anchor) && !self.hidden(anchor) {
            Place::After(anchor)
        } else {
            Place::Edge(edge)
        };
        self.place(id, place)
    }

    pub fn hide(&mut self, id: PanelId) -> Result<(), String> {
        if !self.open(id) {
            return Err("Open this window first.".into());
        }
        self.panels.get_mut(&id).unwrap().hidden = true;
        self.leave(id);
        Ok(())
    }

    fn leave(&mut self, id: PanelId) {
        if self.zoom == Some(id) {
            self.restore();
        }
        if self.focus == Some(id) {
            self.focus = None;
        }
    }

    pub fn close(&mut self, id: PanelId, can_close: impl FnOnce(&T) -> bool) -> Result<(), String> {
        self.check(id)?;
        if !self.open(id) {
            return Ok(());
        }
        if !can_close(self.state(id)) {
            return Err(format!(
                "Finish or cancel pending changes in {} before closing.",
                id.title()
            ));
        }
        self.root = self
            .root
            .take()
            .and_then(|root| root.filter(&|other| other != id));
        self.panels.get_mut(&id).unwrap().hidden = false;
        self.leave(id);
        Ok(())
    }

    pub fn toggle_zoom(&mut self, id: PanelId) -> Result<(), String> {
        if !self.open(id) || self.hidden(id) {
            return Err("Show this panel first.".into());
        }
        self.zoom = if self.zoom == Some(id) {
            None
        } else {
            Some(id)
        };
        Ok(())
    }

    pub fn restore(&mut self) {
        self.zoom = None;
    }

    /// 仅在一次有效释放后调用。落点失效、拖回自身或取消均不摘下源页签。
    pub fn place(&mut self, id: PanelId, place: Place) -> Result<(), String> {
        self.check(id)?;
        if let Place::Before(target) | Place::After(target) | Place::Split(target, _) = place {
            if !self.open(target) || self.hidden(target) {
                return Err("Choose an open destination.".into());
            }
            if id == target {
                return Ok(());
            }
        }
        let rest = self
            .root
            .take()
            .and_then(|root| root.filter(&|other| other != id));
        self.root = Some(match rest {
            Some(root) => root.insert(id, place),
            None => Node::group(&[id]),
        });
        self.reveal(id);
        Ok(())
    }

    pub fn resize(&mut self, first: PanelId, second: PanelId, ratio: f64) -> Result<(), String> {
        if !ratio.is_finite()
            || ratio <= 0.
            || ratio >= 1.
            || !self
                .root
                .as_mut()
                .is_some_and(|tree| tree.resize(first, second, ratio))
        {
            return Err("Choose a valid divider and size.".into());
        }
        Ok(())
    }
}
