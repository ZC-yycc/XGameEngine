//! 搜索和折叠只影响视图，操作时才重新核对世界和磁盘。
mod filter;
mod plugins;
#[cfg(windows)]
pub(super) use plugins::imports::Inspection;
mod source_view;
use super::{resource_picker::ResourceAction, theme::*, windows::Tab, EditorApp};
use crate::{
    play_log::{Issue, Kind},
    EditorState,
};
use eframe::egui::{self, Align, Layout, RichText, Ui};
use filter::{Filter, Row};

pub(super) struct Panel {
    pub open: bool,
    detail: Option<Detail>,
    filter: Filter,
    offset: f32,
    press: Option<Box<LinkPress>>,
    fold: bool,
    replay: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            open: false,
            detail: None,
            filter: Filter::default(),
            offset: 0.,
            press: None,
            fold: true,
            replay: false,
        }
    }
}

enum Detail {
    Record(String),
    Plugin(Box<plugins::Review>),
    Source(Box<source_view::SourceView>),
}

enum Action {
    Record(String),
    Locate,
    Scene,
    Repair,
    Source,
    Plugin,
}

impl Panel {
    pub(super) fn has_detail(&self) -> bool {
        self.detail.is_some()
    }

    pub fn reset_filter(&mut self) {
        self.detail = None;
        self.press = None;
        self.filter = Filter::default();
        self.offset = 0.;
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        state: &mut EditorState,
        show_hide: bool,
    ) -> Option<(Action, Issue)> {
        let entries = &state.play_log.entries;
        let mut clear = false;
        let (rows, counts) = self.filter.rows(state, self.fold);
        let stacked = ui.available_width() < 810.;
        let narrow = ui.available_width() < 610.;
        let mut changed = false;
        let compact = ui.available_width() < 530.;
        let mut controls = |ui: &mut Ui, clear: &mut bool| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if show_hide
                    && tool(ui, Icon::Close, "", MUTED, false)
                        .on_hover_text("Hide log")
                        .clicked()
                {
                    self.open = false;
                }
                self.replay = ui
                    .button("Review Replays")
                    .on_hover_text("Compare recorded player runs")
                    .clicked();
                *clear = tool(ui, Icon::Delete, "Clear", MUTED, false)
                    .on_hover_text(
                        "Clear history. During Play, keep the latest unresolved script errors.",
                    )
                    .clicked();
                ui.colored_label(MUTED, format!("{} / 256", entries.len()))
                    .on_hover_text(
                        "Keeps up to 256 records. Unresolved script errors take priority.",
                    );
            });
        };
        ui.horizontal(|ui| {
            icon(ui, Icon::Search, MUTED);
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut self.filter.query)
                        .hint_text("Search logs")
                        .desired_width(
                            (ui.available_width() - if stacked { 120. } else { 675. })
                                .clamp(100., 320.),
                        ),
                )
                .on_hover_text("Scene, step, #ID, path, GUID or message")
                .changed();
            changed |= ui.checkbox(&mut self.fold, "Collapse").changed();
            if !stacked {
                changed |= self.filter.show(ui, counts);
                controls(ui, &mut clear);
            }
        });
        if stacked {
            ui.horizontal_wrapped(|ui| {
                changed |= self.filter.show(ui, counts);
                if !narrow {
                    controls(ui, &mut clear);
                }
            });
            if narrow {
                ui.horizontal(|ui| {
                    ui.strong("Play Log");
                    controls(ui, &mut clear);
                });
            }
        }
        if changed {
            self.press = None;
            self.offset = 0.;
        }
        ui.separator();
        if clear {
            self.reset_filter();
            state.play_log.clear_history(state.is_playing());
            return None;
        }
        running_script(ui, state);
        let mut clicked = None;
        // egui 的全局多击序号只比较时刻。跨行快点或刚从详情返回时，需按本次记录和目标重新配对。
        let previous = if ui.input(|i| i.pointer.primary_released()) {
            self.press.take()
        } else {
            None
        };
        let mut activate = |ui: &Ui, row: &Row<'_>, action: Action| {
            let now = ui.input(|i| i.time);
            let delay = ui.ctx().options(|o| o.input_options.max_double_click_delay);
            let source = matches!(action, Action::Source);
            if previous.as_ref().is_some_and(|p| {
                now - p.time <= delay
                    && p.source == source
                    && p.location == row.location
                    && p.issue == *row.issue
            }) {
                Some((action, row.issue.clone()))
            } else {
                self.press = Some(Box::new(LinkPress {
                    time: now,
                    source,
                    location: row.location.clone(),
                    issue: row.issue.clone(),
                }));
                None
            }
        };
        if rows.is_empty() {
            ui.colored_label(
                MUTED,
                if entries.is_empty() && state.play_log.scene.is_empty() {
                    "Play has not started"
                } else if entries.is_empty() {
                    "No Play events"
                } else {
                    "No matching events"
                },
            );
        } else {
            let height = if compact { 84. } else { 58. };
            self.offset = egui::ScrollArea::vertical()
                .id_salt("play-log-list")
                .vertical_scroll_offset(self.offset)
                .auto_shrink([false, false])
                .show_rows(ui, height, rows.len(), |ui, range| {
                    for row in &rows[range] {
                        let Row {
                            issue, count: n, ..
                        } = row;
                        let issue = *issue;
                        ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
                            ui.spacing_mut().item_spacing.y = 1.;
                            ui.horizontal(|ui| {
                                let recovered = issue.script.as_ref().and_then(|s| s.recovered);
                                let color = if recovered.is_some() {
                                    MUTED
                                } else if issue.kind.error() {
                                    AXES[0]
                                } else {
                                    GREEN
                                };
                                ui.allocate_ui(egui::vec2(98., 23.), |ui| {
                                    ui.set_width(98.);
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(issue.kind.label()).color(color),
                                            )
                                            .sense(egui::Sense::click()),
                                        )
                                        .on_hover_text("View event details")
                                        .clicked()
                                    {
                                        clicked =
                                            Some((Action::Record(row.record()), issue.clone()));
                                    }
                                    if *n > 1 {
                                        ui.colored_label(GOLD, format!("×{n}"));
                                    }
                                });
                                if !compact {
                                    let room = ui.available_width() - 211.;
                                    let left = (room * 0.45).clamp(118., 320.);
                                    if let Some(action) =
                                        links(ui, state, row, left, (room - left).max(65.))
                                    {
                                        clicked = activate(ui, row, action);
                                    }
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if let Some(action) = actions(ui, state, issue) {
                                        clicked = Some((action, (*issue).clone()));
                                    }
                                });
                            });
                            if compact {
                                ui.horizontal(|ui| {
                                    let width = ui.available_width() * 0.46;
                                    if let Some(action) = links(
                                        ui,
                                        state,
                                        row,
                                        width,
                                        ui.available_width() - width - ui.spacing().item_spacing.x,
                                    ) {
                                        clicked = activate(ui, row, action);
                                    }
                                });
                            }
                            let details = issue
                                .script
                                .as_ref()
                                .map_or_else(String::new, |s| format!("\n{}", s.versions()));
                            ui.horizontal(|ui| {
                                if let Some(step) = issue.script.as_ref().and_then(|s| s.recovered)
                                {
                                    ui.colored_label(GREEN, format!("Recovered   Step {step}"));
                                }
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(summary(issue)).color(MUTED),
                                        )
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text(format!(
                                        "{}{details}\n\nClick for details and copying",
                                        issue.message
                                    ))
                                    .clicked()
                                {
                                    clicked = Some((Action::Record(row.record()), issue.clone()));
                                }
                            });
                            ui.separator();
                        });
                    }
                })
                .state
                .offset
                .y;
        }
        clicked
    }
}

