//! 多选的相对变换与共有字段的绝对赋值分开。参数按当前选择保存，按钮各自提交一步。
use super::{egui, EditorState, MUTED};
use xgc_world::{SelectionTransform, WorldRotation};

#[derive(Clone)]
struct Steps {
    meters: f32,
    degrees: f32,
    scale: f32,
}

impl Default for Steps {
    fn default() -> Self {
        Self {
            meters: 1.,
            degrees: 90.,
            scale: 2.,
        }
    }
}

pub(super) fn controls(ui: &mut egui::Ui, scope: egui::Id) -> Option<SelectionTransform> {
    let mut result = None;
    let id = scope.with("transform-selection");
    egui::CollapsingHeader::new("Transform Selection")
        .id_salt(id)
        .show(ui, |ui| {
            let mut steps = ui
                .data_mut(|d| d.remove_temp::<Steps>(id))
                .unwrap_or_default();
            ui.colored_label(MUTED, "World axes   /   Center of root pivots");
            for rotate in [false, true] {
                ui.horizontal_wrapped(|ui| {
                    let (label, value, unit, speed) = if rotate {
                        ("Rotate", &mut steps.degrees, "°", 1.)
                    } else {
                        ("Move", &mut steps.meters, " m", 0.1)
                    };
                    ui.add_sized(
                        [66., 22.],
                        egui::DragValue::new(value).speed(speed).suffix(unit),
                    )
                    .on_hover_text("Drag to adjust or type a signed value");
                    for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
                        if ui.button(format!("{label} {axis}")).clicked() {
                            let mut direction = [0.; 3];
                            direction[i] = if rotate { 1. } else { *value };
                            result = Some(if rotate {
                                SelectionTransform::Rotate(WorldRotation {
                                    axis: direction,
                                    degrees: *value,
                                })
                            } else {
                                SelectionTransform::Move(direction)
                            });
                        }
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.add_sized(
                    [66., 22.],
                    egui::DragValue::new(&mut steps.scale)
                        .speed(0.02)
                        .suffix("×")
                        .range(0.001..=1000.),
                );
                if ui
                    .button("Scale Group")
                    .on_hover_text("Scale sizes and distances from the center")
                    .clicked()
                {
                    result = Some(SelectionTransform::Scale(steps.scale));
                }
                if ui.button("Reset Steps").clicked() {
                    steps = Steps::default();
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
                    if ui
                        .button(format!("Align {axis}"))
                        .on_hover_text("Align root pivots to their mean world coordinate")
                        .clicked()
                    {
                        result = Some(SelectionTransform::Align(i));
                    }
                }
            });
            ui.data_mut(|d| d.insert_temp(id, steps));
        });
    result
}

pub(super) fn apply(state: &mut EditorState, action: SelectionTransform) -> Result<String, String> {
    if state.is_playing() || state.group().is_empty() {
        return Err("Select multiple objects outside Play.".into());
    }
    let plan = state
        .world()
        .plan_selection_transform(state.group(), action)?;
    if !plan.is_valid() {
        return Err("Cannot apply this selection transform. Check the hierarchy.".into());
    }
    if plan.is_empty() {
        return Ok("Selection unchanged.".into());
    }
    state.apply_edit_plan(&plan)?;
    Ok("Selection transformed. Undo to restore.".into())
}
