//! Preferences 中的个人布局命令。入口与 Window 菜单可以共用同一组动作。
use super::{Kind, LayoutFile, PanelId, Preset, Workspace};
use std::{cell::Cell, rc::Rc};
use xgc_reflect::{FieldPath, Value};
use xgc_ui::{
    input::{Action, Phase, Reply},
    layout::{Flow, LayoutSpec, Length},
    visual::{Face, Look},
    Button, Container, Label, WidgetId, WidgetTree,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutAction {
    Save,
    Load,
    Authoring,
    Debug,
}
impl LayoutAction {
    pub fn apply<T>(
        self,
        file: &LayoutFile,
        w: &mut Workspace<T>,
        init: impl FnMut(PanelId, Kind) -> T,
    ) -> Result<&'static str, String> {
        Ok(match self {
            Self::Save => {
                file.save(w)?;
                "Layout saved on this device"
            }
            Self::Load => {
                file.load(w, init)?;
                "Saved layout restored"
            }
            Self::Authoring => {
                w.preset(Preset::Authoring);
                "Default layout applied"
            }
            Self::Debug => {
                w.preset(Preset::Debug);
                "Debug layout applied"
            }
        })
    }
}

pub struct LayoutControls {
    pending: Rc<Cell<Option<LayoutAction>>>,
    buttons: Vec<(LayoutAction, WidgetId)>,
    status: WidgetId,
    error: bool,
}

impl LayoutControls {
    pub fn mount(t: &mut WidgetTree, parent: WidgetId) -> Result<Self, String> {
        let pending = Rc::new(Cell::new(None));
        let mut buttons = Vec::new();
        for row in [
            [
                (LayoutAction::Save, "Save Layout"),
                (LayoutAction::Load, "Load Layout"),
            ],
            [
                (LayoutAction::Authoring, "Reset Layout"),
                (LayoutAction::Debug, "Debug Layout"),
            ],
        ] {
            let bar = t.mount(
                parent,
                Container {
                    padding: 0.,
                    gap: 6.,
                },
            )?;
            t.set_layout(
                bar,
                LayoutSpec {
                    flow: Flow::Row,
                    ..Default::default()
                },
            )?;
            for (action, title) in row {
                let command = pending.clone();
                let id = t.mount(bar, Button::new(title))?;
                t.set_layout(
                    id,
                    LayoutSpec {
                        width: Length::Fill(1.),
                        ..Default::default()
                    },
                )?;
                t.on_input(id, move |e| {
                    if e.phase == Phase::Target && matches!(e.action, Action::Activate { .. }) {
                        command.set(Some(action));
                        return Reply::Handled;
                    }
                    Reply::Pass
                })?;
                buttons.push((action, id));
            }
        }
        let status = t.mount(parent, Label::new(""))?;
        Ok(Self {
            pending,
            buttons,
            status,
            error: false,
        })
    }
    pub fn take(&self) -> Option<LayoutAction> {
        self.pending.take()
    }
    pub fn button(&self, action: LayoutAction) -> WidgetId {
        self.buttons.iter().find(|(a, _)| *a == action).unwrap().1
    }
    pub fn feedback(
        &mut self,
        t: &mut WidgetTree,
        result: Result<&str, &str>,
    ) -> Result<(), String> {
        self.error = result.is_err();
        t.write(
            self.status,
            &FieldPath::parse("label.text").unwrap(),
            Value::String(result.unwrap_or_else(|s| s).into()),
        )?;
        Ok(())
    }
    pub fn look(&self, id: WidgetId) -> Look<'static> {
        if id != self.status {
            return Look::default();
        }
        Look {
            face: if self.error { Face::Error } else { Face::Muted },
            ..Default::default()
        }
    }
}