// 状态条固定在滚动区外，显示最近一次仍在使用旧版本的挂载。停止、切场或成功提交后撤下。
fn running_script(ui: &mut Ui, state: &EditorState) {
    if !state.is_playing() {
        return;
    }
    let Some((step, issue, script)) =
        state
            .play_log
            .entries
            .iter()
            .rev()
            .find_map(|(step, issue)| {
                let script = issue.script.as_ref()?;
                (issue.kind == Kind::Script(xgc_host::ScriptPhase::ReloadFailed)
                    && script.recovered.is_none()
                    && issue.same_scene(state)
                    && (issue.entity.is_none() || issue.binding(state).is_some()))
                .then_some((step, issue, script))
            })
    else {
        return;
    };
    let file = issue.source.as_deref().unwrap_or(&issue.reference);
    let owner = issue
        .entity
        .map_or_else(String::new, |id| format!("#{id}   "));
    let location = format!("Step {step}   {owner}{}", script.target());
    let short = |digest: &Option<String>| {
        digest
            .as_deref()
            .map_or_else(|| "unavailable".into(), |s| s[..8].to_owned())
    };
    let hint = format!("{file}\n{location}\n{}", script.versions());
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(GOLD, "Running previous script")
            .on_hover_text(&hint);
        ui.colored_label(INK, location).on_hover_text(&hint);
        ui.colored_label(GREEN, format!("Active   {}", short(&script.active)))
            .on_hover_text(&hint);
        ui.colored_label(GOLD, format!("Attempt   {}", short(&script.attempted)))
            .on_hover_text(&hint);
        if ui.available_width() > 100. {
            ui.add(egui::Label::new(RichText::new(file).color(BLUE)).truncate())
                .on_hover_text(&hint);
        }
    });
}

