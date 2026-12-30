//! 玩家菜单使用引擎 UI，独立于存档世界。绘制与命中共用同一布局。
use super::*;
use window::{words::*, InputDevice, SaveChoice};
use xgc_host::{Language, Preferences};
use xgc_render::QualityPreset;
use xgc_sim::{Binding, Combo, InputState, KeyCode, PadButton, PadState};
use xgc_world::{UiElement, UiLayout, World};
use InputDevice::{Controller, Keyboard};

const PAGE: usize = 5;
const NORMAL: [f32; 4] = [0.046, 0.070, 0.107, 1.];
const INK: [f32; 4] = [0.85, 0.91, 1., 1.];
const DIM: [f32; 4] = [0.48, 0.59, 0.72, 1.];
const ACCENT: [f32; 4] = [0.21, 0.64, 0.95, 1.];
const WARNING: [f32; 4] = [1., 0.63, 0.28, 1.];
type Rect = [f32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Language(Language),
    Quality(Option<QualityPreset>),
    Volume,
    Reset,
    Apply,
    Cancel,
    Tab(Option<InputDevice>),
    Bind(usize),
    Revert(usize),
    Page(bool),
    Save(SaveChoice),
}

#[derive(Default)]
pub(super) struct Menu {
    device: Option<InputDevice>,
    modifiers: InputState,
    pad_ready: bool,
    connected: bool,
    page: usize,
    listening: Option<usize>,
    focus: Option<Action>,
    pressed: Option<Action>,
    finger: Option<u64>,
    stats: bool,
}

impl Menu {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    pub(super) fn touching(&self) -> bool {
        self.finger.is_some()
    }
    pub(super) fn cursor_left(&mut self) {
        self.pressed = None;
        self.focus = None;
    }
    pub(super) fn clear_capture(&mut self) {
        self.cursor_left();
        self.finger = None;
        self.modifiers.keys.clear();
        self.pad_ready = false;
        self.listening = None;
    }
}

struct Hit {
    action: Action,
    rect: Rect,
    #[cfg(test)]
    label: String,
}

pub(super) struct Overlay {
    pub(super) world: World,
    hits: Vec<Hit>,
    scale: f32,
    origin: [f32; 2],
    focus: Option<Action>,
}

impl Overlay {
    fn new([w, h]: [u32; 2], focus: Option<Action>) -> Self {
        let scale = (w as f32 / 1000.).min(h as f32 / 700.).min(1.5);
        Self {
            world: World::new(),
            hits: Vec::new(),
            scale,
            origin: [w as f32 * 0.5, h as f32 * 0.5],
            focus,
        }
    }

    fn rect(&self, [x, y, w, h]: Rect) -> Rect {
        [
            self.origin[0] + x * self.scale,
            self.origin[1] + y * self.scale,
            w * self.scale,
            h * self.scale,
        ]
    }

    fn item(
        &mut self,
        rect: Rect,
        text: &str,
        size: f32,
        fg: [f32; 4],
        bg: [f32; 4],
        action: Option<Action>,
    ) {
        let [x, y, w, h] = self.rect(rect);
        let focused = action.is_some() && action == self.focus;
        // 按钮和有底色的提示居中，透明背景的字段名沿面板左侧对齐。
        let centered = action.is_some() || bg[3] > 0.;
        let element = UiElement {
            offset_min: [x, y],
            offset_max: [x + w, y + h],
            background: bg,
            text: text.to_owned(),
            text_size: size * self.scale,
            text_color: fg,
            text_align: if centered { "center" } else { "left" }.into(),
            border_color: ACCENT,
            border_width: if focused { 2. * self.scale } else { 0. },
            corner_radius: if rect[2] > 800. && rect[3] > 620. {
                0.
            } else {
                7. * self.scale
            },
            padding: if centered { 5. * self.scale } else { 0. },
            ..Default::default()
        };
        self.world.spawn((element, UiLayout::default()));
        if let Some(action) = action {
            self.hits.push(Hit {
                rect: [x, y, w, h],
                action,
                #[cfg(test)]
                label: text.to_owned(),
            });
        }
    }

