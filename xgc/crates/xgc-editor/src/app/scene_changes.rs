//! 独立的只读评审页。不会因磁盘变动重载当前世界，也不接管工程保存入口。
use super::{theme::*, EditorApp};
use crate::EditorState;
use diff::{Kind, Report, Row};
use eframe::egui::{self, RichText, Ui};
mod diff;

#[derive(Default)]
pub(super) struct Changes {
    report: Option<Result<Report, &'static str>>,
    filter: Option<Kind>,
    query: String,
    selected: usize,
    notice: Option<&'static str>,
}

enum Jump {
    Object(xgc_base::EntityId),
    Lighting,
}

fn details(ui: &mut Ui, row: &Row, enabled: bool) -> bool {
    ui.horizontal_wrapped(|ui| {
        ui.strong(row.owner());
        ui.label(&row.field);
    });
    let mut jump = false;
    ui.horizontal_wrapped(|ui| {
        jump = ui
            .add_enabled(
                enabled,
                egui::Button::new(if row.id.is_some() {
                    "Show Object"
                } else {
                    "Show Lighting"
                }),
            )
            .on_disabled_hover_text("Refresh the comparison or choose an object in the draft.")
            .clicked();
        if ui.button("Copy Change").clicked() {
            let mut line = format!("{}  {}  {}", row.owner(), row.field, row.kind.title());
            for (label, v) in ["Base", "Local", "Disk"].iter().zip(&row.values) {
                line.push_str(&format!(
                    "\n{label}  {}",
                    v.as_deref().unwrap_or("(missing)")
                ));
            }
            ui.ctx().copy_text(line);
        }
    });
    for ((label, color), value) in [("Base", MUTED), ("Local", BLUE), ("Disk", GOLD)]
        .into_iter()
        .zip(&row.values)
    {
        ui.horizontal_top(|ui| {
            ui.add_sized(
                [44., 19.],
                egui::Label::new(RichText::new(label).color(color)),
            );
            match value {
                Some(s) => {
                    ui.add(egui::Label::new(s).wrap().selectable(true));
                }
                None => {
                    ui.colored_label(MUTED, "(missing)");
                }
            }
        });
    }
    jump
}

impl Changes {
    fn reload(&mut self, state: &EditorState) {
        self.report = Some(Report::read(state));
        self.selected = 0;
        self.notice = None;
    }