// 行首已有路径和行号，长 GUID 再显示两遍会把真正的语法提示挤出窄窗口。
// 这里只缩短展示文本，筛选、悬停与复制保留完整错误。
fn summary(issue: &Issue) -> std::borrow::Cow<'_, str> {
    let first = issue.message.lines().next().unwrap_or_default();
    if let Some(line) = issue.line {
        if let Some((_, detail)) = first.split_once(&format!("\"]:{line}: ")) {
            if first.contains("syntax error:") {
                let hint = if issue.kind == Kind::Script(xgc_host::ScriptPhase::ReloadFailed) {
                    "Previous script kept. "
                } else {
                    ""
                };
                return format!("{hint}Syntax error   {detail}").into();
            }
        }
    }
    first.into()
}

struct LinkPress {
    time: f64,
    source: bool,
    location: String,
    issue: Issue,
}

fn links(ui: &mut Ui, state: &EditorState, row: &Row<'_>, left: f32, right: f32) -> Option<Action> {
    let issue = row.issue;
    let locate = issue.same_scene(state)
        && issue
            .entity
            .is_some_and(|id| state.world().key(id).is_some());
    let name = column(ui, left, &row.location, INK);
    let file = column(ui, right, &row.path, BLUE);
    let target = if locate {
        format!("{}\nDouble-click to find the entity", row.location)
    } else {
        row.location.clone()
    };
    let mut path = format!("{}\n{}", row.path, issue.reference);
    if issue.source.is_some() {
        path.push_str("\nDouble-click to view source");
    }
    if name.on_hover_text(target).clicked() && locate {
        return Some(Action::Locate);
    }
    if file.on_hover_text(path).clicked() && issue.source.is_some() {
        return Some(Action::Source);
    }
    None
}

fn column(ui: &mut Ui, width: f32, text: &str, color: egui::Color32) -> egui::Response {
    ui.allocate_ui(egui::vec2(width, 23.), |ui| {
        ui.set_width(width);
        ui.add(
            egui::Label::new(RichText::new(text).color(color))
                .truncate()
                .sense(egui::Sense::click()),
        )
    })
    .inner
}

fn actions(ui: &mut Ui, state: &EditorState, issue: &Issue) -> Option<Action> {
    if issue.kind == Kind::Plugin && tool(ui, Icon::Details, "Plugin Trust", GOLD, false).clicked()
    {
        return Some(Action::Plugin);
    }
    if issue.source.is_some() && tool(ui, Icon::Code, "View Source", BLUE, false).clicked() {
        return Some(Action::Source);
    }
    if issue.same_scene(state) {
        if issue.source.is_none()
            && !state.is_playing()
            && state.current_scene().is_some()
            && issue.binding(state).is_some()
            && issue.kind.error()
            && tool(ui, Icon::Refresh, "Fix Reference", GOLD, false).clicked()
        {
            return Some(Action::Repair);
        }
        if issue
            .entity
            .is_some_and(|id| state.world().key(id).is_some())
            && tool(ui, Icon::Focus, "Find Entity", BLUE, false).clicked()
        {
            return Some(Action::Locate);
        }
    } else if !state.is_playing()
        && state.scenes().any(|name| name == issue.scene)
        && tool(ui, Icon::Layers, "Open Scene", BLUE, false).clicked()
    {
        return Some(Action::Scene);
    }
    None
}