    fn label(&mut self, rect: Rect, text: &str, size: f32, color: [f32; 4]) {
        self.item(rect, text, size, color, [0.; 4], None);
    }
    fn button(&mut self, rect: Rect, text: &str, action: Action, selected: bool) {
        let (fg, bg) = if selected {
            ([0.004, 0.023, 0.05, 1.], ACCENT)
        } else {
            (INK, NORMAL)
        };
        self.item(rect, text, 18., fg, bg, Some(action));
    }
    fn panel(&mut self, w: f32, h: f32) {
        let [x, y] = self.origin.map(|px| px / self.scale);
        self.item(
            [-x, -y, 2. * x, 2. * y],
            "",
            0.,
            INK,
            [0., 0.003, 0.01, 0.65],
            None,
        );
        self.item(
            [-w * 0.5, -h * 0.5, w, h],
            "",
            0.,
            INK,
            [0.014, 0.024, 0.041, 1.],
            None,
        );
    }
    fn hit(&self, [x, y]: [f32; 2]) -> Option<Action> {
        self.hits
            .iter()
            .find(|hit| {
                let [l, t, w, h] = hit.rect;
                x >= l && y >= t && x < l + w && y < t + h
            })
            .map(|hit| hit.action)
    }
    #[cfg(test)]
    pub(super) fn center(&self, label: &str) -> [f32; 2] {
        let [x, y, w, h] = self
            .hits
            .iter()
            .find(|hit| hit.label == label)
            .unwrap_or_else(|| panic!("找不到按钮 {label}"))
            .rect;
        [x + w * 0.5, y + h * 0.5]
    }

    fn prompt(&mut self, lang: Language, retried: bool, quitting: bool) {
        self.panel(608., 366.);
        self.label(
            [-266., -157., 532., 42.],
            lang.select(if retried { AGAIN_FAILED } else { UNSAVED }),
            24.,
            WARNING,
        );
        self.label(
            [-266., -106., 532., 68.],
            lang.select(CHECK_STORAGE),
            18.,
            DIM,
        );
        self.button(
            [-266., -20., 532., 46.],
            lang.select(if quitting { SAVE_AND_QUIT } else { RETRY }),
            Action::Save(SaveChoice::Retry),
            true,
        );
        if quitting {
            self.button(
                [-266., 39., 532., 46.],
                lang.select(CANCEL_QUIT),
                Action::Save(SaveChoice::CancelQuit),
                false,
            );
        }
        self.button(
            [-266., if quitting { 98. } else { 39. }, 532., 46.],
            lang.select(if quitting { QUIT_UNSAVED } else { SKIP_SAVE }),
            Action::Save(SaveChoice::Discard),
            false,
        );
    }

