//! 画中画与属性区共用同一份检查状态。各窗口只消费本树的控件事件。
use super::*;
use std::{cell::Cell, rc::Rc};
use xgc_reflect::{Component, FieldPath, Value};
use xgc_ui::{
    input::{Action, Binding, MouseButton, Phase, Reply, Role},
    layout::{Flow, LayoutSpec, Length},
    Button, Choice, Container, Label,
};
use xgc_world::{Script, Transform};

#[derive(Clone, Copy)]
enum Command {
    Pin,
    Close,
    Locate,
    Toggle,
    Inspect,
    Back,
}

#[derive(Default)]
struct Actions(Rc<Cell<Option<Command>>>);
impl Actions {
    fn button(
        &self,
        t: &mut Tree,
        parent: Id,
        name: &str,
        command: Command,
        width: f64,
        icon: bool,
    ) -> Result<Id, String> {
        let id = t.mount(parent, Button::new(if icon { "" } else { name }))?;
        t.bind(
            id,
            Binding {
                role: Role::Button,
                name: name.into(),
                ..Default::default()
            },
        )?;
        fixed(t, id, width)?;
        let queue = self.0.clone();
        t.on_input(id, move |e| {
            if e.phase == Phase::Target && matches!(e.action, Action::Activate { .. }) {
                queue.set(Some(command));
                return Reply::Handled;
            }
            Reply::Pass
        })?;
        Ok(id)
    }
}
fn fixed(t: &mut Tree, id: Id, width: f64) -> Result<(), String> {
    t.set_layout(
        id,
        LayoutSpec {
            width: Length::Fixed(width),
            ..Default::default()
        },
    )?;
    Ok(())
}
fn row(t: &mut Tree, host: Id) -> Result<Id, String> {
    let r = t.mount(
        host,
        Container {
            gap: 4.,
            padding: 0.,
        },
    )?;
    t.set_layout(
        r,
        LayoutSpec {
            height: Length::Fixed(t.view_metrics().unwrap().2.control_height),
            flow: Flow::Row,
            ..Default::default()
        },
    )?;
    Ok(r)
}
fn label(t: &mut Tree, id: Id, text: &str) -> Result<(), String> {
    if t.get::<Label>(id).unwrap().text != text {
        t.write(
            id,
            &FieldPath::parse("label.text").unwrap(),
            Value::String(text.into()),
        )?;
    }
    Ok(())
}
pub(in super::super) struct Overlay {
    pub root: Id,
    pub image: Id,
    pub pin: Id,
    pub close: Id,
    target: EntityId,
    title: Id,
    aspect: Id,
    actions: Actions,
}

impl Overlay {
    fn mount(
        t: &mut Tree,
        body: Id,
        target: EntityId,
        title: &str,
        index: usize,
    ) -> Result<Self, String> {
        let actions = Actions::default();
        let root = t.mount(
            body,
            Container {
                padding: 3.,
                gap: 3.,
            },
        )?;
        // 包括标题边缘在内，预览区域独占滚轮和非左键按下，不能把它们交给场景机位。
        t.on_input(root, |e| match e.action {
            Action::Scroll(_)
            | Action::Down {
                button: MouseButton::Right | MouseButton::Middle,
                ..
            } => Reply::Handled,
            _ => Reply::Pass,
        })?;
        let bar = row(t, root)?;
        let title = t.mount(bar, Label::new(title))?;
        t.set_layout(
            title,
            LayoutSpec {
                width: Length::Fill(1.),
                ..Default::default()
            },
        )?;
        let mut selector = Choice::new(
            "Preview aspect ratio",
            ASPECTS.iter().map(|a| a.0.to_owned()).collect(),
        );
        selector.index = index as u32;
        let aspect = t.mount(bar, selector)?;
        fixed(t, aspect, 76.)?;
        let pin = actions.button(t, bar, "Pin camera", Command::Pin, 32., true)?;
        let close = actions.button(t, bar, "Close preview", Command::Close, 32., true)?;
        let image = actions.button(t, root, "Select camera", Command::Locate, 0., true)?;
        t.set_layout(
            image,
            LayoutSpec {
                height: Length::Fill(1.),
                ..Default::default()
            },
        )?;
        Ok(Self {
            target,
            root,
            title,
            aspect,
            pin,
            close,
            image,
            actions,
        })
    }

