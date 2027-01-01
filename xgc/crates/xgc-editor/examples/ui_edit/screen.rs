//! 实窗回归按显示的层级行与按钮操作。位置表从视口实际使用的世界读取。
use std::{
    cell::Cell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};
use xgc_base::EntityId;
use xgc_editor::{properties::inspector::Inspector, EditorState};
use xgc_reflect::{Component, FieldPath, Value};
use xgc_ui::{
    draw::Icon,
    input::{Action, Reply},
    layout::{
        Flow, LayoutSpec,
        Length::{self, Fill, Fixed},
        Theme,
    },
    text::Fonts,
    visual::{Face, Look},
    Button, Container, Label, Outline, WidgetId as Id, WidgetTree as Tree,
};
use xgc_world::{GlobalTransform, Transform, World};

type Styles = HashMap<Id, Look<'static>>;
fn look(face: Face, icon: Option<Icon>) -> Look<'static> {
    Look {
        face,
        icon,
        ..Default::default()
    }
}
fn spec(t: &mut Tree, id: Id, width: Length, height: Length, flow: Flow) -> Result<(), String> {
    t.set_layout(
        id,
        LayoutSpec {
            width,
            height,
            flow,
            ..Default::default()
        },
    )?;
    Ok(())
}
fn width(t: &mut Tree, id: Id, w: Length) -> Result<(), String> {
    spec(t, id, w, Length::Auto, Flow::Column)
}
fn row(t: &mut Tree, p: Id, padding: f32) -> Result<Id, String> {
    let id = t.mount(p, Container { padding, gap: 4. })?;
    spec(t, id, Length::Auto, Length::Auto, Flow::Row)?;
    Ok(id)
}
fn text(t: &mut Tree, id: Id, value: &str) -> Result<(), String> {
    if t.get::<Label>(id).unwrap().text != value {
        t.write(
            id,
            &FieldPath::parse("label.text").unwrap(),
            Value::String(value.into()),
        )?;
    }
    Ok(())
}