impl EditorApp<'_> {
    pub(super) fn home_log(&self) -> bool {
        self.windows.home(Tab::Log) && self.diagnostics.open
    }

    pub(super) fn diagnostics_button(&mut self, ui: &mut Ui) {
        let docked = self.windows.visible(Tab::Log);
        let shown = !self.immersive && (docked || self.home_log() && !self.windows.at_bottom());
        let errors = self.state.play_log.error_count();
        let log = tool(
            ui,
            Icon::Details,
            "Play Log",
            if errors > 0 { AXES[0] } else { BLUE },
            shown,
        )
        .on_hover_text("View Play errors and script reloads");
        if self.windows.panel_handle(log, Tab::Log).clicked() {
            if shown && docked {
                self.windows.hide_tool(Tab::Log);
            } else if shown {
                self.diagnostics.open = false;
            } else {
                self.show_log();
            }
        }
        if errors > 0 {
            ui.colored_label(AXES[0], format!("Errors  {errors}"))
                .on_hover_text("Unresolved script sources and other errors in the log");
        }
        ui.separator();
    }

    pub(super) fn diagnostics_panel(&mut self, ui: &mut Ui) {
        // 空日志没有滚动区撑高，仍要保留作者给分隔线留下的空间。
        ui.set_min_height(ui.available_height());
        if let Some(mut detail) = self.diagnostics.detail.take() {
            let width = ui.available_width();
            let mut draw_detail = |ui: &mut Ui| {
                ui.set_min_width(ui.available_width());
                match &mut detail {
                    Detail::Record(record) => {
                        let mut back = false;
                        ui.horizontal_wrapped(|ui| {
                            back = ui.button("Back to Log").clicked();
                            ui.strong("Event details");
                            if ui.button("Copy Record").clicked() {
                                ui.ctx().copy_text(record.clone());
                            }
                        });
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .id_salt("event-record")
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(record.as_str()).selectable(true).wrap());
                            });
                        back
                    }
                    Detail::Plugin(review) => review.show(ui, self),
                    Detail::Source(view) => view.show(ui, self),
                }
            };
            // 窄停靠区保留日志模型与筛选，先让出宽度给源码，关闭详情后回到原记录。
            if width < 930. {
                if !draw_detail(ui) {
                    self.diagnostics.detail = Some(detail);
                }
                return;
            }
            let close = egui::SidePanel::right("play-details")
                .frame(
                    egui::Frame::none()
                        .fill(PANEL)
                        .inner_margin(egui::Margin::symmetric(8., 0.)),
                )
                .width_range(350.0..=(width - 580.).max(350.))
                .default_width((width * 0.4).clamp(350., 680.))
                .show_inside(ui, draw_detail)
                .inner;
            if !close {
                self.diagnostics.detail = Some(detail);
            }
        }
        let action = self
            .diagnostics
            .draw(ui, &mut self.state, !self.windows.visible(Tab::Log));
        if std::mem::take(&mut self.diagnostics.replay) {
            self.open_tab(Tab::ReplayReview);
            return;
        }
        let Some((action, issue)) = action else {
            return;
        };
        if let Err(err) = self.diagnostic_action(action, issue) {
            self.status = Some(err);
        }
    }

    fn diagnostic_action(&mut self, action: Action, issue: Issue) -> Result<(), String> {
        if let Action::Record(record) = action {
            self.diagnostics.detail = Some(Detail::Record(record));
            return Ok(());
        }
        if matches!(action, Action::Plugin) {
            self.diagnostics.detail =
                Some(Detail::Plugin(Box::new(plugins::Review::new(self, issue))));
            return Ok(());
        }
        if matches!(action, Action::Scene) {
            self.request_scene(issue.scene);
            return Ok(());
        }
        if issue.same_scene(&self.state) {
            if let Some((id, slot)) = issue.binding(&self.state) {
                self.reveal_resource(id, slot);
                if matches!(action, Action::Repair) {
                    self.refresh_assets();
                    self.ensure_resources();
                    return self.resource_action(id, slot, ResourceAction::Pick);
                }
            } else if let Some(id) = issue
                .entity
                .filter(|id| self.state.world().key(*id).is_some())
            {
                self.state.select(Some(id));
                self.object_query.clear();
                self.field_query.clear();
                self.last_selection = None;
            }
        }
        if let Action::Source = action {
            let path = issue.source.ok_or("No readable script location")?;
            self.diagnostics.detail = Some(Detail::Source(Box::new(source_view::SourceView::new(
                self,
                path,
                issue.line,
                issue.script.as_deref(),
            ))));
        }
        Ok(())
    }
}
