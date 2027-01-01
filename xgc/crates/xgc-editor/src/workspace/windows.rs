//! 窗口身份独立于原生句柄。多个窗口只引用会话中同一份面板目录。
use super::{Kind, Node, PanelId, Placement, Workspace};
use serde::{Deserialize, Serialize};
use xgc_ui::layout::Axis;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WindowId(pub(super) u64);

pub const MAIN: WindowId = WindowId(0);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WindowLayout {
    pub id: WindowId,
    pub root: Option<Node>,
    pub placement: Option<Placement>,
    pub focus: Option<PanelId>,
    pub zoom: Option<PanelId>,
}

impl WindowLayout {
    pub fn forget(&mut self, id: PanelId) {
        if self.zoom == Some(id) {
            self.zoom = None;
        }
        if self.focus == Some(id) {
            self.focus = None;
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Preset {
    Authoring,
    Debug,
}

impl<T> Workspace<T> {
    pub fn windows(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.windows.keys().copied()
    }
    pub fn owner(&self, id: PanelId) -> Option<WindowId> {
        self.windows
            .values()
            .find(|w| w.root.as_ref().is_some_and(|n| n.contains(id)))
            .map(|w| w.id)
    }
    pub fn placement(&self, window: WindowId) -> Option<&Placement> {
        self.windows.get(&window)?.placement.as_ref()
    }
    pub fn position(&mut self, window: WindowId, placement: Placement) -> Result<(), String> {
        if !placement.valid() {
            return Err("Invalid window placement.".into());
        }
        self.windows
            .get_mut(&window)
            .ok_or("The window has closed.")?
            .placement = Some(placement);
        Ok(())
    }
    pub fn detach(&mut self, id: PanelId, placement: Placement) -> Result<WindowId, String> {
        self.check(id)?;
        if !placement.valid() {
            return Err("Invalid floating window placement.".into());
        }
        if let Some(old) = self.owner(id).filter(|&key| key != MAIN) {
            if self.root(old).unwrap().tabs() == [id] {
                self.position(old, placement)?;
                self.show(id)?;
                return Ok(old);
            }
        }
        let next = self
            .last_window
            .checked_add(1)
            .ok_or("Window limit reached.")?;
        let key = WindowId(next);
        self.take(id, None);
        self.last_window = next;
        self.windows.insert(
            key,
            WindowLayout {
                id: key,
                root: Some(Node::group(&[id])),
                placement: Some(placement),
                zoom: None,
                focus: Some(id),
            },
        );
        self.reveal(key, id);
        Ok(key)
    }
    /// 关闭原生浮窗只把组收回主窗。关闭单个页签仍由面板的关闭检查决定。
    pub fn recall(&mut self, window: WindowId) -> Result<(), String> {
        if window == MAIN {
            return Err("The main window cannot be docked.".into());
        }
        let source = self
            .windows
            .remove(&window)
            .ok_or("The window has closed.")?;
        let main = self.windows.get_mut(&MAIN).unwrap();
        let group = source.root.expect("浮窗至少有一个面板");
        main.root = Some(match main.root.take() {
            Some(node) => node.split(Axis::Horizontal, 0.69, group),
            None => group,
        });
        main.focus = source.zoom.or(source.focus).or(main.focus);
        main.zoom = None;
        Ok(())
    }

    pub fn preset(&mut self, preset: Preset) {
        use Kind::*;
        let group = |k| Node::group(&[self.primary(k)]);
        let tools = Node::group(&[self.primary(Assets), self.primary(Log)]);
        let tree = match preset {
            Preset::Authoring => {
                let views = Node::group(&[self.primary(Scene), self.primary(Game)]);
                let center = views.split(Axis::Horizontal, 0.7, group(Inspector));
                group(Hierarchy).split(Axis::Horizontal, 0.2, center).split(
                    Axis::Vertical,
                    0.7,
                    tools,
                )
            }
            Preset::Debug => {
                let views = group(Scene).split(Axis::Vertical, 0.5, group(Game));
                let left = group(Hierarchy).split(Axis::Vertical, 0.62, group(Log));
                let right = group(Inspector).split(Axis::Vertical, 0.67, group(Assets));
                left.split(
                    Axis::Horizontal,
                    0.22,
                    views.split(Axis::Horizontal, 0.66, right),
                )
            }
        };
        let main = WindowLayout {
            id: MAIN,
            root: Some(tree),
            zoom: None,
            focus: Some(self.primary(Scene)),
            placement: self.placement(MAIN).cloned(),
        };
        self.replace_layout([(MAIN, main)].into(), &[]);
    }
    pub(super) fn replace_layout(
        &mut self,
        windows: std::collections::BTreeMap<WindowId, WindowLayout>,
        hidden: &[PanelId],
    ) {
        self.windows = windows;
        for panel in self.panels.values_mut() {
            panel.hidden = false;
        }
        for id in hidden {
            self.panels.get_mut(id).unwrap().hidden = true;
        }
        for frame in self.windows.values() {
            if let Some(n) = &frame.root {
                for id in n.tabs() {
                    self.panels.get_mut(&id).unwrap().running = true;
                }
            }
        }
    }
}
