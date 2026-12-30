//! 只读源码按可见行绘制。首次选择时定位到编译器报告的行，之后由用户控制滚动。
use super::{AXES, FIELD, GREEN, INK, MUTED};
use crate::resource_ops::ScriptPreview;
use eframe::egui::{self, RichText, Ui};

mod reader;
pub(super) use reader::Reader;

pub(super) fn status(ui: &mut Ui, script: &ScriptPreview) -> Option<usize> {
    let line = script
        .error
        .as_ref()
        .and_then(|e| e.span.as_ref())
        .map(|s| s.line as usize);
    ui.horizontal(|ui| {
        if let Some(e) = &script.error {
            let label = line.map_or_else(
                || "Compile failed".to_owned(),
                |i| format!("Syntax error at line {i}"),
            );
            ui.colored_label(AXES[0], label);
            ui.add(egui::Label::new(RichText::new(&e.message).color(AXES[0])).truncate())
                .on_hover_text(e.to_string());
        } else {
            ui.colored_label(GREEN, "Syntax OK   Not executed");
            ui.colored_label(MUTED, format!("{} lines", script.lines.len()));
        }
    });
    line
}

pub(super) fn draw(ui: &mut Ui, path: &str, script: &ScriptPreview, reveal: bool) -> bool {
    let line = status(ui, script);
    lines(ui, path, script, line, reveal, 5.);
    super::tool(ui, super::Icon::Full, "Expand source", super::BLUE, false)
        .on_hover_text("Read and search the complete file without running it")
        .clicked()
}

pub(in crate::app) fn lines(
    ui: &mut Ui,
    path: &str,
    script: &ScriptPreview,
    line: Option<usize>,
    reveal: bool,
    rows: f32,
) {
    egui::Frame::none()
        .fill(FIELD)
        .inner_margin(4.)
        .show(ui, |ui| {
            let height = ui.text_style_height(&egui::TextStyle::Monospace).ceil();
            // 保持每行实际高度与虚拟滚动步长一致，尤其是末尾的语法诊断。
            ui.spacing_mut().interact_size.y = height;
            ui.spacing_mut().item_spacing.y = 2.;
            let mut scroll = egui::ScrollArea::both()
                .id_salt(("script-preview", path))
                .auto_shrink([false, false])
                .max_height((height + 2.) * rows - 2.);
            if reveal {
                let start = line.unwrap_or(1).min(script.lines.len()).saturating_sub(3);
                scroll = scroll.scroll_offset(egui::vec2(
                    0.,
                    start as f32 * (height + ui.spacing().item_spacing.y),
                ));
            }
            scroll.show_rows(ui, height, script.lines.len(), |ui, range| {
                for i in range {
                    let end = script
                        .lines
                        .get(i + 1)
                        .copied()
                        .unwrap_or(script.source.len());
                    let code = script.source[script.lines[i]..end].trim_end_matches(['\n', '\r']);
                    let bad = line == Some(i + 1);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{:>4}", i + 1))
                                .monospace()
                                .color(if bad { AXES[0] } else { MUTED }),
                        );
                        ui.add(
                            egui::Label::new(RichText::new(code).monospace().color(if bad {
                                AXES[0]
                            } else {
                                INK
                            }))
                            .extend(),
                        );
                    });
                }
            });
        });
}
