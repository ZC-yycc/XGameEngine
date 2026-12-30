//! Scene 与 Game 只拥有视图状态。布局先给出命中矩形，再由应用帧统一采样、步进和绘制。
use super::{
    egui, egui_wgpu, fit_viewport, hud, navigation::Orbit, theme::*, wgpu, windows::Tab, EditorApp,
    DEFAULT_UI_VIEWPORT,
};
use egui::{Rect, Ui};
use xgc_asset::localization::GameText;
mod display;

#[derive(Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub(super) enum Dock {
    #[default]
    Closed,
    GameOnly,
    Bottom,
    Top,
    Right,
    Left,
    Tabs,
}

impl Dock {
    pub(super) fn side_by_side(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub(super) fn game_first(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }
}

pub(super) struct Picture {
    pub texture: wgpu::Texture,
    pub handle: egui::TextureId,
    pub targets: xgc_render::ViewTargets,
}

struct EditView {
    orbit: Orbit,
    dock: Dock,
    fraction: f32,
    active: bool,
    collision: bool,
    immersive: bool,
}

pub(super) struct Game {
    pub(super) dock: Dock,
    pub active: bool,
    pub(super) fraction: f32,
    edit: Option<EditView>,
    pub scene_visible: bool,
    pub image: Option<Rect>,
    pub size: [u32; 2],
    display: display::Display,
    play_focused: bool,
    pub focused: bool,
    pub muted: bool,
    pub picture: Option<Picture>,
    pub text: Option<Result<GameText, String>>,
    stale: bool,
}

pub(super) fn split_id() -> egui::Id {
    egui::Id::new("xgc-game-split")
}

pub(super) struct ViewDrag(pub bool);

pub(super) fn view_handle(title: egui::Response, game: bool) -> egui::Response {
    let title = title.interact(egui::Sense::drag());
    super::clicks::title_drag(&title, ViewDrag(game));
    title
}

impl Default for Game {
    fn default() -> Self {
        Self {
            dock: Dock::Closed,
            active: false,
            fraction: 0.5,
            edit: None,
            scene_visible: true,
            image: None,
            size: DEFAULT_UI_VIEWPORT,
            display: Default::default(),
            play_focused: true,
            focused: true,
            muted: false,
            picture: None,
            text: None,
            stale: false,
        }
    }
}

impl Game {
    pub(super) fn invalidate(&mut self) {
        self.text = None;
        self.stale = true;
    }

    pub(super) fn open(&mut self) {
        if self.dock == Dock::Closed || self.dock == Dock::Tabs {
            self.dock = Dock::Bottom;
        }
        self.active = true;
    }

    pub(super) fn show_scene(&mut self) {
        self.active = false;
        if self.dock != Dock::Closed {
            self.dock = Dock::Tabs;
        }
    }

    // 每个关闭键只作用于其所属视图。中央区域至少保留一个视图。
    pub(super) fn close_scene(&mut self) {
        self.dock = Dock::GameOnly;
        self.active = true;
    }

    fn close_game(&mut self) {
        self.dock = Dock::Closed;
        self.active = false;
    }

    pub(super) fn keyboard_focus(ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.has_focus(egui::Id::new("game-input")))
    }

    pub(super) fn release_focus(&mut self, ctx: &egui::Context) {
        ctx.memory_mut(|m| m.surrender_focus(egui::Id::new("game-input")));
        self.focused = false;
    }

    pub(super) fn split_axis(&self, area: Rect, horizontal: bool) -> Option<(f32, f32)> {
        let axis = usize::from(!horizontal);
        let total = area.size()[axis];
        let (required, min) = if horizontal {
            (780., 380.)
        } else {
            (320., 146.)
        };
        if total < required {
            return None;
        }
        let size = (total * self.fraction).round().clamp(min, total - min);
        Some((area.min[axis] + size, min))
    }

