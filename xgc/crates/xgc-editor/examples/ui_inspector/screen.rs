//! XGame 只读样例。左侧按层级选实体，中间的按钮既可选择组件，也可作为控件检查目标。
use std::{cell::Cell, collections::HashMap, path::Path, rc::Rc};
use xgc_base::EntityId;
use xgc_editor::{
    properties::inspector::{type_title, Inspector},
    EditorState,
};
use xgc_reflect::{Component, FieldPath, Value};
use xgc_ui::{
    draw::Icon,
    input::{Action, Binding, Reply},
    layout::{
        Flow, LayoutSpec,
        Length::{self, Fill, Fixed},
        Theme,
    },
    text::Fonts,
    visual::{Face, Look},
    Button, Container, Label, Outline, Toggle, WidgetId as Id, WidgetTree as Tree,
};
use xgc_world::Transform;

type Selection = Rc<Cell<Option<(u32, Id)>>>;
type Buttons = Vec<(u32, Id)>;
type Styles = HashMap<Id, Look<'static>>;
fn style(face: Face, icon: Option<Icon>) -> Look<'static> {
    Look {
        face,
        icon,
        ..Default::default()
    }
}
fn width(t: &mut Tree, id: Id, width: Length) -> Result<(), String> {
    t.set_layout(
        id,
        LayoutSpec {
            width,
            ..Default::default()
        },
    )?;
    Ok(())
}

pub struct Screen {
    state: EditorState,
    styles: Styles,
    outline: Outline<EntityId>,
    names: HashMap<EntityId, String>,
    container: Id,
    title: Id,
    pub inspect: Id,
    pub buttons: Buttons,
    chosen: Id,
    request: Selection,
    columns: [Id; 3],
    host: Id,
    pub panel: Inspector,
}

impl Screen {
    pub fn build(t: &mut Tree) -> Result<Self, String> {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../projects/XGame/scenes/showcase.json");
        let mut state = EditorState::open_snapshot(source)?;
        let entities = state.entities();
        let selected = entities
            .iter()
            .find(|e| e.name == "Spinner")
            .ok_or("Missing Spinner.")?
            .id;
        state.select(Some(selected));
        let mut nodes = Vec::new();
        let mut stack = vec![(None, 0)];
        while let Some((parent, depth)) = stack.pop() {
            if let Some(key) = parent {
                nodes.push((key, depth - 1));
            }
            for e in entities.iter().rev().filter(|e| e.parent == parent) {
                stack.push((Some(e.id), depth + 1))
            }
        }
        let names = entities
            .into_iter()
            .map(|e| (e.id, e.name))
            .collect::<HashMap<_, _>>();
        let root = t.root();
        let mut styles = Styles::new();
        let bar = t.mount(
            root,
            Container {
                padding: 10.,
                gap: 10.,
            },
        )?;
        t.set_layout(
            bar,
            LayoutSpec {
                flow: Flow::Row,
                ..Default::default()
            },
        )?;
        styles.insert(bar, style(Face::Heading, None));
        let project = t.mount(bar, Label::new("XGame  /  showcase"))?;
        width(t, project, Fill(1.))?;
        styles.insert(project, style(Face::Title, Some(Icon::Layers)));
        let note = t.mount(bar, Label::new("Changes stay in memory"))?;
        styles.insert(note, style(Face::Muted, Some(Icon::Eye)));
        width(t, note, Fixed(232.))?;
        let main = t.mount(
            root,
            Container {
                gap: 2.,
                padding: 0.,
            },
        )?;
        t.set_layout(
            main,
            LayoutSpec {
                flow: Flow::Row,
                height: Fill(1.),
                ..Default::default()
            },
        )?;
        let left = t.mount(
            main,
            Container {
                padding: 10.,
                gap: 8.,
            },
        )?;
        let center = t.mount(
            main,
            Container {
                padding: 10.,
                gap: 8.,
            },
        )?;
        let host = t.mount(main, Container::default())?;
        let columns = [left, center, host];
        for id in columns {
            styles.insert(id, style(Face::Panel, None));
        }
        let hierarchy = t.mount(left, Label::new(format!("Hierarchy ({})", names.len())))?;
        styles.insert(hierarchy, style(Face::Title, Some(Icon::Layers)));
        let mut outline = Outline::mount(t, left, 520., nodes)?;
        let title = t.mount(center, Label::new(names[&selected].clone()))?;
        styles.insert(title, style(Face::Title, Some(Icon::Cube)));
        let inspect = t.mount(center, Toggle::new("Inspect component buttons", false))?;
        let container = t.mount(
            center,
            Container {
                padding: 0.,
                gap: 6.,
            },
        )?;
        for (id, name) in [
            (root, "XGame"),
            (main, "Showcase"),
            (center, "Selection"),
            (container, "Components"),
        ] {
            t.bind(
                id,
                Binding {
                    name: name.into(),
                    ..Default::default()
                },
            )?;
        }
        let request = Rc::new(Cell::new(None));
        let (buttons, chosen) = mount_buttons(t, container, &state, &request)?;
        let panel = Inspector::component(t, host, &state, Transform::ID.0)?;
        outline.select(t, Some(selected))?;
        Ok(Self {
            state,
            styles,
            outline,
            names,
            container,
            title,
            inspect,
            buttons,
            chosen,
            request,
            columns,
            host,
            panel,
        })
    }

