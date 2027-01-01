//! 用项目真实的选择、层级、属性和资源路径检查停靠区域。
use std::{collections::HashMap, path::Path};
use xgc_asset::localization::GameText;
use xgc_base::EntityId;
use xgc_editor::{
    hud_ops,
    native::{self, Viewport},
    properties::inspector::Inspector,
    workspace::{Dock, Kind, PanelId, Workspace, MAIN},
    EditorState,
};
use xgc_reflect::Component;
use xgc_render::{GpuContext, Renderer, ViewTargets};
use xgc_ui::{
    draw::{Icon, Painter},
    input::{DesktopClipboard, Key, MouseButton::Left, NamedKey, Stroke},
    layout::{Length, Pixels, Theme},
    text::Fonts,
    visual::{Face, Look},
    Label, Outline, WidgetId as Id, WidgetTree as Tree,
};
use xgc_world::Transform;

pub const PHASES: [&str; 10] = [
    "layout", "hint", "cancel", "dock", "split", "zoom", "restore", "menu", "close", "reopen",
];
pub struct Screen {
    state: EditorState,
    w: Workspace<usize>,
    pub dock: Dock,
    hierarchy: Outline<EntityId>,
    names: HashMap<EntityId, String>,
    inspector: Inspector,
    assets: Vec<Id>,
    pub gpu: GpuContext,
    pub scene: Viewport,
    pub game: Viewport,
    renderer: Renderer,
    targets: ViewTargets,
    text: GameText,
    original: Id,
    ticks: usize,
}

fn middle(t: &Tree, id: Id) -> [f32; 2] {
    let v = t.geometry(id).unwrap().visible;
    assert!(!v.size().contains(&0));
    let p = std::array::from_fn(|i| (v.min[i] + v.max[i]) / 2);
    assert_eq!(t.hit_test(p).unwrap().widget, id);
    p.map(|x| x as f32)
}
fn key(t: &mut Tree, k: Key, text: Option<String>) {
    assert!(t.key(
        Stroke {
            key: k,
            modifiers: Default::default(),
            pressed: true,
            repeat: false,
            text
        },
        &mut DesktopClipboard::default()
    ));
}
fn up(t: &mut Tree, p: [f32; 2]) {
    assert!(t.release(Left, p, 1., None));
    assert!(t.finish_input_batch(None));
}

