//! 搜索和折叠只影响视图，操作时才重新核对世界和磁盘。
mod plugins;
use super::{
    resource_picker::{source, ResourceAction},
    theme::*,
    windows::Tab,
    EditorApp,
};
use crate::{
    play_log::{Issue, Kind},
    resource_ops::ScriptPreview,
    EditorState,
};
use eframe::egui::{self, Align, Layout, RichText, Ui};
use std::collections::HashMap;

pub(super) struct Panel {
    pub open: bool,
    detail: Option<Detail>,
    query: String,
    fold: bool,
    errors: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            open: false,
            detail: None,
            query: String::new(),
            fold: true,
            errors: false,
        }
    }
}

enum Detail {
    Plugin(Box<plugins::Review>),
    Source {
        path: String,
        script: Box<ScriptPreview>,
        line: Option<usize>,
        reveal: bool,
    },
}

enum Action {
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
        self.query.clear();
        self.errors = false;
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        state: &mut EditorState,
        show_hide: bool,
    ) -> Option<(Action, Issue)> {
        let entries = &state.play_log.entries;
        let mut clear = false;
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
                *clear = tool(ui, Icon::Delete, "Clear", MUTED, false).clicked();
                ui.colored_label(MUTED, format!("{} / 256", entries.len()))
                    .on_hover_text("Keeps the last 256 records until you press Play again");
            });
        };
        ui.horizontal(|ui| {
            icon(ui, Icon::Search, MUTED);
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Search logs")
                    .desired_width(
                        (ui.available_width() - if compact { 195. } else { 410. })
                            .clamp(100., 320.),
                    ),
            )
            .on_hover_text("Scene, step, #ID, path, GUID or message");
            ui.checkbox(&mut self.fold, "Collapse");
            ui.checkbox(&mut self.errors, "Errors only");
            if !compact {
                controls(ui, &mut clear);
            }
        });
        if compact {
            ui.horizontal(|ui| {
                ui.strong("Play Log");
                controls(ui, &mut clear);
            });
        }
        ui.separator();
        if clear {
            self.reset_filter();
            state.play_log.entries.clear();
            return None;
        }
        running_script(ui, state);
        let query = self.query.trim().to_lowercase();
        let mut folded = HashMap::<&Issue, usize>::new();
        let mut rows = Vec::<(&Issue, String, String, usize)>::new();
        for (step, issue) in entries.iter().rev() {
            if self.errors && !issue.kind.error() {
                continue;
            }
            let mut location = format!("{}   Step {step}", issue.scene);
            if let Some(id) = issue.entity {
                location.push_str(&format!("   #{id}"));
            }
            let mut path = issue.source.as_ref().unwrap_or(&issue.reference).clone();
            if let Some(n) = issue.line {
                path.push_str(&format!("   Line {n}"));
            }
            let plugin_path = issue.kind == Kind::Plugin
                && state.project.as_ref().is_some_and(|p| {
                    p.manifest()
                        .native_plugins
                        .iter()
                        .flat_map(|d| d.paths())
                        .any(|path| path.to_lowercase().contains(&query))
                });
            if !query.is_empty()
                && !plugin_path
                && !issue
                    .script
                    .as_ref()
                    .is_some_and(|script| script.versions().to_lowercase().contains(&query))
                && ![
                    issue.kind.label(),
                    &issue.reference,
                    &issue.message,
                    &location,
                    &path,
                ]
                .iter()
                .any(|s| s.to_lowercase().contains(&query))
            {
                continue;
            }
            if self.fold {
                if let Some(&i) = folded.get(issue) {
                    rows[i].3 += 1;
                    continue;
                }
                folded.insert(issue, rows.len());
            }
            rows.push((issue, location, path, 1));
        }
        let mut clicked = None;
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
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, height, rows.len(), |ui, range| {
                    for (issue, location, path, n) in &rows[range] {
                        ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
                            ui.spacing_mut().item_spacing.y = 1.;
                            ui.horizontal(|ui| {
                                let color = if issue.kind.error() { AXES[0] } else { GREEN };
                                ui.allocate_ui(egui::vec2(98., 23.), |ui| {
                                    ui.set_width(98.);
                                    ui.colored_label(color, issue.kind.label());
                                    if *n > 1 {
                                        ui.colored_label(GOLD, format!("×{n}"));
                                    }
                                });
                                if !compact {
                                    let room = ui.available_width() - 211.;
                                    let left = (room * 0.45).clamp(118., 320.);
                                    column(ui, left, location, INK).on_hover_text(location);
                                    column(ui, (room - left).max(65.), path, BLUE)
                                        .on_hover_text(format!("{path}\n{}", issue.reference));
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
                                    column(ui, width, location, INK).on_hover_text(location);
                                    column(ui, ui.available_width(), path, BLUE)
                                        .on_hover_text(format!("{path}\n{}", issue.reference));
                                });
                            }
                            let details = issue
                                .script
                                .as_ref()
                                .map_or_else(String::new, |s| format!("\n{}", s.versions()));
                            if ui
                                .add(
                                    egui::Label::new(RichText::new(summary(issue)).color(MUTED))
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_text(format!(
                                    "{}{details}\n\nClick to copy the full record",
                                    issue.message
                                ))
                                .clicked()
                            {
                                ui.ctx().copy_text(format!(
                                    "{location}   {path}\n{}\n{}{details}",
                                    issue.reference, issue.message
                                ));
                            }
                            ui.separator();
                        });
                    }
                });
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

