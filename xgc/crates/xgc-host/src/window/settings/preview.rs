//! 仅编辑器的停靠面板消费 egui 事件。
use super::*;
use egui::{Align, Button, Color32, Key, Layout, RichText, Ui};
use xgc_render::QualityPreset;
const ACCENT: Color32 = Color32::from_rgb(118, 193, 255);
const INK: Color32 = Color32::from_rgb(230, 235, 242);
const MUTED: Color32 = Color32::from_rgb(171, 185, 201);
const WARNING: Color32 = Color32::from_rgb(255, 192, 117);

impl SettingsMenu {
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
        let action = draft.panel(ui, self.original.as_ref(), runner);
        self.finish(action, ui.ctx(), runner, input)
    }

    fn finish(
        &mut self,
        action: Action,
        ctx: &egui::Context,
        runner: &mut ScriptedRunner,
        input: &mut Option<InputMap>,
    ) -> bool {
        match action {
            Action::Cancel => self.cancel(),
            Action::Apply => {
                let saved = self.apply(runner, input);
                ctx.request_repaint();
                return saved;
            }
            Action::None => return false,
        }
        ctx.request_repaint();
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
            let Some(&(_, code)) = crate::window::editor::KEY_CODES
                .iter()
                .find(|(k, _)| *k == key)
            else {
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
    ) -> Action {
        let lang = Language::English;
        let width = ui.available_width();
        ui.spacing_mut().item_spacing = egui::vec2(7., 7.);
        let map = original.filter(|map| !map.actions.is_empty() || !map.axes.is_empty());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Play preview only").strong().color(ACCENT));
            if &self.values != runner.preferences() {
                ui.colored_label(WARNING, "Unsaved");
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
        let height = (ui.available_height() - 52.).max(42.);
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
                {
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
                    RichText::new("Apply Preview")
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
        let (rows, users) = self.binding_table(original, lang);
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
                        .map(|&i| rows[i].name.as_str())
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
            for BindingRow {
                target,
                name,
                key,
                others,
                ..
            } in rows
            {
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
