//! 每个工作窗口只有一份本地状态。树只拥有位置，不拥有草稿、任务或视口。
mod preferences;
pub use preferences::{LayoutAction, LayoutControls};
mod saved;
pub use saved::LayoutFile;
mod floating;
pub use floating::Desktop;
mod desktop;
pub use desktop::{Bounds, Display, Placement};
mod windows;
use windows::WindowLayout;
pub use windows::{Preset, WindowId, MAIN};
mod dock;
pub use dock::{Dock, Hint};
mod node;
mod panel;
pub use node::Node;
pub use panel::{Kind, PanelId};
use std::collections::BTreeMap;
use xgc_ui::layout::Theme;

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
    Edge(WindowId, Side),
}

struct Panel<T> {
    state: T,
    hidden: bool,
    running: bool,
}

pub struct Workspace<T> {
    panels: BTreeMap<PanelId, Panel<T>>,
    windows: BTreeMap<WindowId, WindowLayout>,
    last_window: u64,
}

impl<T> Workspace<T> {
    pub fn new(mut init: impl FnMut(PanelId, Kind) -> T) -> Self {
        let mut w = Self {
            panels: BTreeMap::new(),
            windows: BTreeMap::new(),
            last_window: 0,
        };
        for &kind in Kind::ALL {
            let id = w.primary(kind);
            w.register(kind, init(id, kind));
        }
        w.preset(Preset::Authoring);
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
                running: false,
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

    pub fn root(&self, window: WindowId) -> Option<&Node> {
        self.windows.get(&window)?.root.as_ref()
    }
    pub fn zoomed(&self, window: WindowId) -> Option<PanelId> {
        self.windows.get(&window)?.zoom
    }
    pub fn open(&self, id: PanelId) -> bool {
        self.owner(id).is_some()
    }
    pub fn hidden(&self, id: PanelId) -> bool {
        self.panels.get(&id).is_some_and(|p| p.hidden)
    }
    pub fn registered(&self) -> impl Iterator<Item = PanelId> + '_ {
        self.panels.keys().copied()
    }

    /// 由应用时钟每轮调用一次。隐藏和非活动窗口继续轮询，绘制阶段不推进任务。
    pub fn tick(&mut self, mut visit: impl FnMut(PanelId, &mut T)) {
        // 更换预设只改变布置。只有显式关闭面板才结束该实例的后台轮询。
        for (&id, panel) in &mut self.panels {
            if panel.running {
                visit(id, &mut panel.state);
            }
        }
    }

    pub fn view(&self, window: WindowId, size: [f64; 2]) -> Option<Node> {
        self.layout(window, size, Theme::default().divider)
    }

    pub fn layout(&self, window: WindowId, size: [f64; 2], divider: f64) -> Option<Node> {
        if !size.into_iter().all(|n| n.is_finite() && n > 0.)
            || !divider.is_finite()
            || divider < 0.
        {
            return None;
        }
        let host = self.windows.get(&window)?;
        if let Some(id) = host.zoom {
            return Some(Node::group(&[id]));
        }
        let visible = host.root.clone()?.filter(&|id| !self.hidden(id))?;
        Some(visible.fit(size, divider, host.focus))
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

    fn reveal(&mut self, window: WindowId, id: PanelId) {
        let panel = self.panels.get_mut(&id).unwrap();
        panel.hidden = false;
        panel.running = true;
        let host = self.windows.get_mut(&window).unwrap();
        host.focus = Some(id);
        host.zoom = None;
    }

    pub fn show(&mut self, id: PanelId) -> Result<(), String> {
        self.check(id)?;
        if let Some(window) = self.owner(id) {
            self.windows
                .get_mut(&window)
                .unwrap()
                .root
                .as_mut()
                .unwrap()
                .activate(id);
            self.reveal(window, id);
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
        let place = if anchor != id && self.owner(anchor) == Some(MAIN) && !self.hidden(anchor) {
            Place::After(anchor)
        } else {
            Place::Edge(MAIN, edge)
        };
        self.place(id, place)
    }

    pub fn hide(&mut self, id: PanelId) -> Result<(), String> {
        if !self.open(id) {
            return Err("Open this window first.".into());
        }
        self.panels.get_mut(&id).unwrap().hidden = true;
        let owner = self.owner(id).unwrap();
        self.windows.get_mut(&owner).unwrap().forget(id);
        Ok(())
    }

    fn take(&mut self, id: PanelId, destination: Option<WindowId>) {
        let Some(old) = self.owner(id) else {
            return;
        };
        let host = self.windows.get_mut(&old).unwrap();
        host.root = host
            .root
            .take()
            .and_then(|root| root.filter(&|other| other != id));
        host.forget(id);
        if host.root.is_none() && old != MAIN && Some(old) != destination {
            self.windows.remove(&old);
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
        self.take(id, None);
        let panel = self.panels.get_mut(&id).unwrap();
        panel.hidden = false;
        panel.running = false;
        Ok(())
    }

    pub fn toggle_zoom(&mut self, id: PanelId) -> Result<(), String> {
        if !self.open(id) || self.hidden(id) {
            return Err("Show this panel first.".into());
        }
        let host = self.windows.get_mut(&self.owner(id).unwrap()).unwrap();
        host.zoom = (host.zoom != Some(id)).then_some(id);
        Ok(())
    }

    pub fn restore(&mut self, window: WindowId) {
        if let Some(host) = self.windows.get_mut(&window) {
            host.zoom = None;
        }
    }

    /// 仅在一次有效释放后调用。落点失效、拖回自身或取消均不摘下源页签。
    pub fn place(&mut self, id: PanelId, place: Place) -> Result<(), String> {
        self.check(id)?;
        let window = match place {
            Place::Edge(key, _) if self.windows.contains_key(&key) => key,
            Place::Edge(..) => return Err("The destination window has closed.".into()),
            Place::Before(target) | Place::After(target) | Place::Split(target, _) => {
                let destination = self
                    .owner(target)
                    .filter(|_| !self.hidden(target))
                    .ok_or("Choose an open destination.")?;
                if target == id {
                    return Ok(());
                }
                destination
            }
        };
        self.take(id, Some(window));
        let host = self.windows.get_mut(&window).unwrap();
        host.root = Some(match host.root.take() {
            Some(tree) => tree.insert(id, place),
            None => Node::group(&[id]),
        });
        self.reveal(window, id);
        Ok(())
    }

    pub fn resize(&mut self, first: PanelId, second: PanelId, ratio: f64) -> Result<(), String> {
        if !ratio.is_finite()
            || ratio <= 0.
            || ratio >= 1.
            || !self.windows.values_mut().any(|w| {
                w.root
                    .as_mut()
                    .is_some_and(|tree| tree.resize(first, second, ratio))
            })
        {
            return Err("Choose a valid divider and size.".into());
        }
        Ok(())
    }
}
