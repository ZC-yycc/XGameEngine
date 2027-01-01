use super::scene::{nodes, Item, Scene};
use std::{cell::Cell, collections::HashMap, rc::Rc};
use xgc_reflect::{FieldPath, Value};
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
    Button, Choice, Container, Group, Label, NumberBox, Outline, Table, TableRow, TextBox, Toggle,
    WidgetId as Id, WidgetTree as Tree,
};

type Styles = HashMap<Id, Look<'static>>;
fn style(f: Face, icon: Option<Icon>) -> Look<'static> {
    Look {
        face: f,
        icon,
        ..Default::default()
    }
}
fn spec(t: &mut Tree, id: Id, width: Length, height: Length, flow: Flow) -> Result<Id, String> {
    t.set_layout(
        id,
        LayoutSpec {
            width,
            height,
            flow,
            ..Default::default()
        },
    )?;
    Ok(id)
}
fn width(t: &mut Tree, id: Id, w: Length) -> Result<Id, String> {
    spec(t, id, w, Length::Auto, Flow::Column)
}
fn bar(t: &mut Tree, parent: Id, padding: f32, gap: f32) -> Result<Id, String> {
    let row = t.mount(parent, Container { padding, gap })?;
    spec(t, row, Length::Auto, Length::Auto, Flow::Row)
}
fn write(t: &mut Tree, id: Id, key: &str, value: Value) -> Result<(), String> {
    t.write(id, &FieldPath::parse(key).unwrap(), value)?;
    Ok(())
}
fn caption(t: &mut Tree, id: Id, s: &str) -> Result<(), String> {
    if t.get::<Label>(id).unwrap().text != s {
        write(t, id, "label.text", Value::String(s.into()))?
    }
    Ok(())
}
fn number(t: &mut Tree, parent: Id, name: &str, n: NumberBox) -> Result<Id, String> {
    let row = bar(t, parent, 0., 6.)?;
    let label = t.mount(row, Label::new(name))?;
    width(t, label, Fill(1.))?;
    let id = t.mount(row, n)?;
    width(t, id, Fixed(108.))?;
    t.bind(
        id,
        xgc_ui::input::Binding {
            role: xgc_ui::input::Role::Text,
            name: name.into(),
            ..Default::default()
        },
    )?;
    Ok(id)
}

