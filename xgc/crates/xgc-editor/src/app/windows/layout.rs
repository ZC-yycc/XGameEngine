//! 只记录停靠与分隔线。切换布局不关闭窗口模型，草稿和长任务仍可由 Window 找回。
use super::{super::game::Dock, EditorApp, Tab};
use eframe::egui::{self, containers::panel::PanelState, Context, Id, Ui};
use std::{fs::File, io::Read, path::PathBuf};

const PANELS: [(&str, usize); 7] = [
    ("xgc-hierarchy", 0),
    ("xgc-inspector", 0),
    ("work-right", 0),
    ("assets-beside-log", 0),
    ("work-bottom", 1),
    ("play-log", 1),
    ("content", 1),
];

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    sizes: [Option<f32>; PANELS.len()],
    game: Dock,
    active_game: bool,
    fraction: f32,
    log: bool,
    content: Option<bool>,
    tabs: Vec<Tab>,
    active: Option<Tab>,
    right: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            sizes: [None; PANELS.len()],
            game: Dock::Closed,
            active_game: false,
            fraction: 0.5,
            log: false,
            content: None,
            tabs: Vec::new(),
            active: None,
            right: false,
        }
    }
}

impl Layout {
    fn capture(app: &EditorApp<'_>, ctx: &Context) -> Self {
        Self {
            sizes: PANELS
                .map(|(id, axis)| PanelState::load(ctx, Id::new(id)).map(|p| p.size()[axis])),
            game: app.game.dock,
            active_game: app.game.active,
            fraction: app.game.fraction,
            log: app.diagnostics.open,
            content: app.content_open,
            tabs: app.windows.tabs.clone(),
            active: app.windows.active,
            right: app.windows.right,
        }
    }

    fn valid(&self) -> bool {
        self.sizes
            .iter()
            .flatten()
            .all(|n| (1.0..=32768.).contains(n))
            && (0.0..1.).contains(&self.fraction)
            && self.fraction > 0.
            && (self.game != Dock::Closed || !self.active_game)
            && self
                .tabs
                .iter()
                .enumerate()
                .all(|(i, tab)| !self.tabs[..i].contains(tab))
            && self.active.is_none_or(|t| self.tabs.contains(&t))
    }

    fn apply(self, app: &mut EditorApp<'_>, ctx: &Context) {
        // 只恢复有意义的轴；实际尺寸由面板在当前屏幕上重新约束。
        ctx.data_mut(|data| {
            for ((name, axis), size) in PANELS.into_iter().zip(self.sizes) {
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
        app.windows.tabs.clear();
        for tab in self.tabs {
            if tab == Tab::Preferences || app.state.current_scene().is_some() {
                app.request_tab(tab);
            }
        }
        app.windows.active = self.active.filter(|t| app.windows.tabs.contains(t));
        app.windows.right = self.right;
    }
}

#[derive(Clone, Copy)]
enum Command {
    Debug,
    Save,
    Restore,
    Reset,
    Startup,
}

#[derive(Default)]
pub(super) struct Controls {
    path: Option<PathBuf>,
    pending: Option<Command>,
}

impl Controls {
    pub(super) fn buttons(&mut self, ui: &mut Ui, menu: bool) {
        for (command, label) in [
            (Command::Debug, "Debug Layout"),
            (Command::Save, "Save Layout"),
            (Command::Restore, "Restore Layout"),
            (Command::Reset, "Reset Layout"),
        ] {
            let enabled = self.path.is_some() || matches!(command, Command::Debug | Command::Reset);
            if ui
                .add_enabled(enabled, egui::Button::new(label).frame(!menu))
                .on_disabled_hover_text("No personal settings directory available")
                .clicked()
            {
                self.pending = Some(command);
                if menu {
                    ui.close_menu();
                }
                ui.ctx().request_repaint();
            }
        }
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn enable_layouts(&mut self, path: PathBuf) {
        self.windows.layout = Controls {
            path: Some(path),
            pending: Some(Command::Startup),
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
            Command::Debug => {
                Layout {
                    game: Dock::Bottom,
                    active_game: true,
                    log: true,
                    content: Some(true),
                    ..Layout::default()
                }
                .apply(self, ctx);
                "Debug layout. Save Layout to keep it."
            }
            Command::Save => {
                let layout = Layout::capture(self, ctx);
                let path = self.windows.layout.path.as_ref().unwrap();
                if layout.valid()
                    && serde_json::to_vec_pretty(&layout)
                        .is_ok_and(|bytes| xgc_store::write_atomic(path, &bytes).is_ok())
                {
                    "Layout saved on this device"
                } else {
                    "Could not save layout. Check your settings directory and try again."
                }
            }
            Command::Startup | Command::Restore => {
                let path = self.windows.layout.path.as_ref().unwrap();
                let startup = matches!(command, Command::Startup);
                match File::open(path) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        if startup {
                            return;
                        }
                        "No saved layout. Use Save Layout first."
                    }
                    Err(_) => "Could not read layout. Check your settings directory and try again.",
                    Ok(file) => {
                        let mut bytes = Vec::new();
                        let layout = file
                            .take(8193)
                            .read_to_end(&mut bytes)
                            .ok()
                            .filter(|&size| size <= 8192)
                            .and_then(|_| serde_json::from_slice::<Layout>(&bytes).ok())
                            .filter(Layout::valid);
                        if let Some(layout) = layout {
                            layout.apply(self, ctx);
                            if startup {
                                return;
                            }
                            "Saved layout restored"
                        } else {
                            "Invalid layout. Use Save Layout to replace it."
                        }
                    }
                }
            }
        };
        self.status = Some(message.into());
    }
}
