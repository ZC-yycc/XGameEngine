//! 组、标签和输入都使用通用控件。只有右侧编辑器绑定字段，布局数据是只读文字。
use super::{
    input, methods,
    target::Subject,
    values::{self, Editor},
    Address, Assets, FieldPath, FieldSchema, Id, Link, Model, Tree, Value,
};
use crate::properties::{describe, vector_summary};
use std::collections::HashMap;
use xgc_ui::{
    draw::Icon,
    input::{Binding, Role},
    layout::{Flow, LayoutSpec, Length},
    visual::{Face, Look},
    Button, Container, Group, Label,
};

pub(super) struct Form {
    pub root: Id,
    pub links: HashMap<Id, Link>,
    pub groups: Vec<Group>,
    pub events: input::Queue,
    pub looks: HashMap<Id, Look<'static>>,
    pub status: Id,
    chain: Option<Id>,
    bounds: Option<Id>,
    // 每个向量保留同一批标签和编辑器。按实际可用宽度切换排列方向。
    vectors: Vec<(Id, usize)>,
    pub draft_error: bool,
}

fn path_label(t: &Tree, id: Id) -> Result<String, String> {
    if let Some(name) = t.accessible_name(id) {
        return Ok(name.to_owned());
    }
    Ok(super::type_title(&t.schema(id)?.name))
}

fn path_text(t: &Tree, ancestors: &[Id]) -> Result<String, String> {
    Ok(ancestors
        .iter()
        .map(|&id| path_label(t, id))
        .collect::<Result<Vec<_>, _>>()?
        .join(" / "))
}

fn run(t: &mut Tree, parent: Id) -> Result<Id, String> {
    let row = t.mount(
        parent,
        Container {
            padding: 0.,
            gap: 8.,
        },
    )?;
    t.set_layout(
        row,
        LayoutSpec {
            flow: Flow::Row,
            ..Default::default()
        },
    )?;
    Ok(row)
}

fn size(t: &mut Tree, id: Id, width: Length) -> Result<(), String> {
    t.set_layout(
        id,
        LayoutSpec {
            width,
            ..Default::default()
        },
    )?;
    Ok(())
}

pub(super) fn readout(caption: &str, v: &Value) -> String {
    let text = vector_summary(v).unwrap_or_else(|| describe(v));
    format!("{caption}    {text}")
}

pub(super) fn label(t: &mut Tree, id: Id, value: String) -> Result<(), String> {
    if t.get::<Label>(id).is_none_or(|old| old.text != value) {
        t.write(
            id,
            &FieldPath::parse("label.text").unwrap(),
            Value::String(value),
        )?;
    }
    Ok(())
}

impl Form {
    pub fn build(t: &mut Tree, host: Id, model: &Model, assets: &Assets) -> Result<Self, String> {
        let root = t.mount(
            host,
            Container {
                padding: 10.,
                gap: 8.,
            },
        )?;
        if let Err(error) = t.set_layout(
            root,
            LayoutSpec {
                scroll: [false, true],
                height: Length::Fill(1.),
                ..Default::default()
            },
        ) {
            t.destroy(root)?;
            return Err(error);
        }
        match Self::populate(t, root, model, assets) {
            Ok(form) => Ok(form),
            Err(e) => {
                t.destroy(root)?;
                Err(e)
            }
        }
    }

    fn populate(t: &mut Tree, root: Id, m: &Model, assets: &Assets) -> Result<Self, String> {
        let events = input::Queue::default();
        input::scroll(t, root, events.clone())?;
        let heading = run(t, root)?;
        let title = t.mount(heading, Label::new(super::type_title(&m.name)))?;
        size(t, title, Length::Fill(1.))?;
        let status = t.mount(heading, Label::default())?;
        size(t, status, Length::Fixed(0.))?;
        let mut form = Self {
            root,
            status,
            links: HashMap::new(),
            groups: Vec::new(),
            events,
            looks: HashMap::new(),
            chain: None,
            bounds: None,
            vectors: Vec::new(),
            draft_error: false,
        };
        form.decorate(title, Face::Title, Some(Icon::Details));
        let mut group_name = String::new();
        let mut parent = root;
        if let Subject::Control { ancestors, .. } = &m.subject {
            let chain = t.mount(root, Label::new(path_text(t, ancestors)?))?;
            form.chain = Some(chain);
            form.decorate(chain, Face::Muted, Some(Icon::Layers));
        }
        let mut builder = Builder {
            t,
            form: &mut form,
            model: m,
            assets,
        };
        for (index, field) in m.rows.iter().enumerate() {
            let name = &field.schema.name;
            let at = Address {
                method: None,
                root: index,
                path: name.clone(),
                axis: 0,
            };
            if matches!(m.subject, Subject::Control { .. }) {
                builder.children(root, &at, &field.schema, &field.value)?;
            } else {
                let group = field.schema.group.as_deref().unwrap_or("Properties");
                if group != group_name || parent == root {
                    parent = builder.form.group(builder.t, root, group)?;
                    group_name = group.into();
                }
                builder.field(parent, at, &methods::title(name))?;
            }
        }
        if matches!(m.subject, Subject::Control { .. }) {
            let body = builder.form.group(builder.t, root, "Layout")?;
            let id = builder.t.mount(body, Label::new("Waiting for layout"))?;
            builder.form.decorate(id, Face::Muted, Some(Icon::Eye));
            builder.form.bounds = Some(id);
        }
        for (i, op) in m.methods.iter().enumerate() {
            let body = builder
                .form
                .group(builder.t, root, &methods::title(&op.schema.name))?;
            for (root, field) in op.schema.parameters.iter().enumerate() {
                let at = Address {
                    method: Some(i),
                    root,
                    path: field.name.clone(),
                    axis: 0,
                };
                builder.field(body, at, &methods::title(&field.name))?;
            }
            let button = builder.t.mount(body, Button::new("Run"))?;
            builder
                .form
                .decorate(button, Face::Normal, Some(Icon::Play));
            builder.t.bind(
                button,
                Binding {
                    role: Role::Button,
                    name: format!("Run {}", methods::title(&op.schema.name)),
                    ..Default::default()
                },
            )?;
            builder.form.bind(builder.t, button, Link::Run(i), false)?;
        }
        Ok(form)
    }

