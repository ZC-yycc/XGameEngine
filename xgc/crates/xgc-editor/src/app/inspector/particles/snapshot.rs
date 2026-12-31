//! 无效输入只留在文本框，解析通过后显式提交。字段详情仍可复制路径、还原预制体。
use super::{details, egui, FieldControls, ParticleConfig, Ui, Value, GOLD};
use crate::FieldRow;

pub(super) fn draw(
    ui: &mut Ui,
    field: &FieldRow,
    controls: FieldControls<'_>,
    invalid: bool,
    drafts: &mut crate::particle_ops::Drafts,
) -> Option<String> {
    let Value::String(raw) = &field.value else {
        return None;
    };
    let result = egui::CollapsingHeader::new("Raw configuration")
        .default_open(invalid)
        .show(ui, |ui| {
            let state = controls.state;
            let draft = drafts.current(state);
            let mut text = draft.map_or_else(|| raw.clone(), |d| d.text.clone());
            ui.add_enabled(
                controls.editable,
                egui::TextEdit::multiline(&mut text)
                    .desired_width(ui.available_width())
                    .desired_rows(3),
            );
            if controls.editable && text != draft.map_or(raw.as_str(), |d| &d.text) {
                drafts.edit(state, text.clone());
            }
            let pending = drafts.current(state);
            let changed = pending.is_some();
            let stale = pending.is_some_and(|d| d.source != *raw);
            if stale {
                ui.colored_label(
                    GOLD,
                    "Source changed. Undo the change or copy your draft before canceling.",
                );
            }
            let parsed = ParticleConfig::parse_for_edit(&text);
            if let Err(ref reason) = parsed {
                ui.add(egui::Label::new(egui::RichText::new(reason).color(GOLD)).wrap());
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        changed && !stale && controls.editable && parsed.is_ok(),
                        egui::Button::new("Apply Config"),
                    )
                    .clicked()
                {
                    return drafts.take_valid(state);
                }
                if ui
                    .add_enabled(changed, egui::Button::new("Cancel"))
                    .clicked()
                {
                    drafts.cancel(state);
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
