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
    pair: [PanelId; 2],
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
        windows: &mut Windows<'_, ()>,
        key: WindowKey,
        file: LayoutFile,
        boot: bool,
    ) -> Result<Self, String> {
        let (mut w, warning) = file.start(|_, _| None);
        assert_eq!(warning, None);
        let first = w.primary(Kind::Inspector);
        let second = if boot {
            assert_eq!(w.windows().count(), 2);
            w.registered()
                .find(|&id| id != first && id.kind() == Kind::Inspector)
                .unwrap()
        } else {
            assert!(!file.path().exists());
            for id in w.root(MAIN).unwrap().tabs() {
                if id != first {
                    w.close(id, |_| true)?;
                }
            }
            let second = w.register(Kind::Inspector, None);
            w.place(second, Place::Split(first, Side::Right))?;
            second
        };
        assert_eq!(w.owner(first), Some(MAIN));
        assert_eq!(w.owner(second) != Some(MAIN), boot);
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
        let controls = LayoutControls::mount(t, bar)?;
        let desktop = Desktop::attach(key, t, root)?;
        let screens = desktop.displays(windows);
        println!("displays={screens:?}");
        if !boot {
            let target = screens
                .iter()
                .find(|s| !s.primary)
                .ok_or("Connect a second display.")?;
            println!("away={},{}", target.origin[0] + 192, target.origin[1] + 212);
        }
        Ok(Self {
            desktop,
            w,
            pair: [first, second],
            controls,
            file,
            seen: BTreeSet::new(),
            returned: false,
        })
    }
    pub fn sync(&mut self, windows: &mut Windows<'_, ()>, fonts: &Fonts) -> Result<(), String> {
        self.desktop
            .refresh(windows, &mut self.w, &mut |s, p| fonts.measure(s, p))
    }
    pub fn close(
        &mut self,
        windows: &mut Windows<'_, ()>,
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
        windows: &mut Windows<'_, ()>,
        key: WindowKey,
        fonts: &Fonts,
    ) -> Result<(), String> {
        let floating = self.w.owner(self.pair[1]) != Some(MAIN);
        self.desktop.input(
            windows,
            &mut self.w,
            key,
            &mut |s, p| fonts.measure(s, p),
            |_, _| true,
        )?;
        if floating && self.w.owner(self.pair[1]) == Some(MAIN) {
            self.returned = true;
        }
        if let Some(a) = self.controls.take() {
            if a == LayoutAction::Save {
                self.desktop.capture(windows, &mut self.w)?;
            }
            let msg = a.apply(&self.file, &mut self.w, |_, _| None)?;
            let main = self.desktop.key(MAIN).unwrap();
            self.controls
                .feedback(windows.tree(main).unwrap(), Ok(msg))?;
            if a == LayoutAction::Load {
                self.desktop.restore(windows, &self.w)?;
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
        for (panel, name) in self.pair.into_iter().zip(["Platform", "Ground"]) {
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
        for p in self.pair {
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
        let [first, second] = self.pair;
        let dock = self.desktop.dock(id).unwrap();
        let (phase, point) = if id != MAIN {
            ("float", center(t, dock.tab(second).unwrap()))
        } else if self.w.owner(second) != Some(MAIN) {
            let body = t.geometry(dock.body(first).unwrap()).unwrap().visible;
            ("main", [body.max[0] - 32, (body.min[1] + body.max[1]) / 2])
        } else {
            (
                if self.returned { "returned" } else { "initial" },
                center(t, dock.tab(second).unwrap()),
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
        let fields = self.pair.map(|p| self.w.state(p).as_ref().map(|l| l.field));
        let [x, y] = point;
        let [sx, sy] = save;
        Some((
            phase,
            format!("point={x},{y} save={sx},{sy} controls={fields:?}"),
        ))
    }
}
