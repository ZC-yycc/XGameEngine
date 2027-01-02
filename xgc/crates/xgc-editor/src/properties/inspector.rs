//! 控件检查与单个组件的字段面板。类型和权限只取自 xgc-reflect。
mod catalog;
mod drag;
mod input;
mod present;
mod target;
#[cfg(test)]
mod tests;
mod values;

use super::{containers, describe, methods, numeric, EditorState};
use catalog::Assets;
use input::Intent;
use present::Form;
use target::{Model, Subject};
use xgc_reflect::{FieldPath, FieldSchema, Value};
use xgc_ui::{visual::Look, WidgetId as Id, WidgetTree as Tree};

#[derive(Clone)]
struct Address {
    method: Option<usize>,
    root: usize,
    path: String,
    axis: usize,
}
impl Address {
    fn parse(&self) -> Result<FieldPath, String> {
        FieldPath::parse(&self.path).map_err(|_| "Invalid property path.".into())
    }
}
#[derive(Clone)]
enum Link {
    Field(Address),
    ReadOnly(Address, String),
    Run(usize),
}

/// 一个面板只关联一个树和一次选择。切换目标时销毁旧面板，再从新目标创建。
pub struct Inspector {
    host: Id,
    model: Model,
    assets: Assets,
    form: Form,
    preview: Option<drag::Preview>,
}

/// 注册名保留完整命名空间，显示时分开路径和单词。
pub fn type_title(name: &str) -> String {
    name.split('.')
        .map(methods::title)
        .collect::<Vec<_>>()
        .join(" / ")
}

impl Inspector {
    /// 开发工具在拾取模式下调用，命中不会同时触发被检查按钮。
    pub fn pick(t: &mut Tree, host: Id, point: [u32; 2]) -> Result<Self, String> {
        let target = t
            .hit_test(point)
            .ok_or("Point to a visible control.")?
            .widget;
        Self::control(t, host, target)
    }
    pub fn control(t: &mut Tree, host: Id, id: Id) -> Result<Self, String> {
        let model = Model::control(t, host, id)?;
        Self::mount(t, host, model, None)
    }
    pub fn component(
        t: &mut Tree,
        host: Id,
        state: &EditorState,
        component: u32,
    ) -> Result<Self, String> {
        let model = Model::component(state, component)?;
        Self::mount(t, host, model, Some(state))
    }
    fn mount(
        t: &mut Tree,
        host: Id,
        model: Model,
        state: Option<&EditorState>,
    ) -> Result<Self, String> {
        let assets = Assets::for_model(&model, state)?;
        let form = Form::build(t, host, &model, &assets)?;
        Ok(Self {
            host,
            model,
            assets,
            form,
            preview: None,
        })
    }