    fn settings(&mut self, player: &PlayerApp, prefs: &Preferences) {
        let lang = prefs.language;
        let menu = &player.menu;
        self.panel(720., 610.);
        self.label([-322., -279., 188., 46.], lang.select(SETTINGS), 28., INK);
        if player.settings.has_bindings() {
            for (device, x, label) in [
                (None, -124., GENERAL),
                (Some(Keyboard), 28., KEYS),
                (Some(Controller), 180., PAD),
            ] {
                self.button(
                    [x, -277., 142., 42.],
                    lang.select(label),
                    Action::Tab(device),
                    menu.device == device,
                );
            }
        }
        if let Some(device) = menu.device {
            self.bindings(player, lang, device);
        } else {
            self.label([-322., -211., 640., 30.], lang.select(LANGUAGE), 17., DIM);
            for (i, &language) in Language::ALL.iter().enumerate() {
                self.button(
                    [
                        -322. + 218. * (i % 3) as f32,
                        -171. + 55. * (i / 3) as f32,
                        208.,
                        45.,
                    ],
                    language.native_name(),
                    Action::Language(language),
                    lang == language,
                );
            }
            self.label([-322., -49., 530., 30.], lang.select(VOLUME), 17., DIM);
            self.label(
                [258., -49., 74., 30.],
                &format!("{}%", prefs.volume),
                18.,
                ACCENT,
            );
            self.item(
                [-322., -9., 644., 34.],
                "",
                0.,
                INK,
                NORMAL,
                Some(Action::Volume),
            );
            let w = 630. * f32::from(prefs.volume) / 100.;
            if w > 0. {
                self.item([-315., 4., w, 8.], "", 0., INK, ACCENT, None);
            }
            self.item([-322. + w, -4., 14., 24.], "", 0., INK, INK, None);
            self.label([-322., 47., 644., 33.], lang.select(QUALITY), 17., DIM);
            for (i, (preset, label)) in [
                (None, PROJECT),
                (Some(QualityPreset::Low), LOW),
                (Some(QualityPreset::Medium), MEDIUM),
                (Some(QualityPreset::High), HIGH),
            ]
            .into_iter()
            .enumerate()
            {
                self.button(
                    [-322. + 164. * i as f32, 88., 152., 45.],
                    lang.select(label),
                    Action::Quality(preset),
                    prefs.quality == preset,
                );
            }
            self.label([-322., 143., 644., 45.], lang.select(SCOPE), 16., DIM);
        }
        if player.settings.failed()
            || player
                .runner
                .as_ref()
                .is_some_and(|r| r.preferences_error().is_some())
        {
            self.label(
                [-322., 183., 644., 42.],
                lang.select(if player.settings.failed() {
                    FAILED
                } else {
                    BROKEN
                }),
                16.,
                WARNING,
            );
        }
        self.button(
            [-322., 230., 220., 46.],
            lang.select(match menu.device {
                Some(Keyboard) => RESET_KEYS,
                Some(Controller) => RESET_PAD,
                None => RESET,
            }),
            Action::Reset,
            false,
        );
        self.button(
            [10., 230., 146., 46.],
            lang.select(CANCEL),
            Action::Cancel,
            false,
        );
        self.button(
            [168., 230., 154., 46.],
            lang.select(APPLY),
            Action::Apply,
            true,
        );
    }

    fn bindings(&mut self, player: &PlayerApp, lang: Language, device: InputDevice) {
        let rows = player.settings.bindings(device);
        let page = player.menu.page;
        self.label(
            [-322., -221., 644., 37.],
            lang.select(match device {
                Controller if !player.menu.connected => NO_PAD,
                Controller => PAD_HINT,
                Keyboard => HINT,
            }),
            16.,
            DIM,
        );
        for (index, row) in rows.iter().enumerate().skip(page * PAGE).take(PAGE) {
            let y = -174. + 55. * (index % PAGE) as f32;
            let waiting = player.menu.listening == Some(index);
            let label = if waiting {
                lang.select(if device == Controller {
                    PRESS_PAD
                } else {
                    PRESS
                })
            } else {
                row.label()
            };
            let mut name = row.name.clone();
            for other in &row.others {
                name.push_str(" / ");
                name.push_str(other);
            }
            self.label(
                [-322., y, 278., 47.],
                &name,
                17.,
                if row.shared { WARNING } else { INK },
            );
            self.button([-36., y, 208., 44.], label, Action::Bind(index), waiting);
            if row.changed {
                self.button(
                    [183., y, 139., 44.],
                    lang.select(RESET_ONE),
                    Action::Revert(index),
                    false,
                );
            }
        }
        let count = rows.len().div_ceil(PAGE);
        if page > 0 {
            self.button([111., 110., 52., 42.], "<", Action::Page(false), false);
        }
        if page + 1 < count {
            self.button([270., 110., 52., 42.], ">", Action::Page(true), false);
        }
        if count > 1 {
            self.label(
                [192., 110., 78., 42.],
                &format!("{} / {count}", page + 1),
                17.,
                INK,
            );
        }
        if rows.iter().any(|r| r.shared) {
            self.label([-322., 105., 417., 62.], lang.select(SHARED), 16., WARNING);
        }
    }
}

impl PlayerApp {
    pub(super) fn modal(&self) -> bool {
        self.settings.is_open() || self.awaiting_save_choice() || self.failed
    }
    pub(super) fn has_overlay(&self) -> bool {
        self.modal()
            || self.menu.stats
            || self
                .saved_at
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
            || self
                .runner
                .as_ref()
                .is_some_and(|r| r.preferences_error().is_some())
    }