fn column(ui: &mut Ui, width: f32, text: &str, color: egui::Color32) -> egui::Response {
    ui.allocate_ui(egui::vec2(width, 23.), |ui| {
        ui.set_width(width);
        ui.add(egui::Label::new(RichText::new(text).color(color)).truncate())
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
        let errors = self
            .state
            .play_log
            .entries
            .iter()
            .filter(|(_, i)| i.kind.error())
            .count();
        if tool(
            ui,
            Icon::Details,
            "Play Log",
            if errors > 0 { AXES[0] } else { BLUE },
            shown,
        )
        .on_hover_text("View Play errors and script reloads")
        .clicked()
        {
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
                .on_hover_text("Includes resolved errors still in the log");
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
                    Detail::Plugin(review) => review.show(ui, self),
                    Detail::Source {
                        path,
                        script,
                        line,
                        reveal,
                    } => self.source_detail(ui, path, script, *line, std::mem::take(reveal)),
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
        let Some((action, issue)) =
            self.diagnostics
                .draw(ui, &mut self.state, !self.windows.visible(Tab::Log))
        else {
            return;
        };
        if let Err(err) = self.diagnostic_action(action, issue) {
            self.status = Some(err);
        }
    }

    fn diagnostic_action(&mut self, action: Action, issue: Issue) -> Result<(), String> {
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
            let root = self.state.asset_root().ok_or("No asset root")?;
            if !crate::assets_ops::visible_file(root, &path) {
                return Err(format!(
                    "{path} moved or is outside the readable project files"
                ));
            }
            let script = ScriptPreview::read(&path, &root.join(&path))?;
            self.diagnostics.detail = Some(Detail::Source {
                path,
                script: Box::new(script),
                line: issue.line,
                reveal: true,
            });
        }
        Ok(())
    }

    fn source_detail(
        &self,
        ui: &mut Ui,
        path: &str,
        script: &ScriptPreview,
        line: Option<usize>,
        reveal: bool,
    ) -> bool {
        ui.horizontal_wrapped(|ui| {
            icon(ui, Icon::Code, BLUE);
            ui.strong("Source on disk   Read only");
            if let Some(n) = line {
                ui.colored_label(GOLD, format!("Recorded line {n}"));
            }
            if let Some(n) = line.filter(|n| *n > script.lines.len()) {
                ui.colored_label(AXES[0], format!("File changed. Line {n} no longer exists."));
            }
        });
        ui.add(egui::Label::new(path).truncate())
            .on_hover_text(path);
        let close = ui
            .horizontal(|ui| {
                if tool(ui, Icon::File, "Copy Location", BLUE, false).clicked() {
                    if let Some(root) = self.state.asset_root() {
                        let file = super::project::display_path(&root.join(path));
                        ui.ctx().copy_text(if let Some(n) = line {
                            format!("{file}:{n}")
                        } else {
                            file
                        });
                    }
                }
                tool(ui, Icon::Close, "Close Source", MUTED, false).clicked()
            })
            .inner;
        let stride = ui.text_style_height(&egui::TextStyle::Monospace).ceil() + 2.;
        let rows = ((ui.available_height() - 8.) / stride).max(1.);
        source::lines(ui, path, script, line, reveal, rows);
        close
    }
}