    pub fn root(&self) -> Id {
        self.form.root
    }
    pub fn remove(self, t: &mut Tree) -> Result<(), String> {
        t.destroy(self.form.root)
    }
    pub fn name(&self) -> &str {
        &self.model.name
    }
    pub fn ancestors(&self) -> &[Id] {
        match &self.model.subject {
            Subject::Control { ancestors, .. } => ancestors,
            Subject::Component { .. } => &[],
        }
    }
    pub fn look(&self, id: Id) -> Look<'static> {
        self.form.looks.get(&id).copied().unwrap_or_default()
    }
    pub fn editor(&self, path: &str, axis: usize) -> Option<Id> {
        self.find(None, path, axis)
    }
    pub fn argument(&self, method: &str, path: &str, axis: usize) -> Option<Id> {
        let index = self
            .model
            .methods
            .iter()
            .position(|op| op.schema.name == method)?;
        self.find(Some(index), path, axis)
    }
    pub fn command(&self, name: &str) -> Option<Id> {
        self.form.links.iter().find_map(|(&id, link)| match link {
            Link::Run(i) if self.model.methods[*i].schema.name == name => Some(id),
            _ => None,
        })
    }
    fn find(&self, method: Option<usize>, path: &str, axis: usize) -> Option<Id> {
        self.form.links.iter().find_map(|(&id, link)| match link {
            Link::Field(a) if a.method == method && a.path == path && a.axis == axis => Some(id),
            _ => None,
        })
    }
    /// 窗口调整和截图只需重新排版，不消费任何字段事件。
    pub(crate) fn layout(&mut self, t: &mut Tree) -> Result<(), String> {
        self.form.layout(t, &self.model)
    }

    /// 返回本批是否实际修改目标。调整方法参数只改本地草稿。
    pub fn sync(
        &mut self,
        t: &mut Tree,
        mut state: Option<&mut EditorState>,
    ) -> Result<bool, String> {
        let events = std::mem::take(&mut *self.form.events.borrow_mut());
        input::scrolling(t, self.form.root, &events)?;
        self.layout(t)?;
        if events.is_empty() && self.model.follow(t, self.host) {
            self.form.update_chain(t, self.ancestors())?;
        }
        let mut changed = false;
        for (id, event) in events {
            if id == self.form.root {
                continue;
            }
            if matches!(event, Intent::Step(_)) && t.draft().is_some() {
                continue;
            }
            if matches!(event, Intent::Discard) {
                self.preview = None;
                self.refresh(t)?;
                continue;
            }
            if !self.model.current(t, state.as_deref()) {
                self.preview = None;
                self.refresh(t)?;
                let message = "Target changed. Reopen the inspector.";
                self.form.feedback(t, message, true)?;
                return Err(message.into());
            }
            match self.apply(t, state.as_deref_mut(), id, &event) {
                Ok(result) => changed |= result,
                Err(error) => {
                    self.preview = None;
                    self.refresh(t)?;
                    self.form.feedback(t, &error, true)?;
                    return Err(error);
                }
            }
        }
        // 草稿错误仅在该字段仍处于错误状态时显示，取消或纠正不影响命令的反馈。
        let error = t
            .draft()
            .and_then(|d| d.error())
            .filter(|_| {
                t.focused()
                    .is_some_and(|id| self.form.links.contains_key(&id))
            })
            .map(str::to_owned);
        if let Some(message) = error {
            self.form.feedback(t, &message, true)?;
            self.form.draft_error = true;
        } else if self.form.draft_error {
            self.form.feedback(t, "", false)?;
        }
        Ok(changed)
    }

    fn apply(
        &mut self,
        t: &mut Tree,
        state: Option<&mut EditorState>,
        id: Id,
        event: &Intent,
    ) -> Result<bool, String> {
        let link = self
            .form
            .links
            .get(&id)
            .ok_or("Editor was removed.")?
            .clone();
        let step;
        let event = if let (Link::Field(at), Intent::Scrub { delta, finish }) = (&link, event) {
            let scale = t.view_metrics().ok_or("Layout is not ready.")?.1;
            let distance = (f64::from(*delta) / scale).round() as i32;
            if !finish {
                self.scrub(t, state.as_deref(), id, at, distance)?;
                return Ok(false);
            }
            step = Intent::Step(distance);
            &step
        } else {
            event
        };
        self.preview = None;
        let (changed, rebuild, feedback) = match link {
            Link::ReadOnly(..) => return Err("Read-only property.".into()),
            Link::Run(i) => {
                let (changed, result) = self.model.call(t, state, i)?;
                let op = &self.model.methods[i];
                let message = result.as_ref().map_or_else(
                    || format!("Ran {}", op.schema.name),
                    |v| format!("Result    {}", describe(v)),
                );
                (changed, true, message)
            }
            Link::Field(at) => {
                let (root, raw) = self.model.root(&at);
                let path = at.parse()?;
                let f = path
                    .writable_schema(root)
                    .map_err(|_| "Read-only property.")?;
                let current = path
                    .read(raw)
                    .map_err(|_| "Property is no longer available.")?;
                let value = values::change(&at, f, current, event, &self.assets, state.as_deref())?;
                let rebuild = matches!(current, Value::Enum { .. })
                    || f.asset.is_some()
                    || values::quoted(current) != values::quoted(&value);
                let changed = self.model.set(t, state, &at, value)?;
                (changed, rebuild, String::new())
            }
        };
        if rebuild {
            let new = Form::build(t, self.host, &self.model, &self.assets)?;
            t.destroy(self.form.root)?;
            self.form = new;
        } else {
            self.refresh(t)?;
        }
        self.form.feedback(t, &feedback, false)?;
        Ok(changed)
    }

    /// 运行时只刷新已挂载的只读变换值，保留折叠和滚动位置。
    pub(crate) fn refresh_play_transform(
        &mut self,
        t: &mut Tree,
        state: &EditorState,
    ) -> Result<(), String> {
        use xgc_reflect::Component;
        let id = xgc_world::Transform::ID.0;
        if !state.is_playing()
            || !self.model.locked
            || !matches!(&self.model.subject, Subject::Component { component, .. } if *component == id)
        {
            return Err("Select a Transform in Play.".into());
        }
        self.model = Model::component(state, id)?;
        self.refresh(t)
    }

    fn refresh(&self, t: &mut Tree) -> Result<(), String> {
        use values::Editor;
        for (&id, link) in &self.form.links {
            let at = match link {
                Link::Field(at) | Link::ReadOnly(at, _) => at,
                Link::Run(_) => continue,
            };
            let (root, raw) = self.model.root(at);
            let path = at.parse()?;
            let v = path.read(raw).map_err(|_| "Missing property.")?;
            if let Link::ReadOnly(_, caption) = link {
                present::label(t, id, present::readout(caption, v))?;
                continue;
            }
            let f = path.schema(root).map_err(|_| "Invalid property.")?;
            let (name, value) = match values::editor(&f.name, f, v, at.axis, &self.assets)? {
                Editor::Flag(flag) => ("toggle.checked", Value::Bool(flag.checked)),
                Editor::Float(number) => ("number.value", Value::F64(number.value)),
                Editor::Line(text) => ("text.value", Value::String(text.value)),
                Editor::Select(choice) => ("choice.index", Value::I64(choice.index.into())),
            };
            let path = FieldPath::parse(name).unwrap();
            if t.read(id, &path)? != value {
                t.write(id, &path, value)?;
            }
        }
        Ok(())
    }
}
