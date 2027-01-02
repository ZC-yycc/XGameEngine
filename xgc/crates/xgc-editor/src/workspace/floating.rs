//! 每个原生窗口只有一棵停靠树。输入批结束后移动原正文，再调整窗口数量。
use super::{Bounds, Display, Dock, Hint, PanelId, Placement, WindowId, Workspace, MAIN};
use std::collections::BTreeMap;
use xgc_ui::{
    layout::Theme,
    native::{LogicalSize, PhysicalPosition, PhysicalSize, Window, WindowKey, Windows},
    WidgetId, WidgetTree,
};

struct Host {
    key: WindowKey,
    dock: Dock,
}

/// 由事件循环在输入批结束和窗口尺寸变化后调用。每窗重绘只读取本窗的树。
pub struct Desktop {
    hosts: BTreeMap<WindowId, Host>,
    hint: Option<(WindowId, Hint)>,
}

enum Target {
    Dock(WindowId, Hint),
    Free([i32; 2]),
}
type Measure<'a> = dyn FnMut(&str, f64) -> [f64; 2] + 'a;

fn monitors(window: &Window) -> Vec<Display> {
    let primary = window.primary_monitor();
    window
        .available_monitors()
        .map(|m| {
            let p = m.position();
            let s = m.size();
            Display {
                name: m
                    .name()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("{}x{} at {},{}", s.width, s.height, p.x, p.y)),
                origin: [p.x, p.y],
                size: [s.width, s.height],
                scale: m.scale_factor(),
                primary: primary.as_ref() == Some(&m),
            }
        })
        .collect()
}

fn observed(window: &Window, displays: &[Display]) -> Option<Placement> {
    if window.is_minimized() == Some(true) || window.is_maximized() {
        return None;
    }
    let p = window.outer_position().ok()?;
    let size = window.inner_size();
    let current = window.current_monitor()?.position();
    let display = displays
        .iter()
        .find(|d| d.origin == [current.x, current.y])?;
    Placement::capture(
        display,
        Bounds {
            origin: [p.x, p.y],
            size: [size.width, size.height],
        },
    )
    .ok()
}
fn position(window: &Window, b: Bounds) {
    window.set_maximized(false);
    window.set_minimized(false);
    window.set_outer_position(PhysicalPosition::<i32>::from(b.origin));
    let _ = window.request_inner_size(PhysicalSize::<u32>::from(b.size));
}

fn mount(
    tree: &mut WidgetTree,
    top: WidgetId,
    id: WindowId,
    key: WindowKey,
) -> Result<Host, String> {
    Ok(Host {
        key,
        dock: Dock::mount(tree, top, id)?,
    })
}

impl Desktop {
    /// 主窗已经由入口创建，首次挂载时应用个人布局。后续刷新不覆盖用户的移动。
    pub fn attach<T, M: Send>(
        windows: &mut Windows<'_, M>,
        key: WindowKey,
        container: WidgetId,
        w: &Workspace<T>,
    ) -> Result<Self, String> {
        let tree = windows.tree(key).ok_or("Window unavailable.")?;
        let desktop = Self {
            hosts: [(MAIN, mount(tree, container, MAIN, key)?)].into(),
            hint: None,
        };
        desktop.restore(windows, w)?;
        Ok(desktop)
    }
    pub fn key(&self, id: WindowId) -> Option<WindowKey> {
        Some(self.hosts.get(&id)?.key)
    }
    pub fn id(&self, key: WindowKey) -> Option<WindowId> {
        self.hosts
            .iter()
            .find_map(|(&id, h)| (h.key == key).then_some(id))
    }
    pub fn dock(&self, id: WindowId) -> Option<&Dock> {
        Some(&self.hosts.get(&id)?.dock)
    }
    pub fn dock_mut(&mut self, id: WindowId) -> Option<&mut Dock> {
        Some(&mut self.hosts.get_mut(&id)?.dock)
    }
    pub fn hint(&self, id: WindowId) -> Option<Hint> {
        self.hint
            .filter(|(key, _)| *key == id)
            .map(|(_, hint)| hint)
    }
    pub fn displays<M: Send>(&self, windows: &Windows<'_, M>) -> Vec<Display> {
        windows
            .window(self.hosts[&MAIN].key)
            .map(monitors)
            .unwrap_or_default()
    }
    /// 仅在显式保存时采集。最小化和最大化时不以临时尺寸覆盖正常位置。
    pub fn capture<T, M: Send>(
        &self,
        windows: &Windows<'_, M>,
        w: &mut Workspace<T>,
    ) -> Result<(), String> {
        let displays = self.displays(windows);
        for (&id, host) in &self.hosts {
            let window = windows.window(host.key).ok_or("Window unavailable.")?;
            if let Some(place) = observed(window, &displays) {
                w.position(id, place)?;
            }
        }
        Ok(())
    }