    fn split(&mut self, ui: &mut Ui, area: Rect, release: Option<egui::Pos2>) -> (Rect, Rect) {
        let horizontal = self.dock.side_by_side();
        let axis = usize::from(!horizontal);
        let total = area.size()[axis];
        let (mut center, min) = self.split_axis(area, horizontal).unwrap();
        let start = area.min[axis];
        // 拖动和双击分别命中同一条线。按下就捕获，避免下一帧已经松手时错过整段移动。
        let dragging = ui.ctx().dragged_id() == Some(split_id());
        let position = ui.input(|i| {
            if dragging && i.pointer.primary_down() && i.pointer.is_decidedly_dragging() {
                i.pointer.interact_pos()
            } else {
                release.filter(|_| !i.pointer.primary_clicked())
            }
        });
        if let Some(pos) = position {
            let size = (pos[axis] - start).clamp(min, total - min);
            self.fraction = size / total;
            center = start + size.round();
        }
        let mut divider = area;
        divider.min[axis] = center - 3.;
        divider.max[axis] = center + 3.;
        let response = ui.interact(divider, split_id(), egui::Sense::drag());
        let click = ui.interact(divider, split_id().with("reset"), egui::Sense::click());
        let hovered = response.hovered() || click.hovered();
        if dragging || hovered {
            ui.ctx().set_cursor_icon(if horizontal {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            });
        }
        if super::clicks::twice(&click, "game-split") {
            self.fraction = 0.5;
        }
        ui.painter()
            .rect_filled(divider, 0., if dragging || hovered { BLUE } else { FIELD });
        // 比例始终量左侧或上侧，不因拖动的是哪一个标题而变化。
        let mut first = area;
        let mut second = area;
        first.max[axis] = divider.min[axis];
        second.min[axis] = divider.max[axis];
        if self.dock.game_first() {
            (second, first)
        } else {
            (first, second)
        }
    }

