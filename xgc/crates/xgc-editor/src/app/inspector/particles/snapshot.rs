//! 无效输入只留在文本框，解析通过后显式提交。字段详情仍可复制路径、还原预制体。
use super::{details, egui, FieldControls, ParticleConfig, Ui, Value, GOLD};
use crate::FieldRow;

pub(in crate::app) struct Draft {
    pub(in crate::app) entity: xgc_base::EntityId,
    source: String,
    pub(in crate::app) text: String,
}

pub(super) fn draw(
    ui: &mut Ui,
    field: &FieldRow,
    controls: FieldControls<'_>,
    invalid: bool,
    entity: xgc_base::EntityId,
    draft: &mut Option<Draft>,
) -> Option<String> {
    let Value::String(raw) = &field.value else {
        return None;
    };
    let result = egui::CollapsingHeader::new("Raw configuration")
        .default_open(invalid)
        .open(
            draft
                .as_ref()
                .is_some_and(|d| d.entity == entity)
                .then_some(true),
        )
        .show(ui, |ui| {
            if draft.as_ref().is_some_and(|d| d.entity != entity) {
                ui.colored_label(GOLD, "Finish the other particle draft first.");
                return None;
            }
            let mut text = draft
                .as_ref()
                .map_or_else(|| raw.clone(), |d| d.text.clone());
            let stale = draft.as_ref().is_some_and(|d| d.source != *raw);
            let edited = ui
                .add_enabled(
                    controls.editable,
                    egui::TextEdit::multiline(&mut text)
                        .desired_width(ui.available_width())
                        .desired_rows(3),
                )
                .changed();
            if edited && controls.editable {
                if &text == raw {
                    *draft = None;
                } else {
                    draft
                        .get_or_insert_with(|| Draft {
                            entity,
                            source: raw.clone(),
                            text: String::new(),
                        })
                        .text
                        .clone_from(&text);
                }
            }
            let changed = draft.is_some();
            let valid = ParticleConfig::parse_for_edit(&text).is_ok();
            if stale {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "Source changed. Undo the edit or copy your draft before canceling.",
                        )
                        .color(GOLD),
                    )
                    .wrap(),
                );
            } else if !valid {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("Check syntax, values, key order and unknown fields.")
                            .color(GOLD),
                    )
                    .wrap(),
                );
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        changed && !stale && controls.editable && valid,
                        egui::Button::new("Apply Config"),
                    )
                    .clicked()
                {
                    return Some(text);
                }
                if ui
                    .add_enabled(changed, egui::Button::new("Cancel"))
                    .clicked()
                {
                    *draft = None;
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
