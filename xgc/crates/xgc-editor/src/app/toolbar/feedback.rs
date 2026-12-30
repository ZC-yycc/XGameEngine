//! 先给工具栏留出空间，等本帧焦点、模拟和切场处理完毕，再显示与画面相同的步号。
use super::{super::theme::*, egui, EditorApp};

#[derive(Default)]
pub(in crate::app) struct Feedback {
    clock: Option<egui::Ui>,
    recent: Option<egui::Ui>,
}

impl Feedback {
    fn slot(ui: &mut egui::Ui, width: f32) -> egui::Ui {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 31.), egui::Sense::hover());
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        child.spacing_mut().item_spacing.x = 6.;
        child
    }

    pub(super) fn clock(&mut self, ui: &mut egui::Ui, wide: bool) {
        self.clock = Some(Self::slot(ui, if wide { 365. } else { 201. }));
    }

    pub(super) fn recent(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        if width > 72. {
            self.recent = Some(Self::slot(ui, width));
        }
    }

    pub(in crate::app) fn draw(self, app: &EditorApp<'_>) {
        let Some(session) = app.state.play.as_ref() else {
            return;
        };
        let log = &app.state.play_log;
        let wide = self
            .clock
            .as_ref()
            .is_some_and(|ui| ui.available_width() > 310.);
        let focus = |bar: &mut egui::Ui| {
            if app.game.focused {
                bar.colored_label(BLUE, "Game input");
                bar.colored_label(MUTED, "Shift+Esc")
                    .on_hover_text("Release Game input");
            } else {
                bar.colored_label(INK, "Editor input")
                    .on_hover_text("Click inside the game image to send input");
            }
        };
        if let Some(mut bar) = self.clock {
            let color = if session.paused { GOLD } else { GREEN };
            if wide {
                bar.colored_label(color, "Play copy")
                    .on_hover_text("Temporary simulation. Stop to return to your edits.");
                bar.separator();
            }
            bar.strong(format!("Step {}", log.step));
            bar.colored_label(
                MUTED,
                format!("{:.2} ms", 1000. * session.runner.fixed_dt()),
            )
            .on_hover_text("Fixed simulation step, independent of rendering time");
            if wide {
                bar.separator();
                focus(&mut bar);
            }
        }
        if let Some(mut bar) = self.recent {
            if !wide {
                focus(&mut bar);
            }
            let (text, color) = match (log.entries.back(), log.recent.as_ref()) {
                (Some((step, issue)), event) if event.is_none_or(|(n, _)| n <= step) => (
                    format!("{}   Step {step}", issue.kind.label()),
                    if issue.kind.error() { AXES[0] } else { GREEN },
                ),
                (_, Some((step, label))) => (format!("{label}   Step {step}"), INK),
                _ => ("No events yet".into(), MUTED),
            };
            bar.separator();
            bar.add(egui::Label::new(egui::RichText::new(&text).color(color)).truncate())
                .on_hover_text(format!(
                    "Latest collision, animation or Play Log event\n{text}"
                ));
        }
    }
}