    pub fn arrange(
        slot: &mut Option<Self>,
        t: &mut Tree,
        body: Id,
        area: [u32; 2],
        target: Option<EntityId>,
        title: &str,
        preview: &Preview,
    ) -> Result<(), String> {
        let (_, scale, theme) = t.view_metrics().unwrap();
        let [w, h] = area.map(|x| f64::from(x) / scale);
        let target = target.filter(|_| w >= 162. && h >= 104.);
        if slot.as_ref().is_some_and(|o| Some(o.target) != target) {
            t.destroy(slot.take().unwrap().root)?;
        }
        let Some(id) = target else { return Ok(()) };
        if slot.is_none() {
            *slot = Some(Self::mount(t, body, id, title, preview.aspect)?);
        }
        let panel = slot.as_ref().unwrap();
        label(t, panel.title, title)?;
        let width = w.min(312.);
        // 小视口让出取景方向框所在的中段，保留标题行与最小画面，缩放只在绘制时发生。
        let header = theme.control_height + 9.;
        let height = (width * 9. / 16. + header).min((h / 3.).max(header + 32.));
        t.set_layout(
            panel.root,
            LayoutSpec {
                width: Length::Fixed(width),
                height: Length::Fixed(height),
                ..Default::default()
            },
        )?;
        Ok(())
    }

    pub fn input(&self, t: &Tree, state: &mut EditorState, preview: &mut Preview) -> bool {
        if preview.target(state) != Some(self.target) {
            self.actions.0.take();
            return false;
        }
        let index = t.get::<Choice>(self.aspect).unwrap().index as usize;
        let changed = index != preview.aspect;
        preview.aspect = index;
        match self.actions.0.take() {
            Some(Command::Locate) => state.select(Some(self.target)),
            Some(Command::Close) => {
                preview.pinned = None;
                preview.hidden = state.selected();
            }
            Some(Command::Pin) => {
                preview.hidden = None;
                preview.pinned = (preview.pinned != Some(self.target)).then_some(self.target);
            }
            _ => return changed,
        }
        true
    }

    pub fn finish(&self, t: &mut Tree, preview: &Preview) -> Result<(), String> {
        let message = preview.error.as_deref().unwrap_or_default();
        if t.get::<Button>(self.image).unwrap().label != message {
            t.write(
                self.image,
                &FieldPath::parse("button.label").unwrap(),
                Value::String(message.to_owned()),
            )?;
        }
        Ok(())
    }
    pub fn look<'a>(&self, id: Id, preview: &'a Preview) -> Option<Look<'a>> {
        let mut style = Look::default();
        if id == self.root {
            style.face = Face::Panel;
        } else if id == self.title {
            style.icon = Some(Icon::Camera);
        } else if id == self.pin {
            style.icon = Some(Icon::Pin);
            style.selected = preview.pinned == Some(self.target);
        } else if id == self.close {
            style.icon = Some(Icon::Close);
        } else if id == self.image {
            if let Some(pic) = &preview.picture {
                style.viewport = Some(pic);
            }
            if preview.error.is_some() {
                style.face = Face::Error;
            }
        } else {
            return None;
        }
        Some(style)
    }
}

pub(in super::super) struct InspectorTools {
    pub root: Id,
    pub preview: Id,
    pub inspect: Id,
    pub back: Id,
    status: Id,
    component: Option<Id>,
    actions: Actions,
}

