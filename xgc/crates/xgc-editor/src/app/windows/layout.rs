//! 只记录停靠与分隔线。切换布局不关闭窗口模型，草稿和长任务仍可由 Window 找回。
use super::super::personal::{self, ReadError};
use super::{super::game::Dock, EditorApp, Groups, Tab, Zone};
use eframe::egui::{self, containers::panel::PanelState, Context, Id, Ui};
use std::path::PathBuf;

const PANELS: [(&str, usize); 11] = [
    ("xgc-hierarchy", 0),
    ("xgc-inspector", 0),
    ("work-right", 0),
    ("assets-beside-log", 0),
    ("work-bottom", 1),
    ("play-log", 1),
    ("content", 1),
    ("columns-inspector", 0),
    ("columns-assets", 0),
    ("columns-tree", 0),
    ("columns-log", 1),
];

// egui 每帧都会回存受限后的面板尺寸。窗口暂时变小时仍保留用户的分隔线位置，
// 若拖动产生了不同的实际尺寸，则以新位置为准。
pub(super) fn constrained_panel(
    ctx: &Context,
    name: &str,
    axis: usize,
    range: std::ops::RangeInclusive<f32>,
    draw: impl FnOnce(std::ops::RangeInclusive<f32>),
) {
    let id = Id::new(name);
    let saved = PanelState::load(ctx, id).filter(|p| !range.contains(&p.size()[axis]));
    let limit = saved
        .as_ref()
        .map(|p| p.size()[axis].clamp(*range.start(), *range.end()));
    draw(range);
    if let (Some(state), Some(bound)) = (saved, limit) {
        if PanelState::load(ctx, id).is_some_and(|p| (p.size()[axis] - bound).abs() < 0.01) {
            ctx.data_mut(|data| data.insert_persisted(id, state));
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    sizes: [Option<f32>; PANELS.len()],
    left_width: Option<f32>,
    game: Dock,
    active_game: bool,
    fraction: f32,
    log: bool,
    content: Option<bool>,
    groups: Groups,
    columns: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            sizes: [None; PANELS.len()],
            left_width: None,
            game: Dock::Closed,
            active_game: false,
            fraction: 0.5,
            log: false,
            content: None,
            groups: Groups::default(),
            columns: false,
        }
    }
}

impl Layout {
    fn capture(app: &EditorApp<'_>, ctx: &Context) -> Self {
        Self {
            sizes: PANELS
                .map(|(id, axis)| PanelState::load(ctx, Id::new(id)).map(|p| p.size()[axis])),
            left_width: PanelState::load(ctx, Id::new("work-left")).map(|panel| panel.size().x),
            game: app.game.dock,
            active_game: app.game.active,
            fraction: app.game.fraction,
            log: app.diagnostics.open,
            content: app.content_open,
            groups: app.windows.groups.clone(),
            columns: app.windows.layout.columns,
        }
    }

    fn valid(&self) -> bool {
        self.sizes
            .iter()
            .chain([&self.left_width])
            .flatten()
            .all(|n| (1.0..=32768.).contains(n))
            && (0.0..1.).contains(&self.fraction)
            && self.fraction > 0.
            && (self.game != Dock::Closed || !self.active_game)
            && (self.game != Dock::GameOnly || self.active_game)
            && self.groups.valid()
    }

    fn apply(self, app: &mut EditorApp<'_>, ctx: &Context) {
        // 只恢复有意义的轴；实际尺寸由面板在当前屏幕上重新约束。
        ctx.data_mut(|data| {
            for ((name, axis), size) in PANELS
                .into_iter()
                .zip(self.sizes)
                .chain([(("work-left", 0), self.left_width)])
            {
                let id = Id::new(name);
                data.remove::<PanelState>(id);
                if let Some(value) = size {
                    let mut size = egui::Vec2::ZERO;
                    size[axis] = value;
                    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
                    data.insert_persisted(id, PanelState { rect });
                }
            }
        });
        app.immersive = false;
        if self.game != Dock::Closed {
            app.hud = None;
        }
        app.game.dock = self.game;
        app.game.active = self.active_game;
        app.game.fraction = self.fraction;
        app.diagnostics.open = self.log;
        app.content_open = self.content;
        app.windows.restore();
        app.windows.change = None;
        app.precise.floating = false;
        let mut groups = self.groups;
        if app.state.current_scene().is_none() {
            groups.standalone();
        } else {
            groups.remove(super::Tab::SaveScene);
        }
        for tab in groups.tabs() {
            app.request_tab(tab);
        }
        app.windows.groups = groups;
        app.windows.layout.columns = self.columns;
    }
}