    pub(super) fn overlay(&self, size: [u32; 2]) -> Overlay {
        let mut ui = Overlay::new(size, self.menu.focus);
        let Some(runner) = &self.runner else {
            return ui;
        };
        let lang = runner.preferences().language;
        if self.failed {
            ui.panel(640., 204.);
            let msg = if self.diagnostics {
                self.error.as_deref().unwrap_or_default()
            } else {
                lang.select([
                    "游戏运行出错，请重新启动。",
                    "遊戲執行錯誤，請重新啟動。",
                    "A game error occurred. Please restart.",
                    "エラーが発生しました。再起動してください。",
                    "오류가 발생했습니다. 게임을 다시 시작하세요.",
                    "Ошибка игры. Перезапустите игру.",
                ])
            };
            ui.label([-280., -74., 560., 148.], msg, 18., WARNING);
        } else if self.awaiting_save_choice() {
            ui.prompt(lang, self.retry_failed, self.quit_after_save);
        } else if let Some(prefs) = self.settings.values() {
            ui.settings(self, prefs);
        } else {
            let (text, width) = if runner.preferences_error().is_some() {
                (settings_warning(lang).to_owned(), 536.)
            } else if self
                .saved_at
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
            {
                (saved_label(lang).to_owned(), 248.)
            } else if self.menu.stats {
                (
                    player_status(
                        lang,
                        runner.current_scene().as_deref(),
                        self.frames,
                        runner.world().len(),
                    ),
                    536.,
                )
            } else {
                return ui;
            };
            ui.item(
                [-width * 0.5, -300., width, 48.],
                &text,
                18.,
                INK,
                [0.014, 0.024, 0.041, 0.95],
                None,
            );
        }
        ui
    }
}

impl PlayerApp {
    pub(super) fn hardware_key(
        &mut self,
        key: winit::keyboard::KeyCode,
        pressed: bool,
        repeat: bool,
    ) {
        if repeat || self.failed {
            return;
        }
        let Some(code) = crate::keys::physical(key) else {
            return;
        };
        if self.modal() {
            if pressed {
                self.menu.modifiers.keys.insert(code);
                self.menu_key(code);
            } else {
                self.menu.modifiers.keys.remove(&code);
            }
            return;
        }
        // 工程已使用 Esc 时保留动作，Shift+Esc 仍可打开设置。
        let bound = self.input_map.as_ref().is_some_and(|map| {
            map.actions
                .values()
                .chain(map.axes.values().flat_map(|a| [&a.negative, &a.positive]))
                .flatten()
                .any(|b| {
                    matches!(b,Binding::Key(k) if *k==code)
                        || matches!(b,Binding::Combo(c) if c.key==code)
                })
        });
        let shift = self
            .input
            .gameplay()
            .keys
            .iter()
            .any(|k| matches!(k, KeyCode::ShiftLeft | KeyCode::ShiftRight));
        if pressed && code == KeyCode::Escape && (!bound || shift) {
            self.open_settings();
        } else if pressed && code == KeyCode::F3 && self.diagnostics && !bound {
            self.menu.stats = !self.menu.stats;
        } else {
            self.input.key(code, pressed);
        }
    }

    fn open_settings(&mut self) {
        if let Some(runner) = self.runner.as_mut() {
            self.settings.open(runner);
            self.menu.reset();
            self.menu
                .modifiers
                .keys
                .clone_from(&self.input.gameplay().keys);
            self.input.lose_focus();
            self.last_update = None;
            self.audio.clear();
        }
    }

    pub(super) fn gameplay_pad(&mut self, sample: Option<PadState>) {
        let start = |p: &PadState| p.buttons().contains(&PadButton::Start);
        let held = self.input.gameplay().pad.as_ref().is_some_and(start);
        self.input.set_pad(sample);
        if !held && self.input.gameplay().pad.as_ref().is_some_and(start) {
            let bound = self.input_map.as_ref().is_some_and(|map| {
                map.actions
                    .values()
                    .chain(map.axes.values().flat_map(|a| [&a.negative, &a.positive]))
                    .flatten()
                    .any(|b| *b == Binding::Pad(PadButton::Start))
            });
            if !bound {
                self.open_settings();
            }
        }
    }