pub(super) fn status(state: &EditorState, id: EntityId) -> String {
    let world = state.world();
    let Some(camera) = camera(world, id) else {
        return "Camera removed".into();
    };
    if !camera.active {
        return "Inactive".into();
    }
    match world.active_camera() {
        Some((game, ..)) if game == id => "Game camera".into(),
        Some((game, ..)) => format!("Game uses #{game}"),
        None => "No active camera".into(),
    }
}
impl InspectorTools {
    pub fn mount(
        t: &mut Tree,
        body: Id,
        state: &EditorState,
        id: EntityId,
        pose: bool,
    ) -> Result<Self, String> {
        let actions = Actions::default();
        let root = t.mount(
            body,
            Container {
                padding: 4.,
                gap: 4.,
            },
        )?;
        let bar = row(t, root)?;
        let preview = actions.button(t, bar, "Preview", Command::Toggle, 88., false)?;
        let inspect = actions.button(t, bar, "Show Frustum", Command::Inspect, 124., false)?;
        let back = actions.button(t, bar, "Previous view", Command::Back, 32., true)?;
        let info = row(t, root)?;
        let component = if pose {
            let choice = t.mount(
                info,
                Choice::new(
                    "Inspect component",
                    vec!["Camera".into(), "Transform".into()],
                ),
            )?;
            fixed(t, choice, 128.)?;
            Some(choice)
        } else {
            None
        };
        let status = t.mount(info, Label::new(status(state, id)))?;
        t.set_layout(
            status,
            LayoutSpec {
                width: Length::Fill(1.),
                ..Default::default()
            },
        )?;
        let world = state.world();
        if let Some(script) = world.key(id).and_then(|k| world.get::<Script>(k)) {
            if let Some(path) = script.paths.first() {
                let caption = state
                    .asset_paths()
                    .resolve(path)
                    .ok()
                    .and_then(|p| {
                        p.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .unwrap_or_else(|| path.clone());
                t.mount(root, Label::new(&caption))?;
            }
        }
        Ok(Self {
            root,
            preview,
            inspect,
            back,
            status,
            component,
            actions,
        })
    }
    pub fn sync(&self, t: &mut Tree, state: &EditorState, id: EntityId) -> Result<(), String> {
        label(t, self.status, &status(state, id))
    }
    pub fn component(&self, t: &Tree) -> u32 {
        if self
            .component
            .is_some_and(|id| t.get::<Choice>(id).unwrap().index == 1)
        {
            Transform::ID.0
        } else {
            Camera::ID.0
        }
    }
    pub fn input(&self, state: &mut EditorState, id: EntityId, preview: &mut Preview) -> bool {
        let Some(command) = self.actions.0.take() else {
            return false;
        };
        if state.is_playing() || camera(state.world(), id).is_none() {
            return false;
        }
        match command {
            Command::Toggle => {
                preview.hidden = (preview.target(state) == Some(id)).then_some(id);
                preview.pinned =
                    (preview.hidden.is_none() && state.selected() != Some(id)).then_some(id);
            }
            Command::Inspect => {
                preview.pinned = (state.selected() != Some(id)).then_some(id);
                preview.hidden = None;
                if let Ok(lens) = Lens::read(state.world(), id, preview.size()) {
                    if let Some(view) = state.scene_view() {
                        view.orbit.inspect_camera(lens.view.1, lens.forward());
                    }
                }
            }
            Command::Back => {
                if let Some(view) = state.scene_view() {
                    view.orbit.revisit(false);
                }
            }
            _ => return false,
        }
        true
    }
    pub fn look(&self, item: Id, visible: bool) -> Option<Look<'static>> {
        if self.preview == item {
            return Some(Look {
                selected: visible,
                ..Default::default()
            });
        }
        if self.inspect == item {
            return Some(Look {
                face: Face::Column,
                ..Default::default()
            });
        }
        if self.back == item {
            return Some(Look {
                icon: Some(Icon::Previous),
                ..Default::default()
            });
        }
        (self.status == item).then_some(Look {
            face: Face::Muted,
            ..Default::default()
        })
    }
}