    fn draw(&mut self, ui: &mut Ui, state: &EditorState) -> Option<Jump> {
        if state.is_playing() {
            ui.label("Stop Play to compare the editable scene.");
            return None;
        }
        if self.report.is_none()
            || matches!(&self.report,Some(Ok(r)) if Some(r.path.as_path())!=state.path())
        {
            self.reload(state);
        }
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            refresh = ui
                .button("Refresh Diff")
                .on_hover_text("Compare the last saved version with the current draft and disk.")
                .clicked();
            let search = egui::TextEdit::singleline(&mut self.query)
                .hint_text("Find object or field")
                .desired_width(156.);
            if ui.add(search).changed() {
                self.selected = 0;
            }
            if !self.query.is_empty() && ui.button("Clear").clicked() {
                self.query.clear();
            }
        });
        if refresh {
            self.reload(state);
        }
        let report = match &self.report {
            Some(Ok(report)) => report,
            Some(Err(message)) => {
                warning(ui, message);
                return None;
            }
            None => return None,
        };
        let stale = report.revision != state.world().revision()
            || report.environment != *state.world().environment();
        if stale {
            warning(ui, "Draft changed. Refresh Diff to review.");
        } else if let Some(note) = self.notice {
            warning(ui, note);
        } else if report.disk_changed {
            ui.colored_label(GOLD,"Disk changed. Your draft is preserved.").on_hover_text("Saving over an external edit is blocked. Refresh Diff to read the latest file.");
        }
        if report.rows.is_empty() {
            ui.label("No field changes");
            return None;
        }
        let previous = self.filter;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.filter, None, "All");
            for (kind, count) in [Kind::Conflict, Kind::Local, Kind::Disk, Kind::Both]
                .into_iter()
                .zip(report.counts)
            {
                let suffix = if kind == Kind::Conflict && count != 1 {
                    "s"
                } else {
                    ""
                };
                let label = if kind == Kind::Both {
                    format!("{count} identical")
                } else {
                    format!("{count} {}{suffix}", kind.title().to_lowercase())
                };
                ui.selectable_value(&mut self.filter, Some(kind), label);
            }
        });
        if previous != self.filter {
            self.selected = 0;
        }
        ui.separator();
        let query = self.query.trim().to_lowercase();
        let matches = report
            .rows
            .iter()
            .filter(|r| {
                self.filter.is_none_or(|k| k == r.kind)
                    && (query.is_empty()
                        || r.field.to_lowercase().contains(&query)
                        || r.owner().to_lowercase().contains(&query)
                        || r.values
                            .iter()
                            .flatten()
                            .any(|s| s.to_lowercase().contains(&query)))
            })
            .collect::<Vec<_>>();
        if matches.is_empty() {
            ui.label("No matching changes");
            return None;
        }
        self.selected = self.selected.min(matches.len() - 1);
        let wide = ui.available_width() >= 526. && ui.available_height() >= 158.;
        let mut jump = false;
        let mut render = |ui: &mut Ui| {
            let width = ui.available_width();
            let h = if wide { ui.available_height() } else { 98. };
            let w = if wide {
                (width * 0.48).min(510.)
            } else {
                width
            };
            ui.allocate_ui_with_layout(
                egui::vec2(w, h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(w);
                    egui::ScrollArea::vertical()
                        .id_salt("change-list")
                        .max_height(h)
                        .show_rows(ui, 24., matches.len(), |ui, range| {
                            for i in range {
                                let row = matches[i];
                                let label = format!(
                                    "{}   {}   {}",
                                    row.kind.title(),
                                    row.owner(),
                                    row.field
                                );
                                let mut text = RichText::new(&label);
                                if row.kind == Kind::Conflict {
                                    text = text.color(GOLD);
                                }
                                let button = egui::Button::new(text)
                                    .frame(false)
                                    .selected(i == self.selected)
                                    .truncate();
                                if ui
                                    .add_sized([ui.available_width(), 24.], button)
                                    .on_hover_text(&label)
                                    .clicked()
                                {
                                    self.selected = i;
                                }
                            }
                        });
                },
            );
            if wide {
                ui.separator();
            }
            let row = matches[self.selected];
            let enabled = !stale && row.id.is_none_or(|id| state.world().key(id).is_some());
            if wide {
                egui::ScrollArea::vertical()
                    .id_salt(("change-detail", self.selected))
                    .show(ui, |ui| {
                        ui.vertical(|ui| jump = details(ui, row, enabled));
                    });
            } else {
                jump = details(ui, row, enabled);
            }
        };
        if wide {
            ui.horizontal_top(|ui| {
                render(ui);
            });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("change-stack")
                .show(ui, render);
        }
        if jump {
            let row = matches[self.selected];
            // 同一路径可能另存、撤销后切分支或被其他工具替换。定位前比较原始值，不依赖修订号。
            match Report::read(state) {
                Ok(next) if next.rows == report.rows => {
                    return Some(row.id.map_or(Jump::Lighting, Jump::Object))
                }
                Ok(_) => self.notice = Some("Changes are out of date. Refresh Diff first."),
                Err(e) => self.notice = Some(e),
            }
        }
        None
    }
}

impl EditorApp<'_> {
    pub(super) fn show_changes(&mut self, ui: &mut Ui) {
        if let Some(jump) = self.windows.changes.draw(ui, &self.state) {
            let Jump::Object(id) = jump else {
                self.open_tab(super::windows::Tab::Lighting);
                return;
            };
            if !self.name_ready() {
                return;
            }
            self.reveal_object(id);
            self.status = Some(if self.state.inspector_pin().is_some_and(|pin| pin != id) {
                format!("Selected #{id}. Inspector remains locked.")
            } else {
                format!("Selected #{id} in the current draft.")
            });
        }
    }
}
