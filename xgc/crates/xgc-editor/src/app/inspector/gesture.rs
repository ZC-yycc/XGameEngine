//! 单选和多选只合并同一数值控件连续拖动的改动，撤销或保存切断手势。
use super::{egui, FieldEdit};
use crate::EditorState;
use xgc_base::EntityId;
use xgc_world::Plan;

pub(super) fn field(
    ui: &egui::Ui,
    state: &mut EditorState,
    entity: EntityId,
    component: u32,
    field: FieldEdit,
) -> Result<(), String> {
    let plan = state.field_plan(entity, component, &field.path, field.value)?;
    apply(ui, state, &plan)
}

pub(super) fn apply(ui: &egui::Ui, state: &mut EditorState, plan: &Plan) -> Result<(), String> {
    if plan.is_empty() && plan.is_valid() {
        return Ok(());
    }
    let Some((widget, pressed)) = ui
        .ctx()
        .dragged_id()
        .zip(ui.input(|i| i.pointer.press_start_time()))
    else {
        return state.apply_edit_plan(plan);
    };
    let key = widget.with("property-gesture");
    let stamp = (pressed.to_bits(), state.world().revision());
    if ui.data(|data| data.get_temp::<(u64, u64)>(key)) == Some(stamp) {
        state.apply_gesture_plan(plan)?;
    } else {
        state.apply_edit_plan(plan)?;
    }
    ui.data_mut(|data| data.insert_temp(key, (stamp.0, state.world().revision())));
    Ok(())
}
