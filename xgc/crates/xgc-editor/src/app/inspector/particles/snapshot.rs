//! 无效输入只留在文本框，解析通过后显式提交。字段详情仍可复制路径、还原预制体。
use super::{details, egui, FieldControls, ParticleConfig, Ui, Value, GOLD};
use crate::FieldRow;

pub(super) fn draw(
    ui: &mut Ui,
    field: &FieldRow,
    controls: FieldControls<'_>,
    invalid: bool,
) -> Option<String> {
    let Value::String(raw) = &field.value else {
        return None;
    };
    let result = egui::CollapsingHeader::new("Raw configuration")
        .default_open(invalid)
        .show(ui, |ui| {
            let id = ui.make_persistent_id(("config-draft", raw));
            let mut text = ui
                .data(|d| d.get_temp::<String>(id))
                .unwrap_or_else(|| raw.clone());
            ui.add_enabled(
                controls.editable,
                egui::TextEdit::multiline(&mut text)
                    .desired_width(ui.available_width())
                    .desired_rows(3),
            );
            let changed = text != *raw;
            if changed {
                ui.data_mut(|d| d.insert_temp(id, text.clone()));
            } else {
                ui.data_mut(|d| d.remove::<String>(id));
            }
            let parsed = ParticleConfig::parse_for_edit(&text);
            if let Err(ref reason) = parsed {
                ui.add(egui::Label::new(egui::RichText::new(reason).color(GOLD)).wrap());
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        changed && controls.editable && parsed.is_ok(),
                        egui::Button::new("Apply Config"),
                    )
                    .clicked()
                {
                    ui.data_mut(|d| d.remove::<String>(id));
                    return Some(text);
                }
                if ui
                    .add_enabled(changed, egui::Button::new("Cancel"))
                    .clicked()
                {
                    ui.data_mut(|d| d.remove::<String>(id));
                    ui.ctx().request_repaint();
                }
                if ui.button("Field Details").clicked() {
                    if let Some(ctx) = controls.context {
                        ctx.toggle("config", controls.editable);
                    }
                }
                None
            })
            .inner
        });
    super::super::field_menu(result.header_response, &field.schema, "config", controls);
    details::show(ui, controls, &field.schema, "config", &field.value, None);
    result.body_returned.flatten()
}