    /// 进入菜单、绑定、恢复焦点或重新插入后都要求先回中。一次按下只能执行一个命令。
    pub(super) fn menu_pad(&mut self, sample: Option<PadState>) -> bool {
        let Some(pad) = sample else {
            self.menu.pad_ready = false;
            let lost = std::mem::take(&mut self.menu.connected);
            if lost && self.menu.device == Some(Controller) {
                self.menu.listening = None;
                return true;
            }
            return false;
        };
        let connected = !std::mem::replace(&mut self.menu.connected, true)
            && self.menu.device == Some(Controller);
        if pad.is_neutral() {
            self.menu.pad_ready = true;
            return connected;
        }
        if !std::mem::take(&mut self.menu.pad_ready) || pad.buttons().len() != 1 {
            return connected;
        }
        let button = *pad.buttons().first().unwrap();
        if let Some(index) = self.menu.listening {
            if self.menu.device == Some(Controller) {
                self.menu.listening = None;
                self.settings.rebind_button(index, Some(button));
            } else if button == PadButton::East {
                self.menu.listening = None;
            } else {
                return false;
            }
            return true;
        }
        self.menu_key(match button {
            PadButton::DpadLeft => KeyCode::ArrowLeft,
            PadButton::DpadRight => KeyCode::ArrowRight,
            PadButton::DpadUp => KeyCode::ArrowUp,
            PadButton::DpadDown => KeyCode::ArrowDown,
            PadButton::South => KeyCode::Enter,
            PadButton::East => KeyCode::Escape,
            _ => return false,
        });
        true
    }

    fn menu_key(&mut self, code: KeyCode) {
        use KeyCode::*;
        if let Some(index) = self.menu.listening {
            if self.menu.device == Some(Controller) && code != Escape {
                return;
            }
            if matches!(
                code,
                ShiftLeft | ShiftRight | AltLeft | AltRight | ControlLeft | ControlRight
            ) {
                return;
            }
            self.menu.listening = None;
            if code != Escape {
                let [shift, control, alt] = self.menu.modifiers.modifiers();
                self.settings.rebind(
                    index,
                    Some(Combo {
                        key: code,
                        shift,
                        control,
                        alt,
                    }),
                );
            }
            return;
        }
        if code == Escape {
            if self.settings.is_open() {
                self.activate(Action::Cancel);
            }
            return;
        }
        let ui = self.overlay(xgc_sim::DEFAULT_UI_VIEWPORT);
        if ui.hits.is_empty() {
            return;
        }
        let index = ui
            .hits
            .iter()
            .position(|hit| Some(hit.action) == self.menu.focus);
        let count = ui.hits.len();
        match code {
            ArrowLeft | ArrowRight if self.menu.focus == Some(Action::Volume) => {
                if let Some(v) = self.settings.edit() {
                    v.volume = if code == ArrowLeft {
                        v.volume.saturating_sub(1)
                    } else {
                        (v.volume + 1).min(100)
                    };
                }
            }
            ArrowLeft | ArrowUp | Tab | ArrowDown | ArrowRight => {
                let back = matches!(code, ArrowUp | ArrowLeft);
                let next = if back {
                    index.unwrap_or(0) + count - 1
                } else {
                    index.map_or(0, |i| i + 1)
                };
                self.menu.focus = Some(ui.hits[next % count].action);
            }
            Enter | Space => {
                if let Some(i) = index {
                    self.activate(ui.hits[i].action);
                } else {
                    self.menu.focus = Some(ui.hits[0].action);
                }
            }
            _ => {}
        }
    }