impl Screen {
    pub fn new(
        t: &mut Tree,
        gpu: GpuContext,
        case: &Path,
        painter: &Painter,
        fonts: &Fonts,
        size: [u32; 2],
        scale: f64,
    ) -> Result<Self, String> {
        let mut state = EditorState::open(case.join("XGame"))?;
        let entries = state.entities();
        let mut nodes = Vec::new();
        let mut stack = vec![(None, 0)];
        while let Some((parent, depth)) = stack.pop() {
            if let Some(id) = parent {
                nodes.push((id, depth - 1));
            }
            for entry in entries.iter().rev().filter(|e| e.parent == parent) {
                stack.push((Some(entry.id), depth + 1));
            }
        }
        let names = entries
            .into_iter()
            .map(|e| (e.id, e.name))
            .collect::<HashMap<_, _>>();
        let selected = EntityId::from_raw(13);
        assert_eq!(names[&selected], "Platform");
        state.select(Some(selected));
        let root = t.root();
        let mut dock = Dock::mount(t, root, MAIN)?;
        let mut w = Workspace::new(|_, _| 0);
        let mut measure = |s: &str, p: f64| fonts.measure(s, p);
        t.layout(size, scale, Theme::default(), &mut measure)?;
        dock.sync(t, &mut w, &mut measure, |_, _| true)?;
        let host = |k| dock.body(w.primary(k)).unwrap();
        let mut hierarchy = Outline::mount(t, host(Kind::Hierarchy), 1., nodes)?;
        hierarchy.select(t, Some(selected))?;
        let original = host(Kind::Inspector);
        let inspector = Inspector::component(t, original, &state, Transform::ID.0)?;
        let mut assets = Vec::new();
        for asset in state.assets().into_iter().take(5) {
            assets.push(t.mount(host(Kind::Assets), Label::new(asset.path))?);
        }
        assert!(!assets.is_empty());
        let text = hud_ops::load_text(&state, xgc_host::Language::English)?;
        let renderer = native::viewport_renderer(&state, &gpu);
        let scene = Viewport::new(&gpu, painter, [320, 180])?;
        let game = Viewport::new(&gpu, painter, [320, 180])?;
        Ok(Self {
            state,
            w,
            dock,
            hierarchy,
            names,
            inspector,
            assets,
            gpu,
            scene,
            game,
            renderer,
            text,
            original,
            targets: Default::default(),
            ticks: 0,
        })
    }
    fn id(&self, k: Kind) -> PanelId {
        self.w.primary(k)
    }
    fn body(&self, k: Kind) -> Id {
        self.dock.body(self.id(k)).unwrap()
    }
    fn tab(&self, k: Kind) -> Id {
        self.dock.tab(self.id(k)).unwrap()
    }
    fn button(&self, t: &Tree, k: Kind, name: &str) -> Id {
        let bar = t.parent(self.tab(k)).unwrap().unwrap();
        t.children(bar)
            .unwrap()
            .iter()
            .copied()
            .find(|&id| t.accessible_name(id) == Some(name))
            .unwrap()
    }
    fn region(&self, t: &Tree, k: Kind) -> Option<Pixels> {
        let rect = t.geometry(self.dock.body(self.id(k))?)?.visible;
        (!rect.size().contains(&0)).then_some(rect)
    }
    pub fn sync(&mut self, t: &mut Tree, fonts: &Fonts) -> Result<(), String> {
        let mut measure = |s: &str, p: f64| fonts.measure(s, p);
        self.dock.sync(t, &mut self.w, &mut measure, |_, _| true)?;
        let (size, scale, theme) = t.view_metrics().unwrap();
        if let Some(bounds) = self.region(t, Kind::Hierarchy) {
            let id = self.hierarchy.list().view();
            let mut spec = t.layout_spec(id)?;
            spec.height = Length::Fixed(f64::from(bounds.size()[1]) / scale);
            t.set_layout(id, spec)?;
            self.hierarchy
                .sync(t, &mut measure, |key| self.names[&key].clone())?;
        }
        if self.region(t, Kind::Inspector).is_some() {
            self.inspector.sync(t, Some(&mut self.state))?;
        }
        t.layout(size, scale, theme, &mut measure)?;
        assert_eq!(self.original, self.body(Kind::Inspector));
        assert_eq!(self.state.selected(), Some(EntityId::from_raw(13)));
        assert!(!self.state.is_dirty());
        Ok(())
    }