    pub fn sync(
        &mut self,
        t: &mut Tree,
        f: &Fonts,
        size: [u32; 2],
        scale: f64,
    ) -> Result<(), String> {
        let theme = Theme {
            control_height: 28.,
            ..Theme::default()
        };
        let mut measure = |s: &str, p: f64| f.measure(s, p);
        // 三栏边界只依赖窗宽。更换目标或显示输入错误不能改变指针下的控件。
        let available = (size[0] as f64 / scale - 4.).max(0.);
        for (id, share) in self.columns.into_iter().zip([0.23, 0.29, 0.48]) {
            width(t, id, Fixed(available * share))?;
        }
        let view = self.outline.list().view();
        let mut spec = t.layout_spec(view)?;
        spec.height = Fixed((size[1] as f64 / scale - 104.).max(28.));
        t.set_layout(view, spec)?;
        t.layout(size, scale, theme, &mut measure)?;
        self.outline
            .sync(t, &mut measure, |k| self.names[&k].clone())?;
        if let Some(selected) = self.outline.list().selected() {
            if self.state.inspected() != Some(selected) {
                self.request.take();
                self.state.select(Some(selected));
                for (_, id) in self.buttons.drain(..) {
                    t.destroy(id)?;
                }
                (self.buttons, self.chosen) =
                    mount_buttons(t, self.container, &self.state, &self.request)?;
                let panel = Inspector::component(t, self.host, &self.state, Transform::ID.0)?;
                self.replace(t, panel)?;
            }
        }
        if let Some((component, id)) = self.request.take() {
            let panel = if t.get::<Toggle>(self.inspect).unwrap().checked {
                Inspector::control(t, self.host, id)?
            } else {
                Inspector::component(t, self.host, &self.state, component)?
            };
            self.replace(t, panel)?;
            self.chosen = id;
        }
        t.layout(size, scale, theme, &mut measure)?;
        match self.panel.sync(t, Some(&mut self.state)) {
            Ok(true) => {
                for row in self.state.entities() {
                    self.names.insert(row.id, row.name);
                }
                self.outline
                    .sync(t, &mut measure, |k| self.names[&k].clone())?;
            }
            Ok(false) => {}
            // 面板已在行内显示可恢复的输入错误。
            Err(error) => eprintln!("{error}"),
        }
        let name = &self.names[&self.state.inspected().unwrap()];
        if t.get::<Label>(self.title).unwrap().text != *name {
            t.write(
                self.title,
                &FieldPath::parse("label.text").unwrap(),
                Value::String(name.clone()),
            )?;
        }
        t.layout(size, scale, theme, &mut measure)?;
        Ok(())
    }

    fn replace(&mut self, t: &mut Tree, next: Inspector) -> Result<(), String> {
        std::mem::replace(&mut self.panel, next).remove(t)
    }

    pub fn look(&self, id: Id) -> Look<'static> {
        if let Some(look) = self.styles.get(&id) {
            return *look;
        }
        if self.buttons.iter().any(|&(_, b)| b == id) {
            return Look {
                selected: self.chosen == id,
                ..style(Face::Normal, Some(Icon::Details))
            };
        }
        if let Some(&(entity, _)) = self
            .outline
            .list()
            .rows()
            .iter()
            .find(|&&(_, row)| row == id)
        {
            return Look {
                selected: self.state.inspected() == Some(entity),
                ..style(Face::Normal, Some(Icon::Cube))
            };
        }
        self.panel.look(id)
    }
}

fn mount_buttons(
    t: &mut Tree,
    container: Id,
    state: &EditorState,
    request: &Selection,
) -> Result<(Buttons, Id), String> {
    let mut rows = Vec::new();
    for c in state.inspector() {
        let button = t.mount(container, Button::new(type_title(&c.name)))?;
        let select = request.clone();
        t.on_input(button, move |e| {
            if matches!(e.action, Action::Activate { .. }) {
                select.set(Some((c.id, button)))
            }
            Reply::Pass
        })?;
        rows.push((c.id, button));
    }
    let selected = rows
        .iter()
        .find(|x| x.0 == Transform::ID.0)
        .ok_or("Missing transform.")?
        .1;
    Ok((rows, selected))
}
