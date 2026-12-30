//! 局部变换剪辑独占该对象的基础动画。保留原始值供检查，解除绑定后才允许编辑。
use super::{egui, ComponentRow, EditorApp, MUTED};
use crate::app::windows::Tab;
use xgc_world::{AnimationLayers, AnimationState, Animator, Component};

pub(super) fn prepare(component: &mut ComponentRow) -> bool {
    if component.id != Animator::ID.0
        || !component.fields.iter().any(|f| {
            f.schema.name == "transform_clip" && f.value.as_string().is_some_and(|s| !s.is_empty())
        })
    {
        return false;
    }
    for field in &mut component.fields {
        if matches!(field.schema.name.as_str(), "clip" | "root_motion") {
            field.schema.read_only = true;
        }
    }
    true
}

impl EditorApp<'_> {
    pub(super) fn animation_controls(
        &mut self,
        ui: &mut egui::Ui,
        component: u32,
        selected: bool,
        bound: bool,
        editable: bool,
    ) -> bool {
        let open = |ui: &mut egui::Ui, button: &str| {
            ui.add_enabled(selected, egui::Button::new(button))
                .on_disabled_hover_text("Select this object first")
                .clicked()
        };
        if component != Animator::ID.0 {
            if (component == AnimationState::ID.0 || component == AnimationLayers::ID.0)
                && open(ui, "Open Animator")
            {
                self.open_tab(Tab::Animator);
            }
            return false;
        }
        let mut detach = false;
        ui.horizontal_wrapped(|ui| {
            if open(ui, "Open Animation") {
                self.open_tab(Tab::Animation);
            }
            if bound && editable {
                detach = ui
                    .add_enabled(selected, egui::Button::new("Clear Transform Clip"))
                    .on_disabled_hover_text("Select this object first")
                    .on_hover_text("Reset the clock and keep the file. Undo restores the binding.")
                    .clicked();
            }
        });
        if bound && editable {
            ui.colored_label(MUTED, "Model clip and root motion locked");
        }
        detach
    }
}
