//! 播放器与编辑器 Play 共用面板。语言预览与改键都只修改草稿。
use crate::preferences::key_label;
use crate::{
    preferences::{Override, Target},
    Language, Preferences, ScriptedRunner,
};
use egui::{Align, Button, Color32, Key, Layout, RichText, Ui};
use xgc_render::QualityPreset;
use xgc_sim::{Binding, InputMap};

pub(super) mod words;
use words::*;

const ACCENT: Color32 = Color32::from_rgb(118, 193, 255);
const INK: Color32 = Color32::from_rgb(230, 235, 242);
const MUTED: Color32 = Color32::from_rgb(171, 185, 201);
const WARNING: Color32 = Color32::from_rgb(255, 192, 117);

fn game_modal(ctx: &egui::Context, id: &'static str) -> egui::Modal {
    egui::Modal::new(id.into())
        .frame(
            egui::Frame::popup(&ctx.style())
                .fill(Color32::from_rgb(30, 34, 41))
                .rounding(12.)
                .stroke(egui::Stroke::new(1., Color32::from_rgb(68, 78, 92)))
                .inner_margin(20.),
        )
        .backdrop_color(Color32::from_black_alpha(168))
}

pub enum SaveChoice {
    Retry,
    Discard,
    CancelQuit,
}

fn game_visuals(ui: &mut Ui) {
    if !ui.visuals().dark_mode {
        *ui.visuals_mut() = egui::Visuals::dark();
    }
    ui.visuals_mut().override_text_color = Some(INK);
    ui.visuals_mut().selection.bg_fill = Color32::from_rgb(32, 82, 130);
}

/// 只有明确按下按钮才能放弃本次快照。忽略 Esc 和游戏中恰好落在遮罩上的点击。
pub fn save_prompt(
    ctx: &egui::Context,
    lang: Language,
    retried: bool,
    quitting: bool,
) -> Option<SaveChoice> {
    // 两组按钮独立分配交互标识，避免关窗前的按下在新面板松开时触发退出。
    let (id, save, discard) = if quitting {
        ("xgc-game-quit", SAVE_AND_QUIT, QUIT_UNSAVED)
    } else {
        ("xgc-game-save", RETRY, SKIP_SAVE)
    };
    game_modal(ctx, id)
        .show(ctx, |ui| {
            let width = (ctx.screen_rect().width() - 66.).clamp(245., 408.);
            ui.set_width(width);
            game_visuals(ui);
            ui.spacing_mut().item_spacing = egui::vec2(7., 10.);
            let heading = lang.select(if retried { AGAIN_FAILED } else { UNSAVED });
            ui.label(RichText::new(heading).strong().size(21.).color(WARNING));
            ui.label(
                RichText::new(lang.select(CHECK_STORAGE))
                    .color(INK)
                    .size(15.),
            );
            ui.separator();
            let retry = Button::new(
                RichText::new(lang.select(save))
                    .strong()
                    .color(Color32::from_rgb(9, 33, 54)),
            )
            .fill(ACCENT);
            if ui.add_sized([width, 34.], retry).clicked() {
                return Some(SaveChoice::Retry);
            }
            if quitting
                && ui
                    .add_sized([width, 31.], Button::new(lang.select(CANCEL_QUIT)))
                    .clicked()
            {
                return Some(SaveChoice::CancelQuit);
            }
            if ui
                .add_sized([width, 31.], Button::new(lang.select(discard)))
                .clicked()
            {
                return Some(SaveChoice::Discard);
            }
            None
        })
        .inner
}

#[derive(Default)]
pub struct SettingsMenu {
    original: Option<InputMap>,
    draft: Option<Draft>,
}

struct Draft {
    values: Preferences,
    listening: Option<Target>,
    failed: bool,
    keyboard: bool,
}

impl SettingsMenu {
    pub fn new(runner: &ScriptedRunner, input: &mut Option<InputMap>) -> Self {
        let menu = Self {
            original: input.clone(),
            draft: None,
        };
        if let Some(map) = input {
            runner.preferences().apply_bindings(map);
        }
        menu
    }

    pub fn open(&mut self, runner: &mut ScriptedRunner) {
        if self.draft.is_some() {
            return;
        }
        runner.clear_input();
        self.draft = Some(Draft {
            values: runner.preferences().clone(),
            listening: None,
            failed: false,
            keyboard: false,
        });
    }