pub struct Details {
    pub root: Id,
    pub groups: Vec<Group>,
    pub material: Option<(Id, Id)>,
    error: Id,
    looks: Styles,
}
impl Details {
    fn mount(t: &mut Tree, parent: Id, k: u64, item: &Item) -> Result<Self, String> {
        let mut looks = Styles::new();
        let root = t.mount(
            parent,
            Container {
                gap: 8.,
                padding: 10.,
            },
        )?;
        let info = t.mount(root, Label::new(format!("Entity {k}")))?;
        looks.insert(info, style(Face::Muted, None));
        t.mount(root, TextBox::new("Name", &item.name))?;
        let group = Group::mount(
            t,
            root,
            "Local position",
            Container {
                gap: 6.,
                padding: 0.,
            },
        )?;
        for (name, value) in ["X", "Y", "Z"].into_iter().zip(item.position) {
            number(
                t,
                group.body,
                name,
                NumberBox {
                    value,
                    step: 0.1,
                    min: -100000.,
                    max: 100000.,
                },
            )?;
        }
        let mut groups = vec![group];
        let mut material = None;
        if let Some((value, enabled, asset)) = &item.surface {
            let g = Group::mount(
                t,
                root,
                "Material",
                Container {
                    gap: 6.,
                    padding: 0.,
                },
            )?;
            let reference = t.mount(g.body, Label::new(asset))?;
            looks.insert(reference, style(Face::Muted, Some(Icon::Material)));
            let flag = t.mount(g.body, Toggle::new("Override roughness", *enabled))?;
            let field = number(
                t,
                g.body,
                "Roughness",
                NumberBox {
                    value: *value,
                    max: 1.,
                    step: 0.05,
                    ..Default::default()
                },
            )?;
            material = Some((flag, field));
            groups.push(g);
        }
        for g in &groups {
            looks.insert(g.header, style(Face::Heading, None));
        }
        let error = t.mount(root, Label::default())?;
        Ok(Self {
            root,
            groups,
            material,
            error,
            looks,
        })
    }
    fn sync(&mut self, t: &mut Tree) -> Result<(), String> {
        for g in &self.groups {
            g.sync(t)?;
        }
        if let Some((toggle, id)) = self.material {
            let row = t.parent(id)?.unwrap();
            let mut spec = t.layout_spec(row)?;
            let checked = t.get::<Toggle>(toggle).unwrap().checked;
            spec.height = if checked { Length::Auto } else { Fixed(0.) };
            t.set_layout(row, spec)?;
        }
        let msg = t
            .draft()
            .and_then(|d| d.error())
            .unwrap_or_default()
            .to_owned();
        self.looks.insert(
            self.error,
            style(Face::Error, (!msg.is_empty()).then_some(Icon::Warning)),
        );
        caption(t, self.error, &msg)
    }
}
pub struct Screen {
    pub t: Tree,
    pub outline: Outline<u64>,
    pub table: Table<u64>,
    pub search: Id,
    pub choice: Id,
    pub clear: Id,
    pub menu: Id,
    pub details: Option<Details>,
    pub selected: Option<u64>,
    pub scene: Scene,
    pub size: [u32; 2],
    scale: f64,
    theme: Theme,
    looks: Styles,
    panel: Id,
    empty: Id,
    count: Id,
    command: Rc<Cell<Option<usize>>>,
    reset: Rc<Cell<bool>>,
}
impl Screen {
    pub fn build(size: [u32; 2], scale: f64, scene: Scene) -> Result<Self, String> {
        let [w, h] = size.map(|p| p as f64 / scale);
        let theme = Theme {
            control_height: 28.,
            ..Theme::default()
        };
        let mut looks = Styles::new();
        let mut t = Tree::new();
        let root = t.root();
        let top = bar(&mut t, root, 10., 12.)?;
        looks.insert(top, style(Face::Heading, None));
        let title = t.mount(top, Label::new("XGame  /  showcase"))?;
        width(&mut t, title, Fill(1.))?;
        looks.insert(title, style(Face::Title, Some(Icon::Layers)));
        let note = t.mount(top, Label::new("Preview only"))?;
        looks.insert(note, style(Face::Muted, Some(Icon::Eye)));
        width(&mut t, note, Fixed(135.))?;
        let main = bar(&mut t, root, 0., 2.)?;
        spec(&mut t, main, Length::Auto, Fixed(h - 48.), Flow::Row)?;
        let left = t.mount(main, Container::default())?;
        let center = t.mount(main, Container::default())?;
        let panel = t.mount(main, Container::default())?;
        for (id, width_px) in [(left, 244.), (center, w - 540.), (panel, 292.)] {
            width(&mut t, id, Fixed(width_px))?;
            looks.insert(id, style(Face::Panel, None));
        }
        let line = bar(&mut t, left, 14., 4.)?;
        let title = t.mount(line, Label::new("Hierarchy"))?;
        width(&mut t, title, Fill(1.))?;
        looks.insert(title, style(Face::Title, None));
        let menu = t.mount(
            line,
            Choice::menu("View", vec!["Collapse all".into(), "Expand all".into()]),
        )?;
        width(&mut t, menu, Fixed(78.))?;
        let command = Rc::new(Cell::new(None));
        let next = Rc::clone(&command);
        t.on_input(menu, move |e| {
            if let Action::Choose(i) = e.action {
                next.set(Some(*i))
            }
            Reply::Pass
        })?;
        let outline = Outline::mount(&mut t, left, h - 104., nodes(&scene))?;
        let tools = bar(&mut t, center, 14., 8.)?;
        let search = t.mount(tools, TextBox::new("Find entities", ""))?;
        width(&mut t, search, Fill(1.))?;
        looks.insert(search, style(Face::Normal, Some(Icon::Search)));
        let choice = t.mount(
            tools,
            Choice::new(
                "Mesh filter",
                vec![
                    "All entities".into(),
                    "With meshes".into(),
                    "Without meshes".into(),
                ],
            ),
        )?;
        width(&mut t, choice, Fixed(166.))?;
        let clear = t.mount(tools, Button::new("Clear"))?;
        width(&mut t, clear, Fixed(68.))?;
        let reset = Rc::new(Cell::new(false));
        let pending = Rc::clone(&reset);
        t.on_input(clear, move |e| {
            if matches!(e.action, Action::Activate { .. }) {
                pending.set(true)
            }
            Reply::Pass
        })?;
        let table = Table::mount(
            &mut t,
            center,
            h - 160.,
            &[("Name", 190.), ("ID", 66.), ("Components", 125.)],
            "Mesh",
        )?;
        for &id in table.headers() {
            looks.insert(id, style(Face::Column, None));
        }
        let empty = t.mount(center, Label::default())?;
        spec(&mut t, empty, Length::Auto, Fixed(0.), Flow::Column)?;
        looks.insert(empty, style(Face::Empty, None));
        let count = t.mount(center, Label::default())?;
        spec(&mut t, count, Length::Auto, Fixed(28.), Flow::Column)?;
        looks.insert(count, style(Face::Heading, None));
        let line = bar(&mut t, panel, 14., 5.)?;
        let title = t.mount(line, Label::new("Details"))?;
        width(&mut t, title, Fill(1.))?;
        looks.insert(title, style(Face::Title, Some(Icon::Details)));
        Ok(Self {
            t,
            outline,
            table,
            search,
            choice,
            clear,
            menu,
            details: None,
            selected: None,
            scene,
            size,
            scale,
            theme,
            looks,
            panel,
            empty,
            count,
            command,
            reset,
        })
    }

