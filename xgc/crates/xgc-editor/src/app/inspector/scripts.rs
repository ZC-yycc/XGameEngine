//! 脚本挂载顺序就是派发顺序。行操作按下标定位，不能拿可能重复的文件名作键。
use super::{field_label_sense, field_menu, Binding, FieldControls, FieldEdit, ResourceField};
use crate::app::theme::{tool, Icon, GOLD, MUTED};
use eframe::egui::{self, Ui};
use xgc_reflect::{FieldSchema, Value};

pub(super) fn rows(
    ui: &mut Ui,
    schema: &FieldSchema,
    items: &[Value],
    path: &str,
    controls: FieldControls<'_>,
    field: ResourceField<'_>,
) -> Option<FieldEdit> {
    let element = schema.element.as_deref()?;
    let label = ui.add(
        egui::Label::new(format!("Script order  {}", items.len()))
            .sense(field_label_sense(controls)),
    );
    field_menu(label, schema, path, controls);
    let mut edit = None;
    ui.add_enabled_ui(controls.editable, |ui| {
        for (i, item) in items.iter().enumerate() {
            let slot = Binding::Script(Some(i));
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    let label = ui.add(
                        egui::Label::new(egui::RichText::new(format!("[{i}]")).color(MUTED))
                            .sense(field_label_sense(controls)),
                    );
                    field_menu(label, element, &slot.field_path(), controls);
                    // 先从右边排实际按钮，再把剩余宽度给文件名。估算文字宽度会逐帧推宽属性栏。
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let remove = tool(ui, Icon::Delete, "", GOLD, false)
                            .on_hover_text(format!("Remove {}", slot.field_path()))
                            .clicked();
                        let down = ui
                            .add_enabled(i + 1 < items.len(), egui::Button::new("Down"))
                            .clicked();
                        let up = ui.add_enabled(i > 0, egui::Button::new("Up")).clicked();
                        ResourceField { slot, ..field }
                            .draw(ui, item.as_string().unwrap_or_default());
                        if up || down || remove {
                            let mut next = items.to_vec();
                            if remove {
                                next.remove(i);
                            } else {
                                next.swap(i, if up { i - 1 } else { i + 1 });
                            }
                            edit = Some(FieldEdit {
                                path: path.into(),
                                value: Value::List(next),
                            });
                        }
                    });
                });
            });
        }
        ui.horizontal(|ui| field.draw(ui, ""));
    });
    edit
}