    pub fn is_open(&self) -> bool {
        self.draft.is_some()
    }

    pub fn pending(&self, runner: &ScriptedRunner) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|d| d.failed || &d.values != runner.preferences())
    }

    /// 编辑器快捷键之前处理改键。切窗口、单击其他控件或失焦时立即停止监听。
    pub fn preview_input(&mut self, ctx: &egui::Context, visible: bool) {
        let Some(draft) = &mut self.draft else { return };
        if !visible || ctx.input(|i| !i.focused || i.pointer.any_pressed()) {
            draft.listening = None;
        }
        if draft.listening.is_some() {
            draft.capture(ctx);
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Key { .. }
                            | egui::Event::Text(_)
                            | egui::Event::Copy
                            | egui::Event::Cut
                            | egui::Event::Paste(_)
                    )
                })
            });
        }
    }

    /// 工作区的操作文字固定用英文。只修改本次 Play 的预览偏好。
    pub fn show_preview(
        &mut self,
        ui: &mut Ui,
        runner: &mut ScriptedRunner,
        input: &mut Option<InputMap>,
    ) -> bool {
        let Some(draft) = &mut self.draft else {
            return false;
        };
        let action = draft.panel(ui, self.original.as_ref(), runner, true);
        self.finish(action, ui.ctx(), runner, input)
    }

    /// 返回是否已提交。关闭的本帧仍由播放器拦截输入，不能把点击带回游戏。
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        runner: &mut ScriptedRunner,
        input: &mut Option<InputMap>,
    ) -> bool {
        let Some(draft) = &mut self.draft else {
            return false;
        };
        let captured = draft.capture(ctx);
        let modal = game_modal(ctx, "xgc-game-settings").show(ctx, |ui| {
            draft.panel(ui, self.original.as_ref(), runner, false)
        });
        if captured {
            return false;
        }
        let action = if modal.should_close() {
            Action::Cancel
        } else {
            modal.inner
        };
        self.finish(action, ctx, runner, input)
    }

    fn finish(
        &mut self,
        action: Action,
        ctx: &egui::Context,
        runner: &mut ScriptedRunner,
        input: &mut Option<InputMap>,
    ) -> bool {
        let Some(draft) = &mut self.draft else {
            return false;
        };
        if action == Action::Cancel {
            self.draft = None;
            ctx.request_repaint();
        } else if action == Action::Apply {
            if let Err(err) = runner.save_preferences(draft.values.clone()) {
                eprintln!("写入 settings.json 失败：{err}");
                draft.failed = true;
                return false;
            }
            *input = self.original.clone();
            if let Some(map) = input {
                runner.preferences().apply_bindings(map);
                runner.refresh_text_bindings(map);
            }
            self.draft = None;
            ctx.request_repaint();
            return true;
        }
        false
    }
}

#[derive(PartialEq, Eq)]
enum Action {
    None,
    Apply,
    Cancel,
}

impl Draft {
    fn capture(&mut self, ctx: &egui::Context) -> bool {
        let Some(target) = self.listening.as_ref() else {
            return false;
        };
        let key = ctx.input(|input| {
            input.events.iter().find_map(|event| {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = event
                {
                    (modifiers.is_none() || *key == Key::Escape).then_some(*key)
                } else {
                    None
                }
            })
        });
        let Some(key) = key else { return false };
        if key != Key::Escape {
            let Some(&(_, code)) = super::KEY_CODES.iter().find(|(k, _)| *k == key) else {
                return false;
            };
            self.values.bindings.retain(|b| &b.target != target);
            self.values.bindings.push(Override {
                target: target.clone(),
                key: code,
            });
        }
        self.listening = None;
        ctx.request_repaint();
        true
    }

