//! 工程名与状态来自同一编辑会话。菜单、按钮和快捷键只排队一次。
#[cfg(test)]
mod tests;
use super::*;
use std::{cell::Cell, collections::HashMap, rc::Rc};
use xgc_reflect::{FieldPath, Value};
use xgc_ui::{
    input::{Action, Binding, Key, ModifiersState, Phase, Reply, Role},
    layout::{Flow, LayoutSpec, Length},
    Button, Choice, Container, Label,
};

#[derive(Clone, Copy)]
pub(super) enum Command {
    Playback(Control),
    ZoomGame,
    Windows,
    Layout(LayoutAction),
    Save,
    Undo,
    Redo,
    Stay,
    Discard,
}

pub(super) struct Bar {
    pending: Rc<Cell<Option<Command>>>,
    looks: HashMap<Id, Look<'static>>,
    buttons: Vec<(Id, Command)>,
    label: Option<Id>,
    pub(super) closing: bool,
    pub(super) feedback: Option<Result<String, String>>,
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

impl Bar {
    fn row(&mut self, t: &mut Tree, padding: f32) -> Result<Id, String> {
        let line = t.mount(t.root(), Container { gap: 6., padding })?;
        t.set_layout(
            line,
            LayoutSpec {
                flow: Flow::Row,
                height: Length::Fixed(26. + 2. * f64::from(padding)),
                ..Default::default()
            },
        )?;
        self.looks.insert(
            line,
            Look {
                face: Face::Panel,
                ..Default::default()
            },
        );
        Ok(line)
    }
    fn button(
        &mut self,
        t: &mut Tree,
        row: Id,
        text: &str,
        cmd: Command,
        w: f64,
        icon: Option<Icon>,
    ) -> Result<Id, String> {
        let id = t.mount(row, Button::new(text))?;
        width(t, id, Length::Fixed(w))?;
        let pending = self.pending.clone();
        t.on_input(id, move |event| {
            if event.phase == Phase::Target && matches!(event.action, Action::Activate { .. }) {
                pending.set(Some(cmd));
                return Reply::Handled;
            }
            Reply::Pass
        })?;
        self.looks.insert(
            id,
            Look {
                icon,
                ..Default::default()
            },
        );
        self.buttons.push((id, cmd));
        Ok(id)
    }
    pub(super) fn mount(
        t: &mut Tree,
        state: &EditorState,
        warning: Option<String>,
    ) -> Result<Self, String> {
        let mut bar = Self {
            pending: Default::default(),
            looks: HashMap::new(),
            buttons: Vec::new(),
            label: None,
            closing: false,
            feedback: warning.map(Err),
        };
        let row = bar.row(t, 6.)?;
        bar.button(t, row, "Window", Command::Windows, 102., Some(Icon::Layers))?;
        let items = [
            ("Save Layout", LayoutAction::Save),
            ("Load Layout", LayoutAction::Load),
            ("Reset Layout", LayoutAction::Authoring),
            ("Debug Layout", LayoutAction::Debug),
        ];
        let menu = t.mount(
            row,
            Choice::menu("Layout", items.iter().map(|(s, _)| s.to_string()).collect()),
        )?;
        width(t, menu, Length::Fixed(96.))?;
        let pending = bar.pending.clone();
        t.on_input(menu, move |e| {
            if let Action::Choose(i) = e.action {
                if let Some((_, action)) = items.get(*i) {
                    pending.set(Some(Command::Layout(*action)));
                }
            }
            Reply::Pass
        })?;
        let scene = state
            .current_scene()
            .or_else(|| state.path()?.file_stem()?.to_str())
            .unwrap_or("Untitled");
        let title = state
            .project_name()
            .map_or_else(|| scene.to_owned(), |name| format!("{name} / {scene}"));
        let label = t.mount(row, Label::new(title))?;
        width(t, label, Length::Fill(1.))?;
        bar.looks.insert(
            label,
            Look {
                face: Face::Heading,
                ..Default::default()
            },
        );
        for (title, control, icon) in [
            ("Play", Control::PlayStop, Icon::Play),
            ("Pause", Control::PauseResume, Icon::Pause),
            ("Step", Control::Step, Icon::Step),
            ("Mute", Control::Mute, Icon::Sound),
        ] {
            let id = bar.button(t, row, title, Command::Playback(control), 82., Some(icon))?;
            if let Some(modifier) = control.shortcut() {
                t.shortcut(id, Key::Character("p".into()), modifier)?;
            }
        }
        for (title, key, cmd, icon) in [
            ("Undo", "z", Command::Undo, Icon::Undo),
            ("Redo", "y", Command::Redo, Icon::Redo),
            ("Save", "s", Command::Save, Icon::Save),
        ] {
            let id = bar.button(t, row, title, cmd, 82., Some(icon))?;
            t.shortcut(id, Key::Character(key.into()), ModifiersState::CONTROL)?;
        }
        Ok(bar)
    }