    fn tabs(&mut self, ui: &mut Ui, can_split: bool) {
        ui.horizontal(|ui| {
            ui.set_height(28.);
            for (active, title) in [(false, "Scene"), (true, "Game")] {
                if !active && self.dock == Dock::GameOnly {
                    continue;
                }
                let tab = ui.selectable_label(self.active == active, title);
                if view_handle(tab, active)
                    .on_hover_text("Drag to split views")
                    .clicked()
                {
                    self.active = active;
                }
                if tool(ui, Icon::Close, "", MUTED, false)
                    .on_hover_text(if active { "Close Game" } else { "Close Scene" })
                    .clicked()
                {
                    if active {
                        self.close_game();
                    } else {
                        self.close_scene();
                    }
                }
            }
            if can_split
                && ui
                    .button("Split")
                    .on_hover_text("Dock Game below Scene")
                    .clicked()
            {
                self.dock = Dock::Bottom;
            }
        });
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        split: bool,
        can_side: bool,
        immersive: &mut bool,
    ) -> Option<Tab> {
        let mut open = None;
        let width = ui.available_width();
        ui.set_min_width(width);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = if width < 510. { 2. } else { 3. };
            ui.set_min_height(28.);
            if split
                && view_handle(tool(ui, Icon::Play, "Game", GREEN, self.active), true)
                    .on_hover_text("Maximize Game   F11   •   Drag to rearrange views")
                    .clicked()
            {
                self.active = true;
                *immersive = true;
            }
            self.frame_controls(ui);
            if tool(
                ui,
                Icon::Sound,
                if width > 620. {
                    if self.muted {
                        "Unmute"
                    } else {
                        "Mute"
                    }
                } else {
                    ""
                },
                INK,
                self.muted,
            )
            .on_hover_text(if self.muted {
                "Unmute Play audio"
            } else {
                "Mute Play audio"
            })
            .clicked()
            {
                self.muted = !self.muted;
            }
            if tool(
                ui,
                Icon::Focus,
                if width > 710. { "Play Focused" } else { "" },
                INK,
                self.play_focused,
            )
            .on_hover_text("Send keyboard input to Game when Play starts")
            .clicked()
            {
                self.play_focused = !self.play_focused;
            }
            self.display.guide_button(ui, width < 592.);
            let stats = if split && width < 510. {
                tool(ui, Icon::Details, "", INK, false)
            } else {
                ui.button("Stats")
            };
            if stats
                .on_hover_text("Stats   Inspect the rendered game frame")
                .clicked()
            {
                open = Some(Tab::Stats);
            }
            if tool(
                ui,
                Icon::Light,
                if width >= 646. { "Gizmos" } else { "" },
                INK,
                false,
            )
            .on_hover_text("Gizmos   Open Scene overlays without changing the Game image")
            .clicked()
            {
                open = Some(Tab::Gizmos);
            }
            if split {
                // 自动换行布局的 available_width 是整行宽度，只能用游标到右端的余量。
                let gap =
                    ui.available_rect_before_wrap().width() - if can_side { 137. } else { 82. };
                // 只有整个布局组都能放下时才靠右，避免关闭键单独挤到下一行。
                if gap < 0. {
                    ui.end_row();
                } else {
                    ui.add_space(gap);
                }
                if can_side {
                    let (label, next) = match self.dock {
                        Dock::Top => ("Left", Dock::Left),
                        Dock::Left => ("Above", Dock::Top),
                        Dock::Right => ("Below", Dock::Bottom),
                        _ => ("Right", Dock::Right),
                    };
                    if ui.button(label).clicked() {
                        self.dock = next;
                    }
                }
                if ui.button("Tabs").clicked() {
                    self.active = true;
                    self.dock = Dock::Tabs;
                }
                if tool(ui, Icon::Close, "", MUTED, false)
                    .on_hover_text("Close Game")
                    .clicked()
                {
                    self.close_game();
                }
            }
        });
        open
    }

    fn input(&mut self, ui: &mut Ui, start: bool, playing: bool) {
        let ctx = ui.ctx();
        let id = egui::Id::new("game-input");
        let pressed = ctx.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        if let Some(p) = pressed {
            if self.visible_image().is_some_and(|r| r.contains(p)) {
                self.active = true;
            }
        }
        let Some(rect) = self.visible_image().filter(|_| {
            playing
                && !self.display.panning()
                && ctx.input(|i| i.focused)
                && !ctx.memory(|m| m.any_popup_open())
        }) else {
            self.focused = false;
            ctx.memory_mut(|m| m.surrender_focus(id));
            return;
        };
        let input = ui.interact(rect, id, egui::Sense::click());
        let clicked = pressed.is_some_and(|p| rect.contains(p)) && input.contains_pointer();
        if clicked || (start && self.play_focused) {
            input.request_focus();
        } else if pressed.is_some() {
            input.surrender_focus();
        }
        self.focused = input.has_focus();
        if self.focused {
            ctx.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
            ui.painter()
                .rect_stroke(rect.expand(1.), 0., egui::Stroke::new(1., BLUE));
        }
    }
}