    fn panel(
        &mut self,
        ui: &mut Ui,
        original: Option<&InputMap>,
        runner: &ScriptedRunner,
        preview: bool,
    ) -> Action {
        let lang = if preview {
            Language::English
        } else {
            self.values.language
        };
        let size = ui.ctx().screen_rect().size();
        if !preview {
            ui.set_width((size.x - 66.).clamp(245., 508.));
            game_visuals(ui);
        }
        let width = ui.available_width();
        ui.spacing_mut().item_spacing = egui::vec2(7., 7.);
        let map = original.filter(|map| !map.actions.is_empty() || !map.axes.is_empty());
        ui.horizontal_wrapped(|ui| {
            if preview {
                ui.label(RichText::new("Play preview only").strong().color(ACCENT));
                if &self.values != runner.preferences() {
                    ui.colored_label(WARNING, "Unsaved");
                }
            } else {
                ui.label(
                    RichText::new(settings_title(lang))
                        .size(21.)
                        .strong()
                        .color(INK),
                );
            }
            if map.is_some() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (keyboard, label) in [(true, KEYS), (false, GENERAL)] {
                        if ui
                            .selectable_value(&mut self.keyboard, keyboard, lang.select(label))
                            .changed()
                        {
                            self.listening = None;
                        }
                    }
                });
            }
        });
        ui.separator();
        let height = if preview {
            (ui.available_height() - 52.).max(42.)
        } else {
            (size.y - 195.).clamp(96., 360.)
        };
        egui::ScrollArea::vertical()
            .id_salt(("settings-page", self.keyboard))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.failed || runner.preferences_error().is_some() {
                    ui.colored_label(
                        WARNING,
                        lang.select(if self.failed { FAILED } else { BROKEN }),
                    );
                }
                if preview {
                    ui.colored_label(
                        MUTED,
                        "Close keeps your draft. Apply updates this preview profile only.",
                    );
                }
                if let Some(map) = map.filter(|_| self.keyboard) {
                    self.binding_rows(ui, map, lang);
                } else {
                    if ui.available_width() >= 910. {
                        ui.columns(2, |cols| {
                            self.languages(&mut cols[0], lang);
                            self.output(&mut cols[1], lang);
                        });
                    } else {
                        self.languages(ui, lang);
                        ui.add_space(4.);
                        self.output(ui, lang);
                    }
                    ui.separator();
                    ui.colored_label(MUTED, lang.select(SCOPE));
                }
            });
        ui.separator();
        let mut action = Action::None;
        ui.horizontal_wrapped(|ui| {
            if !self.keyboard
                && ui
                    .add_sized([width.min(137.), 30.], Button::new(lang.select(RESET)))
                    .clicked()
            {
                self.values = Preferences::default();
                self.listening = None;
                self.failed = false;
            }
            if width < 365. {
                ui.end_row();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let save = Button::new(
                    RichText::new(if preview {
                        "Apply Preview"
                    } else {
                        lang.select(APPLY)
                    })
                    .strong()
                    .color(Color32::from_rgb(9, 33, 54)),
                )
                .fill(ACCENT);
                if ui.add_sized([115., 30.], save).clicked() {
                    action = Action::Apply;
                }
                if ui
                    .add_sized([92., 30.], Button::new(lang.select(CANCEL)))
                    .clicked()
                {
                    action = Action::Cancel;
                }
            });
        });
        action
    }

    fn languages(&mut self, ui: &mut Ui, lang: Language) {
        let width = ui.available_width();
        heading(ui, lang.select(LANGUAGE));
        let cols = if width >= 386. { 3 } else { 2 };
        for row in Language::ALL.chunks(cols) {
            ui.columns(cols, |columns| {
                for (col, &language) in columns.iter_mut().zip(row) {
                    if choice(
                        col,
                        language.native_name(),
                        language == self.values.language,
                    ) {
                        self.values.language = language;
                    }
                }
            });
        }
    }

    fn output(&mut self, ui: &mut Ui, lang: Language) {
        let width = ui.available_width();
        ui.horizontal(|ui| {
            heading(ui, lang.select(VOLUME));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{}%", self.values.volume)).color(ACCENT));
            });
        });
        ui.spacing_mut().slider_width = ui.available_width();
        ui.add(
            egui::Slider::new(&mut self.values.volume, 0..=100)
                .show_value(false)
                .trailing_fill(true),
        );
        heading(ui, lang.select(QUALITY));
        let presets = [
            (None, PROJECT),
            (Some(QualityPreset::Low), LOW),
            (Some(QualityPreset::Medium), MEDIUM),
            (Some(QualityPreset::High), HIGH),
        ];
        let cols = if width >= 410. { 4 } else { 2 };
        for row in presets.chunks(cols) {
            ui.columns(cols, |columns| {
                for (col, &(preset, label)) in columns.iter_mut().zip(row) {
                    if choice(col, lang.select(label), self.values.quality == preset) {
                        self.values.quality = preset;
                    }
                }
            });
        }
    }

    fn binding_rows(&mut self, ui: &mut Ui, original: &InputMap, lang: Language) {
        let mut map = original.clone();
        self.values.apply_bindings(&mut map);
        let mut rows = Vec::new();
        // 一个动作的备用键仍能实际触发，不能只看主键，也不能与自身冲突。
        let mut users = std::collections::BTreeMap::new();
        let mut row = |target, name: String, bindings: &[Binding]| {
            let mut primary = None;
            let mut others = Vec::new();
            for binding in bindings {
                if let Binding::Key(code) = binding {
                    let indices = users.entry(*code).or_insert_with(Vec::new);
                    if indices.last() != Some(&rows.len()) {
                        indices.push(rows.len());
                    }
                    if primary.is_none() {
                        primary = Some(*code);
                        continue;
                    }
                }
                others.push(crate::preferences::binding_label(binding));
            }
            rows.push((target, name, primary, others));
        };
        for (name, bindings) in &map.actions {
            row(
                Target::Action(name.clone()),
                control(lang, name).to_owned(),
                bindings,
            );
        }
        for (name, axis) in &map.axes {
            row(
                Target::Negative(name.clone()),
                format!("{}  −", control(lang, name)),
                &axis.negative,
            );
            row(
                Target::Positive(name.clone()),
                format!("{}  +", control(lang, name)),
                &axis.positive,
            );
        }
        let render = |ui: &mut Ui, right: Option<&mut Ui>| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.values.bindings.is_empty(),
                        Button::new(lang.select(RESET_KEYS)),
                    )
                    .clicked()
                {
                    self.values.bindings.clear();
                    self.listening = None;
                }
                ui.label(lang.select(HINT));
            });
            ui.label(RichText::new(lang.select(KEY_SCOPE)).color(MUTED).size(12.));
            let mut conflicts = users.iter().filter(|(_, v)| v.len() > 1).peekable();
            if conflicts.peek().is_some() {
                ui.colored_label(WARNING, lang.select(SHARED));
                for (key, indices) in conflicts {
                    let names = indices
                        .iter()
                        .map(|&i| rows[i].1.as_str())
                        .collect::<Vec<_>>();
                    ui.colored_label(
                        WARNING,
                        format!("{}   {}", key_label(*key), names.join(" / ")),
                    );
                }
            }
            let ui = right.unwrap_or_else(|| {
                ui.separator();
                ui
            });
            for (target, name, key, others) in rows {
                let waiting = self.listening.as_ref() == Some(&target);
                let shared = key.is_some_and(|k| users[&k].len() > 1);
                let label = if waiting {
                    lang.select(PRESS).to_owned()
                } else {
                    key.map_or_else(|| "—".to_owned(), key_label)
                };
                ui.horizontal_wrapped(|ui| {
                    let button =
                        Button::new(RichText::new(label).color(if shared { WARNING } else { INK }))
                            .selected(waiting);
                    if ui.add_sized([138., 26.], button).clicked() {
                        self.listening = if waiting { None } else { Some(target.clone()) };
                    }
                    ui.label(name);
                    if !others.is_empty() {
                        ui.colored_label(MUTED, others.join(" / "));
                    }
                    if self.values.bindings.iter().any(|b| b.target == target)
                        && ui.small_button(lang.select(RESET_ONE)).clicked()
                    {
                        self.values.bindings.retain(|b| b.target != target);
                        self.listening = None;
                    }
                });
            }
        };
        if ui.available_width() >= 910. {
            ui.columns(2, |cols| {
                let (left, right) = cols.split_at_mut(1);
                render(&mut left[0], Some(&mut right[0]));
            });
        } else {
            render(ui, None);
        }
    }
}

fn heading(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).size(14.).strong().color(INK));
}
fn choice(ui: &mut Ui, label: &str, selected: bool) -> bool {
    let text = RichText::new(label).color(if selected { Color32::WHITE } else { INK });
    let button = Button::new(text).selected(selected).rounding(5.);
    ui.add_sized([ui.available_width(), 31.], button).clicked()
}