    /// 启动或手动载入后套用位置。断屏时以当前主屏约束原布局。
    pub(super) fn restore<T, M: Send>(
        &self,
        windows: &Windows<'_, M>,
        w: &Workspace<T>,
    ) -> Result<(), String> {
        let screens = self.displays(windows);
        for (&id, host) in &self.hosts {
            if let Some(p) = w.placement(id) {
                let window = windows.window(host.key).ok_or("Window unavailable.")?;
                let b = p.resolve(&screens, window.is_decorated())?;
                position(window, b);
            }
        }
        Ok(())
    }

    fn spawn<M: Send>(
        windows: &mut Windows<'_, M>,
        title: &str,
        b: Bounds,
    ) -> Result<WindowKey, String> {
        windows.open(
            Window::default_attributes()
                .with_title(title)
                .with_active(false)
                .with_position(PhysicalPosition::<i32>::from(b.origin))
                .with_inner_size(PhysicalSize::<u32>::from(b.size))
                .with_min_inner_size(LogicalSize::new(320., 200.)),
        )
    }
    fn adopt<M: Send>(
        &mut self,
        windows: &mut Windows<'_, M>,
        id: WindowId,
        key: WindowKey,
    ) -> Result<(), String> {
        let tree = windows.tree(key).ok_or("Window unavailable.")?;
        let host = mount(tree, tree.root(), id, key)?;
        self.hosts.insert(id, host);
        Ok(())
    }
    /// 只接受唯一命中的目标窗。遮挡关系不明确、弹层或失效的窗口均取消本次放置。
    fn target<M: Send>(
        &self,
        windows: &mut Windows<'_, M>,
        from: WindowId,
        panel: PanelId,
        point: [f32; 2],
    ) -> Option<Target> {
        let source = windows.window(self.key(from)?)?;
        let origin = source.inner_position().ok()?;
        let pos = [
            origin.x.checked_add(point[0].floor() as i32)?,
            origin.y.checked_add(point[1].floor() as i32)?,
        ];
        let mut found = None;
        for (&id, host) in &self.hosts {
            if id == from {
                continue;
            }
            let info = windows.info(host.key)?;
            if info.minimized {
                continue;
            }
            let origin = windows.window(host.key)?.inner_position().ok()?;
            let local = [pos[0].checked_sub(origin.x)?, pos[1].checked_sub(origin.y)?];
            if local[0] >= 0
                && local[1] >= 0
                && (local[0] as u32) < info.size.width
                && (local[1] as u32) < info.size.height
            {
                if found.is_some() || !info.drawable() {
                    return None;
                }
                let t = windows.tree(host.key)?;
                if t.popup().is_some() {
                    return None;
                }
                let hint = host.dock.target(t, panel, local.map(|v| v as f32))?;
                found = Some(Target::Dock(id, hint));
            }
        }
        Some(found.unwrap_or(Target::Free(pos)))
    }

    fn drop_panel<M: Send, T>(
        &mut self,
        windows: &mut Windows<'_, M>,
        w: &mut Workspace<T>,
        from: WindowId,
        panel: PanelId,
        p: [f32; 2],
    ) -> Result<(), String> {
        if w.owner(panel) != Some(from) {
            return Ok(());
        }
        match self.target(windows, from, panel, p) {
            None => return Ok(()),
            Some(Target::Dock(to, hint)) => {
                if let Some(body) = self.hosts[&from].dock.body(panel) {
                    let (a, b) = windows
                        .trees(self.hosts[&from].key, self.hosts[&to].key)
                        .ok_or("A window closed during docking.")?;
                    a.check_shortcuts(body, b)?;
                }
                w.place(panel, hint.place)?;
            }
            Some(Target::Free(point)) => {
                let displays = self.displays(windows);
                let existing = if from != MAIN && w.root(from).unwrap().tabs() == [panel] {
                    Some(
                        windows
                            .window(self.hosts[&from].key)
                            .ok_or("Window unavailable.")?,
                    )
                } else {
                    None
                };
                // 移动单页浮窗用拖动前的实际客户区，最大化时保留正常位置的尺寸。
                let size = existing.and_then(|window| {
                    observed(window, &displays)
                        .as_ref()
                        .or_else(|| w.placement(from))
                        .map(|p| p.size)
                });
                let Some(place) = Placement::at_drop(&displays, point, size) else {
                    return Ok(());
                };
                let bounds = place.resolve(&displays, true)?;
                if let Some(window) = existing {
                    position(window, bounds);
                    w.position(from, observed(window, &displays).unwrap_or(place))?;
                } else {
                    // 先取得可用表面，开窗失败仍保留原布局。
                    let key = Self::spawn(windows, &panel.title(), bounds)?;
                    let id = match w.detach(panel, place) {
                        Ok(id) => id,
                        Err(error) => {
                            windows.close(key);
                            return Err(error);
                        }
                    };
                    self.adopt(windows, id, key)?;
                }
            }
        }
        Ok(())
    }