    fn decorate(&mut self, id: Id, face: Face, icon: Option<Icon>) {
        self.looks.insert(
            id,
            Look {
                face,
                icon,
                ..Default::default()
            },
        );
    }
    fn group(&mut self, t: &mut Tree, parent: Id, title: &str) -> Result<Id, String> {
        let group = Group::mount(
            t,
            parent,
            title,
            Container {
                gap: 6.,
                padding: 3.,
            },
        )?;
        let body = group.body;
        self.decorate(group.header, Face::Heading, None);
        self.groups.push(group);
        Ok(body)
    }
    fn bind(&mut self, t: &mut Tree, id: Id, link: Link, step: bool) -> Result<(), String> {
        input::listen(t, id, step, self.events.clone())?;
        self.links.insert(id, link);
        Ok(())
    }
    pub fn layout(&self, t: &mut Tree, m: &Model) -> Result<(), String> {
        // 修改任一布局会使几何失效，先收集确实需要换向的行。
        let mut changes = Vec::new();
        for &(row, axes) in &self.vectors {
            if let Some(g) = t.geometry(row) {
                let mut spec = t.layout_spec(row)?;
                // 36 的轴名、两处 8 的间隙，数值至少留 44。
                let flow = if g.bounds.size()[0] + 8. < axes as f64 * 96. {
                    Flow::Column
                } else {
                    Flow::Row
                };
                if flow != spec.flow {
                    spec.flow = flow;
                    changes.push((row, spec));
                }
            }
        }
        if let (Some(id), Subject::Control { id: target, .. }) = (self.bounds, &m.subject) {
            if let Some(g) = t.geometry(*target) {
                let [x, y] = g.bounds.min;
                let [w, h] = g.bounds.size();
                label(
                    t,
                    id,
                    format!("X {x:.1}    Y {y:.1}    W {w:.1}    H {h:.1}"),
                )?;
            }
        }
        for (row, spec) in changes {
            t.set_layout(row, spec)?;
        }
        for group in &self.groups {
            group.sync(t)?;
        }
        Ok(())
    }
    pub fn update_chain(&self, t: &mut Tree, ancestors: &[Id]) -> Result<(), String> {
        if let Some(chain) = self.chain {
            label(t, chain, path_text(t, ancestors)?)?;
        }
        Ok(())
    }
    pub fn feedback(&mut self, t: &mut Tree, message: &str, error: bool) -> Result<(), String> {
        self.draft_error = false;
        let mut spec = t.layout_spec(self.status)?;
        spec.width = if message.is_empty() {
            Length::Fixed(0.)
        } else {
            Length::Fixed(256.)
        };
        t.set_layout(self.status, spec)?;
        let (f, icon) = if error {
            (Face::Error, Some(Icon::Warning))
        } else {
            (Face::Muted, None)
        };
        self.decorate(self.status, f, icon);
        label(t, self.status, message.into())
    }
}

struct Builder<'a> {
    t: &'a mut Tree,
    form: &'a mut Form,
    model: &'a Model,
    assets: &'a Assets,
}

