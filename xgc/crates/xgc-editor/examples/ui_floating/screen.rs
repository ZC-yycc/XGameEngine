//! 在两个独立的属性窗口中反射各自的文本框，搬动前后检查实例和正文身份。
use std::collections::BTreeSet;
use xgc_editor::{
    properties::inspector::Inspector,
    workspace::{
        Desktop, Kind, LayoutAction, LayoutControls, LayoutFile, PanelId, Place, Side, WindowId,
        Workspace, MAIN,
    },
};
use xgc_ui::{
    layout::{LayoutSpec, Length, Theme},
    native::{WindowKey, Windows},
    text::Fonts,
    visual::{Face, Look},
    Container, TextBox, WidgetId as Id, WidgetTree as Tree,
};

struct Local {
    root: Id,
    field: Id,
    inspector: Inspector,
}

pub struct Screen {
    pub desktop: Desktop,
    w: Workspace<Option<Local>>,
    inspectors: Vec<PanelId>,
    report: Option<&'static str>,
    controls: LayoutControls,
    file: LayoutFile,
    seen: BTreeSet<&'static str>,
    returned: bool,
}
fn center(t: &Tree, id: Id) -> [u32; 2] {
    let b = t.geometry(id).unwrap().visible;
    assert!(!b.size().contains(&0));
    std::array::from_fn(|i| (b.min[i] + b.max[i]) / 2)
}
impl Screen {
    pub fn start(
        windows: &mut Windows<'_, super::Signal>,
        key: WindowKey,
        file: LayoutFile,
        boot: bool,
    ) -> Result<Self, String> {
        let (mut w, warning) = file.start(|_, _| None);
        let first = w.primary(Kind::Inspector);
        if warning.is_some() {
            assert!(boot);
            assert_eq!(w.windows().count(), 1);
            assert_eq!(w.root(MAIN), Workspace::new(|_, _| ()).root(MAIN));
        }
        if !boot {
            assert!(!file.path().exists());
            for id in w.root(MAIN).unwrap().tabs() {
                if id != first {
                    w.close(id, |_| true)?;
                }
            }
            let second = w.register(Kind::Inspector, None);
            w.place(second, Place::Split(first, Side::Right))?;
        }
        let inspectors: Vec<_> = w
            .registered()
            .filter(|id| id.kind() == Kind::Inspector)
            .collect();
        assert_eq!(w.owner(first), Some(MAIN));
        if warning.is_none() {
            assert_eq!(inspectors.len(), 2);
            assert_eq!(w.owner(inspectors[1]) != Some(MAIN), boot);
        }
        let t = windows.tree(key).unwrap();
        let root = t.root();
        let bar = t.mount(
            root,
            Container {
                padding: 8.,
                gap: 4.,
            },
        )?;
        t.set_layout(
            bar,
            LayoutSpec {
                width: Length::Fixed(430.),
                ..Default::default()
            },
        )?;
        let controls = LayoutControls::mount(t, bar, warning.as_deref())?;
        let desktop = Desktop::attach(windows, key, root, &w)?;
        let screens = desktop.displays(windows);
        println!("displays={screens:?}");
        if let Some(target) = screens.iter().find(|s| !s.primary) {
            println!("away={},{}", target.origin[0] + 192, target.origin[1] + 212);
        }
        Ok(Self {
            desktop,
            w,
            inspectors,
            report: warning.map(|_| "fallback"),
            controls,
            file,
            seen: BTreeSet::new(),
            returned: false,
        })
    }
    pub fn sync(
        &mut self,
        windows: &mut Windows<'_, super::Signal>,
        fonts: &Fonts,
    ) -> Result<(), String> {
        self.desktop
            .refresh(windows, &mut self.w, &mut |s, p| fonts.measure(s, p))
    }
    pub fn close(
        &mut self,
        windows: &mut Windows<'_, super::Signal>,
        id: WindowId,
        fonts: &Fonts,
    ) -> Result<(), String> {
        if id == MAIN {
            for window in self.w.windows() {
                windows.close(self.desktop.key(window).unwrap());
            }
        } else {
            self.w.recall(id)?;
            self.returned = true;
            self.sync(windows, fonts)?;
        }
        Ok(())
    }
    pub fn input(
        &mut self,
        windows: &mut Windows<'_, super::Signal>,
        key: WindowKey,
        fonts: &Fonts,
    ) -> Result<(), String> {
        let floating = self.w.windows().count() > 1;
        self.desktop.input(
            windows,
            &mut self.w,
            key,
            &mut |s, p| fonts.measure(s, p),
            |_, _| true,
        )?;
        if floating && self.w.windows().count() == 1 {
            self.returned = true;
        }
        if let Some(a) = self.controls.take() {
            println!("begin={a:?}");
            let result =
                self.desktop
                    .layout_command(windows, &mut self.w, &self.file, a, |_, _| None);
            let main = self.desktop.key(MAIN).unwrap();
            self.controls.feedback(
                windows.tree(main).unwrap(),
                result.as_deref().map_err(String::as_str),
            )?;
            if self.w.windows().count() == 1 {
                self.report = Some(match (a, result.is_ok()) {
                    (LayoutAction::Save, true) => "saved",
                    (LayoutAction::Save, false) => "denied",
                    (LayoutAction::Load, true) => "loaded",
                    (LayoutAction::Load, false) => "rejected",
                    (LayoutAction::Authoring, _) => "authoring",
                    (LayoutAction::Debug, _) => "debug",
                });
            }
            self.sync(windows, fonts)?;
            println!("command={a:?}");
        }
        Ok(())
    }
    pub fn prepare(&mut self, id: WindowId, t: &mut Tree, fonts: &Fonts) -> Result<(), String> {
        let dock = self.desktop.dock(id).unwrap();
        let (size, scale, _) = t.view_metrics().unwrap();
        let layout = |tree: &mut Tree| {
            tree.layout(size, scale, Theme::default(), &mut |s, p| {
                fonts.measure(s, p)
            })
        };
        for (panel, name) in self.inspectors.iter().copied().zip(["Platform", "Ground"]) {
            let here = self.w.owner(panel) == Some(id);
            assert_eq!(dock.body(panel).is_some(), here);
            if !here {
                continue;
            }
            let body = dock.body(panel).unwrap();
            let slot = self.w.state_mut(panel);
            if slot.is_none() {
                let field = t.mount(body, TextBox::new("Name", name))?;
                let host = t.mount(body, Container::default())?;
                t.set_layout(
                    host,
                    LayoutSpec {
                        height: Length::Fill(1.),
                        ..Default::default()
                    },
                )?;
                let inspector = Inspector::control(t, host, field)?;
                *slot = Some(Local {
                    root: body,
                    field,
                    inspector,
                });
                layout(t)?;
            }
            let local = slot.as_mut().unwrap();
            assert_eq!(local.root, body);
            assert_eq!(t.get::<TextBox>(local.field).unwrap().value, name);
            // 一个检查器更新布局文字后，下一面板也必须读到可用的当前几何。
            local.inspector.sync(t, None)?;
            assert_eq!(local.inspector.ancestors().first(), Some(&t.root()));
            layout(t)?;
        }
        Ok(())
    }
    pub fn look(&self, id: WindowId, item: Id) -> Look<'static> {
        let dock = self.desktop.dock(id).unwrap().look(item);
        if dock.face != Face::Normal || dock.icon.is_some() {
            return dock;
        }
        for &p in &self.inspectors {
            if let Some(local) = self.w.state(p) {
                let look = local.inspector.look(item);
                if look.face != Face::Normal || look.icon.is_some() {
                    return look;
                }
            }
        }
        self.controls.look(item)
    }
    pub fn record(&mut self, id: WindowId, t: &Tree) -> Option<(&'static str, String)> {
        let first = self.inspectors[0];
        let dock = self.desktop.dock(id).unwrap();
        let (phase, point) = if let Some(report) = self.report.take() {
            (report, center(t, self.controls.button(LayoutAction::Save)))
        } else if self.inspectors.len() < 2 {
            return None;
        } else if id != MAIN {
            ("float", center(t, dock.tab(self.inspectors[1]).unwrap()))
        } else if self.w.owner(self.inspectors[1]) != Some(MAIN) {
            let body = t.geometry(dock.body(first).unwrap()).unwrap().visible;
            ("main", [body.max[0] - 32, (body.min[1] + body.max[1]) / 2])
        } else {
            (
                if self.returned { "returned" } else { "initial" },
                center(t, dock.tab(self.inspectors[1])?),
            )
        };
        if !self.seen.insert(phase) {
            return None;
        }
        let save = if id == MAIN {
            center(t, self.controls.button(LayoutAction::Save))
        } else {
            [0, 0]
        };
        let fields: Vec<_> = self
            .inspectors
            .iter()
            .map(|&p| self.w.state(p).as_ref().map(|l| l.field))
            .collect();
        let ([lx, ly], message) = if id == MAIN {
            let status = self.controls.status();
            let message = t.accessible_name(status).unwrap_or_default();
            let bad = matches!(phase, "fallback" | "rejected" | "denied");
            assert_eq!(self.controls.look(status).face == Face::Error, bad);
            if !message.is_empty() {
                assert!(
                    t.desired_size(status).unwrap()[0]
                        <= t.geometry(status).unwrap().bounds.size()[0],
                    "Clipped status {message}"
                );
            }
            (center(t, self.controls.button(LayoutAction::Load)), message)
        } else {
            ([0, 0], "")
        };
        let [x, y] = point;
        let [sx, sy] = save;
        Some((
            phase,
            format!("point={x},{y} save={sx},{sy} load={lx},{ly} status={message:?} controls={fields:?}"),
        ))
    }
}