    fn activate(&mut self, action: Action) {
        self.menu.listening = None;
        self.menu.pressed = None;
        match action {
            Action::Save(choice) => {
                self.resolve_save(choice);
                self.menu.reset();
                self.last_update = None;
            }
            Action::Tab(device) => {
                self.menu.device = device;
                self.menu.page = 0;
            }
            Action::Page(forward) => {
                let Some(device) = self.menu.device else {
                    return;
                };
                let max = self.settings.bindings(device).len().saturating_sub(1) / PAGE;
                self.menu.page = if forward {
                    (self.menu.page + 1).min(max)
                } else {
                    self.menu.page.saturating_sub(1)
                };
                self.menu.focus = None;
            }
            Action::Bind(index) => {
                self.menu.listening = Some(index);
                self.menu.pad_ready = false;
            }
            Action::Revert(index) => match self.menu.device {
                Some(Keyboard) => self.settings.rebind(index, None),
                Some(Controller) => self.settings.rebind_button(index, None),
                None => {}
            },
            Action::Cancel => self.settings.cancel(),
            Action::Apply => {
                if let Some(runner) = self.runner.as_mut() {
                    if self.settings.apply(runner, &mut self.input_map) {
                        self.render_settings.1 =
                            runner.preferences().render_quality(self.project_quality);
                        self.quality_changed = true;
                    }
                }
            }

            Action::Reset => {
                if let Some(device) = self.menu.device {
                    self.settings.reset_bindings(device);
                } else if let Some(prefs) = self.settings.edit() {
                    *prefs = Preferences::default();
                }
            }
            Action::Language(_) | Action::Quality(_) => {
                if let Some(prefs) = self.settings.edit() {
                    match action {
                        Action::Language(l) => prefs.language = l,
                        Action::Quality(q) => prefs.quality = q,
                        _ => unreachable!(),
                    }
                }
            }
            Action::Volume => {}
        }
        if !self.modal() {
            self.menu.reset();
            self.last_update = None;
            self.input.lose_focus();
        }
    }

    pub(super) fn scroll(&mut self, delta: f32) {
        if self.menu.device.is_some() && delta != 0. {
            self.activate(Action::Page(delta < 0.));
        }
    }

    fn drag_volume(&mut self, layout: &Overlay, x: f32) -> bool {
        let volume = (((x - layout.origin[0]) / layout.scale + 315.) / 6.3)
            .round()
            .clamp(0., 100.) as u8;
        if self.settings.values().is_none_or(|v| v.volume == volume) {
            return false;
        }
        if let Some(v) = self.settings.edit() {
            v.volume = volume;
            return true;
        }
        false
    }

    /// 同一控件内移动只改指针位置，不构建世界，也不触发交换链呈现。
    pub(super) fn hover(&mut self, layout: &Overlay, point: Option<[f32; 2]>) -> bool {
        let focus = point.and_then(|p| layout.hit(p));
        let changed = self.menu.focus != focus;
        self.menu.focus = focus;
        let dragged = self.menu.pressed == Some(Action::Volume)
            && point.is_some_and(|p| self.drag_volume(layout, p[0]));
        changed || dragged
    }

    pub(super) fn overlay_touch(
        &mut self,
        layout: &Overlay,
        id: u64,
        phase: window::TouchPhase,
        point: Option<[f32; 2]>,
    ) {
        use window::TouchPhase::*;
        if phase == Start {
            if !self.menu.touching() && self.menu.pressed.is_none() {
                if let Some(pos) = point {
                    self.menu.finger = Some(id);
                    self.overlay_click(layout, pos, true);
                }
            }
            return;
        }
        if self.menu.finger != Some(id) {
            return;
        }
        match (phase, point) {
            (Move, Some(_)) => {
                self.hover(layout, point);
            }
            (End, Some(pos)) => {
                self.menu.finger = None;
                self.overlay_click(layout, pos, false);
                self.menu.cursor_left();
            }
            _ => {
                self.menu.finger = None;
                self.menu.cursor_left();
            }
        }
    }

    pub(super) fn overlay_click(&mut self, layout: &Overlay, point: [f32; 2], pressed: bool) {
        let hit = layout.hit(point);
        self.menu.focus = hit;
        if pressed {
            self.menu.listening = None;
            self.menu.pressed = hit;
            if hit == Some(Action::Volume) {
                self.drag_volume(layout, point[0]);
            }
        } else if let Some(action) = self.menu.pressed.take() {
            if hit == Some(action) {
                self.activate(action);
            }
        }
    }
}
