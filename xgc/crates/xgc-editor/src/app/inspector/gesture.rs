//! 把输入层的连续拖动交给同一份字段事务。一次只保留当前指针所操作的字段。
use super::{egui, EditorApp, FieldEdit};
use crate::properties::{Change, FieldTransaction};
use xgc_base::EntityId;

pub(in crate::app) struct Drag {
    widget: egui::Id,
    pressed: f64,
    field: FieldTransaction,
}

impl EditorApp<'_> {
    pub(super) fn edit_property(
        &mut self,
        ui: &egui::Ui,
        entity: EntityId,
        component: u32,
        field: FieldEdit,
    ) -> Result<(), String> {
        self.commit_property(
            ui,
            Some(entity),
            component,
            &field.path,
            Change::Adjust(field.value),
        )?;
        Ok(())
    }

    pub(super) fn commit_property(
        &mut self,
        ui: &egui::Ui,
        entity: Option<EntityId>,
        component: u32,
        path: &str,
        change: Change,
    ) -> Result<usize, String> {
        let input = ui
            .ctx()
            .dragged_id()
            .zip(ui.input(|i| i.pointer.press_start_time()));
        if let Some((widget, pressed)) = input {
            if let Some(drag) = self
                .property_drag
                .as_mut()
                .filter(|drag| drag.pressed == pressed)
            {
                if drag.widget != widget || !drag.field.matches(entity, component, path) {
                    return Err("Release the pointer before editing another field.".into());
                }
                return drag.field.commit(&mut self.state, change);
            }
            let drag = self.property_drag.insert(Drag {
                widget,
                pressed,
                field: FieldTransaction::begin(&self.state, entity, component, path.into()),
            });
            return drag.field.commit(&mut self.state, change);
        }
        FieldTransaction::begin(&self.state, entity, component, path.into())
            .commit(&mut self.state, change)
    }
}