    fn align<M: Send, T>(
        &mut self,
        windows: &mut Windows<'_, M>,
        w: &Workspace<T>,
    ) -> Result<(), String> {
        for id in w.windows() {
            if self.hosts.contains_key(&id) {
                continue;
            }
            let place = w.placement(id).ok_or("Missing window placement.")?;
            let b = place.resolve(&self.displays(windows), true)?;
            let first = w.root(id).unwrap().visible()[0];
            let key = Self::spawn(windows, &first.title(), b)?;
            self.adopt(windows, id, key)?;
        }
        let mut moves = Vec::new();
        for (&from, host) in &self.hosts {
            for id in host.dock.mounted() {
                let to = w.owner(id).unwrap_or(MAIN);
                if to != from {
                    moves.push((from, to, id));
                }
            }
        }
        for (from, to, id) in moves {
            let Some((a, b)) = windows.trees(self.hosts[&from].key, self.hosts[&to].key) else {
                return Err("A window closed during docking.".into());
            };
            let mut source = self.hosts.remove(&from).unwrap();
            let result =
                source
                    .dock
                    .move_body(id, a, &mut self.hosts.get_mut(&to).unwrap().dock, b);
            self.hosts.insert(from, source);
            result?;
        }
        self.hosts.retain(|&id, host| {
            if id != MAIN && w.root(id).is_none() {
                windows.close(host.key);
                false
            } else {
                true
            }
        });
        Ok(())
    }

    fn present<M: Send, T>(
        &mut self,
        windows: &mut Windows<'_, M>,
        w: &mut Workspace<T>,
        id: WindowId,
        measure: &mut Measure<'_>,
    ) -> Result<(), String> {
        let host = self.hosts.get_mut(&id).unwrap();
        let info = windows.info(host.key).ok_or("Window unavailable.")?;
        let tree = windows.tree(host.key).unwrap();
        let theme = tree
            .view_metrics()
            .map_or(Theme::default(), |(_, _, theme)| theme);
        tree.layout(
            [info.size.width, info.size.height],
            info.scale_factor,
            theme,
            measure,
        )?;
        host.dock.project(tree, w, measure)?;
        windows.redraw(host.key);
        Ok(())
    }

    /// 预设、加载、显隐和关闭浮窗后调用。主窗保持可找回，独立浮窗归还最后一个面板后立即回收。
    pub fn refresh<M: Send, T>(
        &mut self,
        windows: &mut Windows<'_, M>,
        w: &mut Workspace<T>,
        measure: &mut Measure<'_>,
    ) -> Result<(), String> {
        self.align(windows, w)?;
        let ids: Vec<_> = self.hosts.keys().copied().collect();
        for id in ids {
            self.present(windows, w, id, measure)?;
            if id != MAIN {
                let window = windows.window(self.hosts[&id].key).unwrap();
                let visible = w.root(id).unwrap().tabs().into_iter().any(|p| !w.hidden(p));
                if window.is_visible() != Some(visible) {
                    window.set_visible(visible);
                }
            }
        }
        Ok(())
    }

    /// 控件树已经消费系统事件。仅处理该窗口排队的意图，不在每次呈现时驱动整个工作区。
    pub fn input<M: Send, T>(
        &mut self,
        windows: &mut Windows<'_, M>,
        w: &mut Workspace<T>,
        key: WindowKey,
        measure: &mut Measure<'_>,
        can_close: impl Fn(PanelId, &T) -> bool,
    ) -> Result<(), String> {
        let Some(from) = self.id(key) else {
            return Ok(());
        };
        let tree = windows.tree(key).ok_or("Window unavailable.")?;
        let changed = self
            .hosts
            .get_mut(&from)
            .unwrap()
            .dock
            .dispatch(tree, w, measure, can_close)?;
        let source = self.hosts.get_mut(&from).unwrap();
        let departure = source.dock.take_departure();
        let pointer = source.dock.pointer();
        let last = self.hint.take();
        if let Some((panel, point)) = pointer {
            let info = windows.info(key).unwrap();
            if point[0] < 0.
                || point[1] < 0.
                || point[0] >= info.size.width as f32
                || point[1] >= info.size.height as f32
            {
                if let Some(Target::Dock(to, target)) = self.target(windows, from, panel, point) {
                    self.hint = Some((to, target));
                }
            }
        }
        if self.hint != last {
            for (window, _) in last.into_iter().chain(self.hint) {
                if let Some(key) = self.key(window) {
                    windows.redraw(key);
                }
            }
        }
        if let Some((panel, point)) = departure {
            self.drop_panel(windows, w, from, panel, point)?;
        }
        if changed {
            self.refresh(windows, w, measure)?;
        }
        Ok(())
    }
}