    pub fn check_fields(&self, t: &Tree) {
        if self.region(t, Kind::Inspector).is_none() {
            return;
        }
        for (path, axes) in [("position", 3), ("rotation", 4), ("scale", 3)] {
            for axis in 0..axes {
                let id = self.inspector.editor(path, axis).unwrap();
                let width = t.geometry(id).unwrap().bounds.size()[0];
                assert!(width >= 44., "{path}[{axis}] is only {width} wide");
            }
        }
    }
    pub fn look(&self, id: Id) -> Look<'_> {
        for (kind, view) in [(Kind::Scene, &self.scene), (Kind::Game, &self.game)] {
            if self.dock.body(self.id(kind)) == Some(id) {
                return Look {
                    viewport: Some(view.image()),
                    ..Default::default()
                };
            }
        }
        let dock = self.dock.look(id);
        if dock.face != Face::Normal || dock.icon.is_some() {
            return dock;
        }
        if let Some((key, _)) = self
            .hierarchy
            .list()
            .rows()
            .iter()
            .find(|&&(_, row)| row == id)
        {
            return Look {
                selected: self.state.selected() == Some(*key),
                icon: Some(Icon::Cube),
                ..Default::default()
            };
        }
        if self.assets.contains(&id) {
            return Look {
                icon: Some(Icon::File),
                ..Default::default()
            };
        }
        self.inspector.look(id)
    }

    pub fn advance(&mut self, t: &mut Tree, fonts: &Fonts, phase: &str) -> Result<(), String> {
        use Kind::*;
        match phase {
            "layout" => {}
            "hint" | "dock" => {
                let start = middle(t, self.tab(Inspector));
                let mut to = middle(t, self.tab(Hierarchy));
                to[0] += 4.;
                assert!(t.press(Left, start));
                if phase == "hint" {
                    assert!(t.pointer_moved(to));
                    assert!(self.dock.hint(t).is_some());
                } else {
                    up(t, to);
                }
            }
            "cancel" => {
                key(t, Key::Named(NamedKey::Escape), None);
                t.finish_input_batch(None);
            }
            "split" => {
                let start = middle(t, self.tab(Game));
                let rect = self.region(t, Scene).unwrap();
                let p = [
                    (rect.max[0] - 28) as f32,
                    ((rect.min[1] + rect.max[1]) / 2) as f32,
                ];
                assert!(t.press(Left, start));
                up(t, p);
            }
            "zoom" | "restore" | "close" => {
                if phase == "close" {
                    key(t, Key::Named(NamedKey::Escape), None);
                    self.sync(t, fonts)?;
                }
                let action = match phase {
                    "zoom" => "Maximize",
                    "restore" => "Restore",
                    _ => "Close",
                };
                let p = middle(t, self.button(t, Game, action));
                assert!(t.press(Left, p));
                up(t, p);
            }
            "menu" | "reopen" => {
                self.dock.toggle_windows(t, &self.w)?;
                self.sync(t, fonts)?;
                let query = if phase == "menu" { "scene" } else { "game" };
                for ch in query.chars() {
                    let s = ch.to_string();
                    key(t, Key::Character(s.as_str().into()), Some(s));
                }
                if phase == "reopen" {
                    key(t, Key::Named(NamedKey::Enter), None);
                }
            }
            _ => unreachable!(),
        }
        self.sync(t, fonts)?;
        match phase {
            "dock" => assert!(self.region(t, Hierarchy).is_none()),
            "split" | "restore" => {
                assert!(self.region(t, Scene).is_some() && self.region(t, Game).is_some())
            }
            "zoom" => assert_eq!(self.w.zoomed(MAIN), Some(self.id(Game))),
            "menu" => assert!(self.dock.results().unwrap().len() > 1),
            "close" => assert!(!self.w.open(self.id(Game)) && self.region(t, Scene).is_some()),
            "reopen" => assert!(self.region(t, Game).is_some() && self.dock.results().is_none()),
            _ => {}
        }
        self.w.tick(|_, n| *n += 1);
        self.ticks += 1;
        for kind in [Hierarchy, Inspector, Scene, Assets] {
            assert_eq!(*self.w.state(self.id(kind)), self.ticks);
        }
        Ok(())
    }

    pub fn render(
        &mut self,
        t: &Tree,
        painter: &Painter,
    ) -> Result<(Option<Pixels>, Option<Pixels>), String> {
        let scene = self.region(t, Kind::Scene);
        let game = self.region(t, Kind::Game);
        if let Some(area) = scene {
            self.scene.resize(&self.gpu, painter, area.size())?;
        }
        if let Some(area) = game {
            self.game.resize(&self.gpu, painter, area.size())?;
        }
        let (stats, edit) = self
            .state
            .with_scene_view(|state, view| {
                let camera = view.scene_frame(state, &mut self.renderer, self.scene.target())?;
                self.renderer.render_preview(
                    &self.gpu,
                    self.game.texture(),
                    state.world(),
                    &self.text,
                    &mut self.targets,
                    Some(camera),
                )
            })
            .ok_or("Missing camera.")?
            .map_err(|e| e.to_string())?;
        assert!(stats.draws > 0 && edit.unwrap().draws > 0);
        Ok((scene, game))
    }
}