impl Builder<'_> {
    fn children(
        &mut self,
        parent: Id,
        at: &Address,
        f: &FieldSchema,
        v: &Value,
    ) -> Result<(), String> {
        let mut groups = HashMap::new();
        let mut add = |suffix: String, title: String, group: Option<&str>| {
            let mut child = at.clone();
            child.path.push_str(&suffix);
            let dest = if let Some(name) = group {
                if let Some(&id) = groups.get(name) {
                    id
                } else {
                    let id = self.form.group(self.t, parent, name)?;
                    groups.insert(name.to_owned(), id);
                    id
                }
            } else {
                parent
            };
            self.field(dest, child, &title)
        };
        match v {
            Value::Struct(_) => {
                for child in &f.fields {
                    add(
                        format!(".{}", child.name),
                        methods::title(&child.name),
                        child.group.as_deref(),
                    )?;
                }
            }
            Value::List(values) => {
                for i in 0..values.len() {
                    add(format!("[{i}]"), format!("Item {}", i + 1), None)?;
                }
            }
            Value::Map(map) => {
                for key in map.keys() {
                    add(FieldPath::key_segment(key), key.clone(), None)?;
                }
            }
            Value::Enum { variant, payload } if !matches!(payload.as_ref(),Value::Struct(map) if map.is_empty()) =>
            {
                add(format!(".{variant}"), methods::title(variant), None)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn field(&mut self, parent: Id, at: Address, title: &str) -> Result<(), String> {
        let (root, raw) = self.model.root(&at);
        let path = at.parse()?;
        let f = path.schema(root).map_err(|_| "Unknown property.")?;
        let v = path.read(raw).map_err(|_| "Property no longer exists.")?;
        if matches!(v, Value::List(_) | Value::Struct(_) | Value::Map(_)) {
            let group = self.form.group(self.t, parent, title)?;
            return self.children(group, &at, f, v);
        }
        let readonly = self.model.locked || path.writable_schema(root).is_err();
        let caption = if !readonly && f.asset.is_none() && values::quoted(v) {
            format!("{title} (JSON)")
        } else if let Some(unit) = &f.unit {
            // 字段名可能已经携带单位，窄栏不重复显示，字段路径保持原样。
            let stem = title
                .strip_suffix(unit)
                .and_then(|s| s.strip_suffix(' '))
                .unwrap_or(title);
            let stem = match stem {
                "Fov y" => "FOV Y",
                "Fov x" => "FOV X",
                _ => stem,
            };
            format!("{stem} ({unit})")
        } else {
            title.into()
        };
        if readonly {
            let id = self.t.mount(parent, Label::new(readout(&caption, v)))?;
            // 只记录刷新所需的反射路径，标签不监听输入。
            self.form
                .links
                .insert(id, Link::ReadOnly(at.clone(), caption));
            self.form.decorate(id, Face::Muted, Some(Icon::Eye));
        } else {
            let count = values::count(v);
            let dest = if count > 1 {
                let body = self.form.group(self.t, parent, &caption)?;
                let row = run(self.t, body)?;
                self.form.vectors.push((row, count));
                row
            } else {
                parent
            };
            for axis in 0..count {
                let name = if count > 1 {
                    values::axis(f, axis)
                } else {
                    &caption
                };
                let mut binding = at.clone();
                binding.axis = axis;
                self.leaf(dest, binding, name, f, v)?;
            }
        }
        if matches!(v, Value::Enum { .. }) {
            self.children(parent, &at, f, v)?
        }
        Ok(())
    }

    fn leaf(
        &mut self,
        parent: Id,
        at: Address,
        name: &str,
        f: &FieldSchema,
        v: &Value,
    ) -> Result<(), String> {
        let editor = values::editor(name, f, v, at.axis, self.assets)?;
        let step = matches!(v, Value::I64(_)) || matches!(editor, Editor::Float(_));
        let id = if let Editor::Flag(control) = editor {
            self.t.mount(parent, control)?
        } else {
            let vector = values::count(v) > 1;
            let row = run(self.t, parent)?;
            if vector {
                let mut spec = self.t.layout_spec(row)?;
                spec.width = Length::Fill(1.);
                self.t.set_layout(row, spec)?;
            }
            let label = self.t.mount(row, Label::new(name))?;
            size(
                self.t,
                label,
                Length::Fixed(if vector { 36. } else { 118. }),
            )?;
            let id = match editor {
                Editor::Select(choice) => self.t.mount(row, choice)?,
                Editor::Float(n) => {
                    let id = self.t.mount(row, n)?;
                    self.t.bind(
                        id,
                        Binding {
                            role: Role::Text,
                            draggable: true,
                            name: if vector {
                                format!("{} {name}", methods::title(&f.name))
                            } else {
                                name.into()
                            },
                            ..Default::default()
                        },
                    )?;
                    id
                }
                Editor::Line(text) => {
                    let id = self.t.mount(row, text)?;
                    if step {
                        self.t.bind(
                            id,
                            Binding {
                                role: Role::Text,
                                draggable: true,
                                name: name.into(),
                                ..Default::default()
                            },
                        )?;
                    }
                    id
                }
                Editor::Flag(_) => unreachable!(),
            };
            size(self.t, id, Length::Fill(1.))?;
            if f.asset.is_some() {
                self.form.decorate(id, Face::Normal, Some(Icon::Folder))
            }
            id
        };
        self.form.bind(self.t, id, Link::Field(at), step)
    }
}