    pub(super) fn footer(&mut self, t: &mut Tree) -> Result<(), String> {
        let row = self.row(t, 3.)?;
        let id = t.mount(row, Label::default())?;
        width(t, id, Length::Fill(1.))?;
        self.label = Some(id);
        self.button(t, row, "Keep Editing", Command::Stay, 0., None)?;
        self.button(t, row, "Discard and Close", Command::Discard, 0., None)?;
        Ok(())
    }

    pub(super) fn enqueue(&self, command: Command) {
        self.pending.set(Some(command));
    }
    pub(super) fn take(&self) -> Option<Command> {
        self.pending.take()
    }

    pub(super) fn sync(
        &mut self,
        t: &mut Tree,
        state: &EditorState,
        muted: bool,
        game: bool,
    ) -> Result<(), String> {
        let playing = state.is_playing();
        let paused = state.is_paused();
        let compact = t
            .view_metrics()
            .is_some_and(|(size, scale, _)| f64::from(size[0]) / scale < 1024.);
        for &(id, command) in &self.buttons {
            let enabled = match command {
                Command::Playback(control) => {
                    let (name, icon, span, enabled) = match control {
                        Control::PlayStop if playing => ("Stop", Icon::Stop, 82., true),
                        Control::PlayStop => ("Play", Icon::Play, 82., !self.closing),
                        Control::PauseResume if paused => ("Resume", Icon::Play, 100., true),
                        Control::PauseResume => ("Pause", Icon::Pause, 100., playing),
                        Control::Step => ("Step", Icon::Step, 82., paused),
                        Control::Mute if muted => ("Unmute", Icon::Sound, 98., true),
                        Control::Mute => ("Mute", Icon::Sound, 98., true),
                    };
                    width(t, id, Length::Fixed(if compact { 32. } else { span }))?;
                    let label = if compact { "" } else { name };
                    if t.get::<Button>(id).unwrap().label != label {
                        t.write(
                            id,
                            &FieldPath::parse("button.label").unwrap(),
                            Value::String(label.into()),
                        )?;
                    }
                    if t.accessible_name(id) != Some(name) {
                        t.bind(
                            id,
                            Binding {
                                role: Role::Button,
                                name: name.into(),
                                ..Default::default()
                            },
                        )?;
                    }
                    let look = self.looks.get_mut(&id).unwrap();
                    look.icon = Some(icon);
                    look.selected = control == Control::Mute && muted;
                    enabled
                }
                Command::Undo => !playing && state.can_undo(),
                Command::Redo => !playing && state.can_redo(),
                Command::Save => !playing && state.is_dirty() && state.path().is_some(),
                Command::Stay | Command::Discard => {
                    let span = if !self.closing {
                        0.
                    } else if matches!(command, Command::Stay) {
                        118.
                    } else {
                        164.
                    };
                    width(t, id, Length::Fixed(span))?;
                    self.closing
                }
                _ => true,
            };
            if t.get::<Button>(id).unwrap().enabled != enabled {
                t.write(
                    id,
                    &FieldPath::parse("button.enabled").unwrap(),
                    Value::Bool(enabled),
                )?;
            }
        }
        let id = self.label.unwrap();
        let (text, face) = if self.closing {
            let caption = if state.path().is_some() {
                "Save your changes or discard them to close."
            } else {
                "Close without saving this untitled scene?"
            };
            (caption.into(), Face::Error)
        } else {
            match &self.feedback {
                Some(Err(e)) => (e.clone(), Face::Error),
                Some(Ok(s)) => (s.clone(), Face::Normal),
                None if playing => {
                    let mode = if paused { "Paused" } else { "Playing" };
                    let step = state.play_log.step;
                    let dt = state.play.as_ref().unwrap().runner.fixed_dt() * 1000.;
                    let owner = if paused {
                        ""
                    } else if game {
                        "    Game input    Shift+Esc to release"
                    } else {
                        "    Editor input"
                    };
                    let audio = if muted { "    Muted" } else { "" };
                    (
                        format!("{mode}    Step {step}    Fixed step {dt:.2} ms{owner}{audio}"),
                        Face::Heading,
                    )
                }
                None => {
                    let count = state.world().len();
                    let noun = if count == 1 { "entity" } else { "entities" };
                    let change = if state.is_dirty() {
                        "    Unsaved changes"
                    } else {
                        ""
                    };
                    (format!("{count} {noun}{change}"), Face::Muted)
                }
            }
        };
        self.looks.insert(
            id,
            Look {
                face,
                ..Default::default()
            },
        );
        if t.get::<Label>(id).unwrap().text != text {
            t.write(
                id,
                &FieldPath::parse("label.text").unwrap(),
                Value::String(text),
            )?;
        }
        Ok(())
    }
    pub(super) fn look(&self, id: Id) -> Option<Look<'static>> {
        self.looks.get(&id).copied()
    }
}