#[derive(Clone, Copy)]
enum Command {
    Level,
    Debug,
    Columns,
    Save,
    Restore,
    Reset,
    Startup,
}

#[derive(Default)]
pub(super) struct Controls {
    pub(super) columns: bool,
    path: Option<PathBuf>,
    pending: Option<Command>,
    resize: Option<Resize>,
}

impl Controls {
    pub(super) fn buttons(&mut self, ui: &mut Ui, menu: bool) {
        let mut draw = |ui: &mut Ui, (command, label): (Command, &str)| {
            let enabled =
                self.path.is_some() || !matches!(command, Command::Save | Command::Restore);
            let button = egui::Button::new(label).frame(!menu);
            let button = if menu {
                button.min_size(egui::vec2(175., 22.))
            } else {
                button
            };
            if ui
                .add_enabled(enabled, button)
                .on_disabled_hover_text("No personal settings directory available")
                .clicked()
            {
                self.pending = Some(command);
                if menu {
                    ui.close_menu();
                }
                ui.ctx().request_repaint();
            }
        };
        let presets = [
            (Command::Level, "Level Layout"),
            (Command::Debug, "Debug Layout"),
            (Command::Columns, "Columns Layout"),
        ];
        let actions = [
            (Command::Save, "Save Layout"),
            (Command::Restore, "Restore Layout"),
            (Command::Reset, "Reset Layout"),
        ];
        if menu {
            // 停靠操作在下方。两列给 720 高度的最后一排按钮保留点击空间。
            egui::Grid::new("workspace-layouts")
                .spacing([12., 4.])
                .show(ui, |ui| {
                    for (preset, action) in presets.into_iter().zip(actions) {
                        draw(ui, preset);
                        draw(ui, action);
                        ui.end_row();
                    }
                });
        } else {
            for entry in presets.into_iter().chain(actions) {
                draw(ui, entry);
            }
        }
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn enable_layouts(&mut self, path: PathBuf) {
        self.windows.layout = Controls {
            columns: false,
            path: Some(path),
            pending: Some(Command::Startup),
            resize: None,
        };
    }

    // 下一帧建面板之前统一执行，避免单帧内更换正在遍历的页签或混用新旧尺寸。
    pub(in crate::app) fn apply_layout_command(&mut self, ctx: &Context) {
        let Some(command) = self.windows.layout.pending.take() else {
            return;
        };
        let message = match command {
            Command::Reset => {
                Layout::default().apply(self, ctx);
                "Default layout. Save Layout to keep it."
            }
            Command::Level => {
                let mut groups = Groups::default();
                groups.dock(Tab::Hierarchy, Zone::Right);
                groups.dock(Tab::Inspector, Zone::Right);
                groups.select(Tab::Hierarchy);
                Layout {
                    groups,
                    content: Some(true),
                    ..Layout::default()
                }
                .apply(self, ctx);
                "Level layout. Save Layout to keep it."
            }
            Command::Debug | Command::Columns => {
                let columns = matches!(command, Command::Columns);
                Layout {
                    columns,
                    game: Dock::Bottom,
                    active_game: true,
                    log: true,
                    content: Some(true),
                    ..Layout::default()
                }
                .apply(self, ctx);
                if columns && ctx.screen_rect().width() < 1740. {
                    "Columns layout needs 1740 points. Expand the window to see all columns."
                } else if columns {
                    "Columns layout. Save Layout to keep it."
                } else {
                    "Debug layout. Save Layout to keep it."
                }
            }
            Command::Save => {
                let layout = Layout::capture(self, ctx);
                let path = self.windows.layout.path.as_ref().unwrap();
                if layout.valid() && personal::save(path, &layout) {
                    "Layout saved on this device"
                } else {
                    "Could not save layout. Check your settings directory and try again."
                }
            }
            Command::Startup | Command::Restore => {
                let path = self.windows.layout.path.as_ref().unwrap();
                let startup = matches!(command, Command::Startup);
                match personal::load(path, Layout::valid) {
                    Ok(None) => {
                        if startup {
                            return;
                        }
                        "No saved layout. Use Save Layout first."
                    }
                    Err(ReadError::Access) => {
                        "Could not read layout. Check your settings directory and try again."
                    }
                    Err(ReadError::Invalid) => "Invalid layout. Use Save Layout to replace it.",
                    Ok(Some(layout)) => {
                        layout.apply(self, ctx);
                        if startup {
                            return;
                        }
                        "Saved layout restored"
                    }
                }
            }
        };
        self.status = Some(message.into());
    }
}

// 只记录正在调整的分隔线，不重载整份布局，避免重建页签或触发编辑命令。
enum Resize {
    Views(f32),
    Panel {
        id: Id,
        axis: usize,
        original: PanelState,
    },
}

impl Resize {
    fn start(ctx: &Context, handle: Id, fraction: f32) -> Option<Self> {
        if handle == crate::app::game::split_id() {
            return Some(Self::Views(fraction));
        }
        // egui 0.30 的 SidePanel 和 TopBottomPanel 用同一规则注册分隔线。
        let (id, axis) = PANELS
            .into_iter()
            .chain([("work-left", 0)])
            .map(|(name, axis)| (Id::new(name), axis))
            .find(|(id, _)| id.with("__resize") == handle)?;
        Some(Self::Panel {
            id,
            axis,
            original: PanelState::load(ctx, id)?,
        })
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn track_resize(&mut self, ctx: &Context, interrupted: bool) {
        let drag = &mut self.windows.layout.resize;
        if let Some(handle) = ctx.drag_started_id() {
            if drag.is_none() {
                *drag = Resize::start(ctx, handle, self.game.fraction);
            }
        }
        if drag.is_none() {
            return;
        }
        if interrupted || ctx.input_mut(|i| i.consume_key(i.modifiers, egui::Key::Escape)) {
            ctx.stop_dragging();
            match drag.take().unwrap() {
                Resize::Views(fraction) => self.game.fraction = fraction,
                Resize::Panel { id, original, .. } => {
                    ctx.data_mut(|d| d.insert_persisted(id, original))
                }
            }
            ctx.request_repaint();
        } else if ctx.dragged_id().is_none() {
            *drag = None;
        }
    }

    pub(in crate::app) fn resize_hint(&self, ctx: &Context) {
        use crate::app::theme::{BLUE, FIELD, INK};
        let Some(drag) = &self.windows.layout.resize else {
            return;
        };
        let Some(pointer) = ctx.pointer_interact_pos() else {
            return;
        };
        let label = match drag {
            Resize::Views(_) => {
                let first = (100. * self.game.fraction).round() as u32;
                let game = if self.game.dock.game_first() {
                    first
                } else {
                    100 - first
                };
                format!("Scene {}%   Game {game}%", 100 - game)
            }
            Resize::Panel { id, axis, .. } => {
                let Some(panel) = PanelState::load(ctx, *id) else {
                    return;
                };
                let name = if *axis == 0 { "Width" } else { "Height" };
                format!("{name} {:.0} pt", panel.size()[*axis])
            }
        };
        // 提示只绘制，不参与命中测试，也不能在屏幕边缘盖住鼠标。
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            Id::new("resize-feedback"),
        ));
        let text = painter.layout_no_wrap(
            format!("{label}    Esc to cancel"),
            egui::FontId::proportional(13.),
            INK,
        );
        let inset = egui::vec2(9., 5.);
        let size = text.size() + 2. * inset;
        let screen = ctx.screen_rect().shrink(5.);
        let mut pos = pointer + egui::vec2(16., -size.y - 16.);
        if pos.x + size.x > screen.right() {
            pos.x = pointer.x - size.x - 16.;
        }
        if pos.y < screen.top() {
            pos.y = pointer.y + 16.;
        }
        let rect = egui::Rect::from_min_size(pos.max(screen.min), size);
        painter.rect_filled(rect, 4., FIELD);
        painter.rect_stroke(rect, 4., egui::Stroke::new(1., BLUE));
        painter.galley(rect.min + inset, text, INK);
    }
}
