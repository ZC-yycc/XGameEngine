//! 独立的只读评审页。不会因磁盘变动重载当前世界，也不接管工程保存入口。
use super::{theme::*, EditorApp};
use crate::EditorState;
use diff::{Kind, Report, Row, Target};
use eframe::egui::{self, RichText, Ui};
mod diff;

#[derive(Default)]
pub(super) struct Changes {
    path: Option<std::path::PathBuf>,
    report: Option<Result<Report, &'static str>>,
    filter: Option<Kind>,
    query: String,
    selected: Option<Target>,
    refresh: bool,
    notice: Option<&'static str>,
}

enum Jump {
    Object(xgc_base::EntityId),
    Field(xgc_base::EntityId, u32, String),
    Lighting,
}

fn details(ui: &mut Ui, row: &Row, enabled: bool, state: &EditorState) -> Option<Jump> {
    ui.horizontal_wrapped(|ui| {
        ui.strong(row.owner());
        ui.label(&row.field);
    });
    let mut jump = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                enabled,
                egui::Button::new(if row.target.id.is_some() {
                    "Show Object"
                } else {
                    "Show Lighting"
                }),
            )
            .on_disabled_hover_text("Refresh the comparison or choose an object in the draft.")
            .clicked()
        {
            jump = Some(row.target.id.map_or(Jump::Lighting, Jump::Object));
        }
        if let (Some(id), Some(component), Some(field)) =
            (row.target.id, row.target.component, &row.target.field)
        {
            let locked = state.inspector_pin().is_some_and(|p| p != id);
            let present = row.values[1].is_some();
            if ui
                .add_enabled(
                    enabled && !locked && present,
                    egui::Button::new("Show Field"),
                )
                .on_hover_text("Find this property in Inspector")
                .on_disabled_hover_text(if locked {
                    "Unlock Inspector to inspect another object."
                } else {
                    "Refresh Diff or choose a property in the local draft."
                })
                .clicked()
            {
                jump = Some(Jump::Field(id, component, field.clone()));
            }
        }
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
    let versions = [("Base", MUTED), ("Local", BLUE), ("Disk", GOLD)];
    let value = |ui: &mut Ui, v: &Option<String>| {
        if let Some(s) = v {
            ui.add(egui::Label::new(s).wrap().selectable(true));
        } else {
            ui.colored_label(MUTED, "(missing)");
        }
    };
    if ui.available_width() >= 540. {
        ui.separator();
        ui.columns(3, |columns| {
            for ((column, (label, color)), v) in columns.iter_mut().zip(versions).zip(&row.values) {
                column.colored_label(color, label);
                value(column, v);
            }
        });
    } else {
        for ((label, color), v) in versions.into_iter().zip(&row.values) {
            ui.horizontal_top(|ui| {
                ui.add_sized(
                    [44., 19.],
                    egui::Label::new(RichText::new(label).color(color)),
                );
                value(ui, v);
            });
        }
    }
    jump
}

impl Changes {
    pub(super) fn refresh_on_open(&mut self) {
        self.refresh = true;
    }

    fn reload(&mut self, state: &EditorState) {
        self.report = Some(Report::read(state));
        self.refresh = false;
        self.notice = None;
    }

    fn draw(&mut self, ui: &mut Ui, state: &EditorState) -> Option<Jump> {
        if state.is_playing() {
            ui.label("Stop Play to compare the editable scene.");
            return None;
        }
        if self.path.as_deref() != state.path() {
            *self = Self {
                path: state.path().map(ToOwned::to_owned),
                ..Self::default()
            };
        }
        if self.report.is_none() || self.refresh {
            self.reload(state);
        }
        let mut refresh = false;
        let mut search_changed = false;
        ui.horizontal_wrapped(|ui| {
            refresh = ui
                .button("Refresh Diff")
                .on_hover_text("Compare the last saved version with the current draft and disk.")
                .clicked();
            let search = egui::TextEdit::singleline(&mut self.query)
                .hint_text("Find object or field")
                .desired_width(156.);
            search_changed = ui.add(search).changed();
            if !self.query.is_empty() && ui.button("Clear").clicked() {
                self.query.clear();
                search_changed = true;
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
        // 主动换筛选时可以展示首项。重读文件后目标消失时禁止把定位操作转给另一行。
        let mut selected = matches
            .iter()
            .position(|r| Some(&r.target) == self.selected.as_ref());
        if selected.is_none()
            && (self.selected.is_none() || search_changed || previous != self.filter)
        {
            self.selected = Some(matches[0].target.clone());
            selected = Some(0);
        }
        let wide = ui.available_width() >= 526. && ui.available_height() >= 158.;
        let mut jump = None;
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
                                    .selected(Some(i) == selected)
                                    .truncate();
                                if ui
                                    .add_sized([ui.available_width(), 24.], button)
                                    .on_hover_text(&label)
                                    .clicked()
                                {
                                    self.selected = Some(row.target.clone());
                                    selected = Some(i);
                                }
                            }
                        });
                },
            );
            if wide {
                ui.separator();
            }
            let Some(index) = selected else {
                ui.colored_label(MUTED, "Select a change to review.");
                return;
            };
            let row = matches[index];
            let enabled = !stale
                && row
                    .target
                    .id
                    .is_none_or(|id| state.world().key(id).is_some());
            if wide {
                egui::ScrollArea::vertical()
                    .id_salt(("change-detail", &row.target))
                    .show(ui, |ui| {
                        ui.vertical(|ui| jump = details(ui, row, enabled, state));
                    });
            } else {
                jump = details(ui, row, enabled, state);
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
        if let Some(jump) = jump {
            // 同一路径可能另存、撤销后切分支或被其他工具替换。定位前比较原始值，不依赖修订号。
            match Report::read(state) {
                Ok(next) if next.rows == report.rows => return Some(jump),
                Ok(_) => self.notice = Some("Changes are out of date. Refresh Diff first."),
                Err(e) => self.notice = Some(e),
            }
        }
        None
    }
}

impl EditorApp<'_> {
    fn reveal_change_field(&mut self, id: xgc_base::EntityId, component: u32, field: &str) {
        let Some(row) = self
            .state
            .inspector_for(id)
            .into_iter()
            .find(|c| c.id == component && c.fields.iter().any(|f| f.schema.name == field))
        else {
            self.status = Some("Property unavailable. Refresh Diff first.".into());
            return;
        };
        self.reveal_object(id);
        self.windows.restore();
        self.show_inspector();
        self.plugin_details = None;
        self.field_details = None;
        self.field_query = format!("{}.{field}", row.name);
        self.reveal_component = Some((id, row.name));
        self.status = Some(format!("Located #{id}    {}", self.field_query));
    }

    pub(super) fn show_changes(&mut self, ui: &mut Ui) {
        if let Some(jump) = self.windows.changes.draw(ui, &self.state) {
            let id = match jump {
                Jump::Object(id) | Jump::Field(id, ..) => id,
                Jump::Lighting => {
                    self.open_tab(super::windows::Tab::Lighting);
                    return;
                }
            };
            if !self.name_ready() {
                return;
            }
            if let Jump::Field(_, component, field) = jump {
                self.reveal_change_field(id, component, &field);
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