pub struct Screen {
    pub state: EditorState,
    project: PathBuf,
    pub panel: Option<Inspector>,
    host: Id,
    outline: Outline<EntityId>,
    names: HashMap<EntityId, String>,
    pub viewport: Id,
    values: Vec<(EntityId, [Id; 3])>,
    status: Id,
    styles: Styles,
    pub actions: [Id; 4],
    command: Rc<Cell<Option<usize>>>,
    pub size: [u32; 2],
    pub scale: f64,
}
impl Screen {
    pub fn build(t: &mut Tree, case: &Path, size: [u32; 2], scale: f64) -> Result<Self, String> {
        let project = case.join("XGame");
        let mut state = EditorState::open(&project)?;
        assert_eq!(state.current_scene(), Some("scenes/showcase.json"));
        state.select(None);
        let entries = state.entities();
        let mut nodes = Vec::new();
        let mut stack = vec![(None, 0)];
        while let Some((parent, depth)) = stack.pop() {
            if let Some(key) = parent {
                nodes.push((key, depth - 1))
            }
            for e in entries.iter().rev().filter(|e| e.parent == parent) {
                stack.push((Some(e.id), depth + 1))
            }
        }
        let names = entries
            .into_iter()
            .map(|e| (e.id, e.name))
            .collect::<HashMap<_, _>>();
        assert_eq!(nodes.len(), 24);
        let [w, h] = size.map(|n| f64::from(n) / scale);
        let root = t.root();
        let mut styles = Styles::new();
        let bar = row(t, root, 10.)?;
        styles.insert(bar, look(Face::Heading, None));
        let title = t.mount(bar, Label::new("XGame  /  showcase"))?;
        width(t, title, Fill(1.))?;
        styles.insert(title, look(Face::Title, Some(Icon::Layers)));
        let status = t.mount(bar, Label::new("Saved"))?;
        width(t, status, Fixed(166.))?;
        styles.insert(status, look(Face::Muted, None));
        let mut actions = [root; 4];
        let command = Rc::new(Cell::new(None));
        for (i, (name, icon)) in [
            ("Undo", Icon::Undo),
            ("Redo", Icon::Redo),
            ("Save", Icon::Save),
            ("Reopen", Icon::Folder),
        ]
        .into_iter()
        .enumerate()
        {
            let button = t.mount(bar, Button::new(name))?;
            actions[i] = button;
            width(t, button, Fixed(98.))?;
            styles.insert(button, look(Face::Normal, Some(icon)));
            let request = command.clone();
            t.on_input(button, move |e| {
                if matches!(e.action, Action::Activate { .. }) {
                    request.set(Some(i));
                }
                Reply::Pass
            })?;
        }
        let main = t.mount(
            root,
            Container {
                padding: 0.,
                gap: 2.,
            },
        )?;
        spec(t, main, Length::Auto, Fixed(h - 48.), Flow::Row)?;
        let left = t.mount(
            main,
            Container {
                padding: 8.,
                gap: 8.,
            },
        )?;
        let center = t.mount(
            main,
            Container {
                padding: 8.,
                gap: 8.,
            },
        )?;
        let host = t.mount(main, Container::default())?;
        for (id, pixels) in [(left, 228.), (center, w - 662.), (host, 430.)] {
            width(t, id, Fixed(pixels))?;
            styles.insert(id, look(Face::Panel, None));
        }
        let hierarchy = t.mount(left, Label::new("Hierarchy"))?;
        styles.insert(hierarchy, look(Face::Title, Some(Icon::Layers)));
        let outline = Outline::mount(t, left, h - 100., nodes)?;
        let label = t.mount(center, Label::new("Scene"))?;
        styles.insert(label, look(Face::Title, Some(Icon::Cube)));
        let viewport = t.mount(center, Container::default())?;
        spec(t, viewport, Length::Auto, Fill(1.), Flow::Column)?;
        let head = row(t, center, 0.)?;
        styles.insert(head, look(Face::Heading, None));
        let mut values = Vec::new();
        for key in [None, Some(13), Some(14), Some(15)] {
            let entity = key.map(EntityId::from_raw);
            let line = if entity.is_none() {
                head
            } else {
                row(t, center, 0.)?
            };
            let name = entity.map_or("World position (m)", |k| names[&k].as_str());
            let label = t.mount(line, Label::new(name))?;
            width(t, label, Fill(1.))?;
            let mut fields = [label; 3];
            for (id, axis) in fields.iter_mut().zip(["X", "Y", "Z"]) {
                *id = t.mount(line, Label::new(axis))?;
                // 各行共用相同列宽，避免数值和标题随内容错位。
                width(t, *id, Fixed((w - 678.) * 0.2))?;
            }
            if let Some(key) = entity {
                values.push((key, fields));
            }
        }
        Ok(Self {
            state,
            project,
            panel: None,
            host,
            outline,
            names,
            viewport,
            values,
            status,
            styles,
            actions,
            command,
            size,
            scale,
        })
    }
    pub fn platform(&self) -> Id {
        self.outline.list().row(EntityId::from_raw(13)).unwrap()
    }
    pub fn x(&self) -> Id {
        self.panel.as_ref().unwrap().editor("position", 0).unwrap()
    }
    pub fn view(&self) -> &World {
        self.panel
            .as_ref()
            .map_or_else(|| self.state.world(), |ui| ui.view_world(&self.state))
    }
    pub fn look(&self, id: Id) -> Look<'static> {
        if let Some(style) = self.styles.get(&id) {
            return *style;
        }
        if let Some(&(key, _)) = self.outline.list().rows().iter().find(|&&(_, r)| r == id) {
            return Look {
                selected: self.state.selected() == Some(key),
                ..look(Face::Normal, Some(Icon::Cube))
            };
        }
        self.panel
            .as_ref()
            .map_or_else(Look::default, |ui| ui.look(id))
    }
    pub fn sync(&mut self, t: &mut Tree, fonts: &Fonts) -> Result<(), String> {
        let mut measure = |s: &str, p: f64| fonts.measure(s, p);
        let theme = Theme {
            control_height: 28.,
            ..Default::default()
        };
        t.layout(self.size, self.scale, theme, &mut measure)?;
        self.outline
            .sync(t, &mut measure, |k| self.names[&k].clone())?;
        let selected = self.outline.list().selected();
        let cmd = self.command.take();
        if selected != self.state.selected() || cmd.is_some() {
            if let Some(old) = self.panel.take() {
                old.remove(t)?;
            }
            match cmd {
                Some(0) => assert!(self.state.undo()?),
                Some(1) => assert!(self.state.redo()?),
                Some(2) => self.state.save()?,
                Some(3) => {
                    assert!(!self.state.is_dirty());
                    self.state = EditorState::open(&self.project)?;
                }
                _ => {}
            }
            self.state.select(selected);
            if selected.is_some() {
                self.panel = Some(Inspector::component(
                    t,
                    self.host,
                    &self.state,
                    Transform::ID.0,
                )?)
            }
        }
        if let Some(ui) = &mut self.panel {
            // 更换选择后让新面板在首帧就按可用宽度决定向量方向。
            t.layout(self.size, self.scale, theme, &mut measure)?;
            ui.sync(t, Some(&mut self.state))?;
        }
        let world = self.view();
        let live = !std::ptr::eq(world, self.state.world());
        let dirty = self.state.is_dirty();
        for (id, enabled) in self.actions.into_iter().zip([
            self.state.can_undo(),
            self.state.can_redo(),
            dirty,
            !dirty,
        ]) {
            if t.get::<Button>(id).unwrap().enabled != enabled {
                t.invoke(id, "set_enabled", &[Value::Bool(enabled)])?;
            }
        }
        text(
            t,
            self.status,
            if live {
                "Preview"
            } else if dirty {
                "Unsaved changes"
            } else {
                "Saved"
            },
        )?;
        for &(key, ids) in &self.values {
            let pose = world
                .get::<GlobalTransform>(world.key(key).unwrap())
                .unwrap();
            for (id, x) in ids.into_iter().zip(pose.position) {
                text(t, id, &format!("{x:.2}"))?;
            }
        }
        t.layout(self.size, self.scale, theme, &mut measure)?;
        if let Some(panel) = &self.panel {
            // 430 宽的检查器可让四个轴同行，拖动开始和结束都不应使其换行。
            let field = |axis| {
                t.geometry(panel.editor("rotation", axis).unwrap())
                    .unwrap()
                    .bounds
            };
            let y = field(0).min[1];
            for axis in 0..4 {
                assert_eq!(field(axis).min[1], y);
                assert!(field(axis).size()[0] >= 44.);
            }
        }
        Ok(())
    }
}