impl EditorApp<'_> {
    /// 运行中观察的是副本。进入 Play 时记下观察机位，停止后原样取回。
    pub(super) fn view_layout(&mut self, ui: &mut Ui) -> Rect {
        let playing = self.state.is_playing();
        let release = self.resize_release(split_id());
        let game = &mut self.game;
        let start = playing && game.edit.is_none();
        if start {
            game.edit = Some(EditView {
                orbit: self.orbit.clone(),
                dock: game.dock,
                fraction: game.fraction,
                active: game.active,
                collision: self.show_collision,
                immersive: self.immersive,
            });
            if game.dock == Dock::Closed {
                game.dock = Dock::Tabs;
            }
            game.active = true;
            game.invalidate();
        } else if !playing {
            if let Some(EditView {
                orbit,
                dock,
                fraction,
                active,
                collision,
                immersive,
            }) = game.edit.take()
            {
                self.immersive = immersive;
                ui.ctx().request_repaint();
                self.show_collision = collision;
                self.orbit = orbit;
                game.dock = dock;
                game.fraction = fraction;
                game.active = active;
                game.invalidate();
            }
        }
        let available = ui.available_rect_before_wrap();
        if self.windows.maximized() {
            game.scene_visible = false;
            game.image = None;
            game.input(ui, false, false);
            return available;
        }
        let can_side = game.split_axis(available, true).is_some();
        let can_split = game.split_axis(available, false).is_some();
        let open = game.dock != Dock::Closed && self.hud.is_none();
        let split = open
            && !self.immersive
            && match game.dock {
                Dock::Bottom | Dock::Top => can_split,
                Dock::Right | Dock::Left => can_side,
                _ => false,
            };
        let (scene, area) = if split {
            let (scene, game_rect) = game.split(ui, available, release);
            if ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| scene.contains(p))
            }) {
                game.active = false;
            }
            (scene, Some(game_rect))
        } else if open {
            game.tabs(ui, can_split && !self.immersive);
            let rect = ui.available_rect_before_wrap();
            (rect, game.active.then_some(rect))
        } else {
            (available, None)
        };
        game.scene_visible = split || area.is_none();
        let mut open_tool = None;
        if let Some(area) = area {
            let mut body = ui.new_child(egui::UiBuilder::new().id_salt("game-view").max_rect(area));
            body.set_clip_rect(area.intersect(ui.clip_rect()));
            let muted = game.muted;
            egui::Frame::none()
                .fill(PANEL)
                .inner_margin(egui::Margin::symmetric(6., 4.))
                .show(&mut body, |ui| {
                    open_tool = game.controls(ui, split, can_side, &mut self.immersive);
                });
            if muted != game.muted {
                self.play_audio.clear();
            }
            let rest = body.available_rect_before_wrap().intersect(area);
            game.image = game.display.place(&body, rest, game.size);
        } else {
            game.image = None;
        }
        game.input(ui, start, playing && self.prompt.is_none());
        if let Some(tab) = open_tool {
            if tab == Tab::Stats {
                self.game_stats();
            } else {
                self.open_tab(tab);
            }
        }
        scene
    }

    pub(super) fn prepare_game(&mut self, painter: &mut egui_wgpu::Renderer) {
        let game = &mut self.game;
        let visible = game.image.is_some();
        let viewport = self.viewport.as_ref().unwrap();
        if std::mem::take(&mut game.stale)
            || !visible
            || game
                .picture
                .as_ref()
                .is_some_and(|p| [p.texture.width(), p.texture.height()] != game.size)
        {
            if let Some(old) = game.picture.take() {
                painter.free_texture(&old.handle);
            }
        }
        if !visible {
            game.text = None;
            return;
        }
        if game.picture.is_none() {
            let (texture, handle) = Self::viewport_texture(&viewport.context, painter, game.size);
            game.picture = Some(Picture {
                texture,
                handle,
                targets: Default::default(),
            });
        }
        if !self.state.is_playing() && game.text.is_none() {
            game.text = Some(
                hud::load_text(&self.state, xgc_host::Language::English).map(|mut text| {
                    hud::preview_languages(&mut text);
                    text
                }),
            );
        }
    }

    pub(super) fn draw_views(&mut self, ui: &mut Ui) -> Result<(), String> {
        self.render_viewport()?;
        let Some(image) = self.game.image else {
            return Ok(());
        };
        let Some(clip) = self.game.visible_image() else {
            return Ok(());
        };
        if let Some(Err(error)) = &self.game.text {
            let mut body = ui.new_child(egui::UiBuilder::new().max_rect(clip));
            body.set_clip_rect(clip);
            body.colored_label(GOLD, "Cannot load Game text or input");
            if body.button("Retry").on_hover_text(error).clicked() {
                self.game.invalidate();
            }
        } else if let Some(pic) = &self.game.picture {
            let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
            let painter = ui.ctx().layer_painter(ui.layer_id());
            painter
                .with_clip_rect(clip)
                .image(pic.handle, image, uv, egui::Color32::WHITE);
            self.game
                .display
                .guides(&painter, self.state.world(), self.game.size, image, clip);
        }
        Ok(())
    }
}