    pub fn sync(&mut self, fonts: &Fonts) -> Result<(), String> {
        let t = &mut self.t;
        if self.reset.take() {
            write(t, self.search, "text.value", Value::String(String::new()))?;
            write(t, self.choice, "choice.index", Value::I64(0))?;
        }
        if let Some(i) = self.command.take() {
            self.outline.expand_all(t, i == 1)?
        }
        let search = t.get::<TextBox>(self.search).unwrap().value.to_lowercase();
        let mode = t.get::<Choice>(self.choice).unwrap().index;
        let enabled = !search.is_empty() || mode != 0;
        if t.get::<Button>(self.clear).unwrap().enabled != enabled {
            t.invoke(self.clear, "set_enabled", &[Value::Bool(enabled)])?;
        }
        let scene = &self.scene;
        let keys: Vec<_> = scene
            .iter()
            .filter(|(_, item)| {
                item.name.to_lowercase().contains(&search)
                    && (mode == 0 || (mode == 2) == item.mesh.is_empty())
            })
            .map(|(&k, _)| k)
            .collect();
        let n = keys.len();
        self.table.order(keys, |column, a, b| match column {
            0 => scene[&a].name.cmp(&scene[&b].name),
            1 => a.cmp(&b),
            2 => scene[&a].components.cmp(&scene[&b].components),
            _ => scene[&a].mesh.cmp(&scene[&b].mesh),
        })?;
        let loading = scene.is_empty();
        let available = self.size[1] as f64 / self.scale - 160.;
        caption(
            t,
            self.empty,
            if loading {
                "Loading showcase…"
            } else if n == 0 {
                "No matches. Clear the filters to see all entities."
            } else {
                ""
            },
        )?;
        let h = if n == 0 { available } else { 0. };
        let view = self.table.list.view();
        let mut spec = t.layout_spec(view)?;
        spec.height = Fixed(available - h);
        t.set_layout(view, spec)?;
        let mut spec = t.layout_spec(self.empty)?;
        spec.height = Fixed(h);
        t.set_layout(self.empty, spec)?;
        let summary = if loading {
            String::new()
        } else if enabled {
            format!("{n} of {} entities", scene.len())
        } else {
            format!("{n} entities")
        };
        caption(t, self.count, &summary)?;
        let mut measure = |s: &str, p: f64| fonts.measure(s, p);
        t.layout(self.size, self.scale, self.theme, &mut measure)?;
        let before = (self.outline.list().selected(), self.table.list.selected());
        self.outline
            .sync(t, &mut measure, |k| scene[&k].name.clone())?;
        self.table.list.sync(t, &mut measure, |k| {
            let item = &scene[&k];
            TableRow {
                cells: vec![
                    item.name.clone(),
                    k.to_string(),
                    item.components.to_string(),
                    item.mesh.clone(),
                ],
            }
        })?;
        let mut new = self.selected;
        if self.outline.list().selected() != before.0 {
            new = self.outline.list().selected();
        }
        if self.table.list.selected() != before.1 {
            new = self.table.list.selected();
        }
        if let Some(key) = new {
            if self.table.list.keys().contains(&key) {
                self.table.list.select(t, new)?
            }
            if self.outline.list().keys().contains(&key) {
                self.outline.select(t, new)?
            }
            if new != self.selected {
                if let Some(old) = self.details.take() {
                    t.destroy(old.root)?
                }
                self.details = Some(Details::mount(t, self.panel, key, &scene[&key])?);
                self.selected = new;
            }
        }
        if let Some(details) = &mut self.details {
            details.sync(t)?
        }
        t.layout(self.size, self.scale, self.theme, &mut measure)?;
        Ok(())
    }
    pub fn styles(&self) -> Styles {
        let mut looks = self.looks.clone();
        if let Some(sort) = self.table.sort() {
            looks
                .get_mut(&self.table.headers()[sort.column])
                .unwrap()
                .descending = Some(sort.descending);
        }
        if let Some(d) = &self.details {
            looks.extend(d.looks.clone())
        }
        for &(key, id) in self.outline.list().rows() {
            let item = &self.scene[&key];
            let icon = if item.mesh.is_empty() {
                Icon::Layers
            } else {
                Icon::Cube
            };
            looks.insert(
                id,
                Look {
                    selected: self.selected == Some(key),
                    icon: Some(icon),
                    ..Default::default()
                },
            );
        }
        for &(key, id) in self.table.list.rows() {
            looks.insert(
                id,
                Look {
                    selected: self.selected == Some(key),
                    ..Default::default()
                },
            );
        }
        looks
    }
}
