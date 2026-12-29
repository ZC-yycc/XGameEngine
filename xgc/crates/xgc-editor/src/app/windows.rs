//! 工作窗口共用一个可调停靠区。切换页签只改变可见性，草稿与任务归所属窗口。
use super::{scene_manager::SceneManager, theme::*, EditorApp};
use eframe::egui::{self, Align, Layout, Ui};

mod layout;
mod project;
mod settings;
pub(super) use project::settings_error;
use settings::Settings;

#[derive(Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) enum Tab {
    Preferences,
    Project,
    Scenes,
    #[cfg(windows)]
    Build,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Preferences => "Editor Preferences",
            Self::Project => "Project Settings",
            Self::Scenes => "Scene List",
            #[cfg(windows)]
            Self::Build => "Build Profiles",
        }
    }
}

#[derive(Default)]
pub(super) struct Windows {
    layout: layout::Controls,
    tabs: Vec<Tab>,
    active: Option<Tab>,
    right: bool,
    preferences: Settings,
    project: Settings,
    draft: Option<project::Draft>,
    pub(super) scenes: Option<SceneManager>,
    #[cfg(windows)]
    pub(super) export: Option<super::export_game::Export>,
}

impl Windows {
    pub(super) fn exporting(&self) -> bool {
        #[cfg(windows)]
        if self.export.as_ref().is_some_and(|p| p.running()) {
            return true;
        }
        false
    }

    pub(super) fn pending_order(&self) -> bool {
        self.scenes.as_ref().is_some_and(SceneManager::dirty)
    }

    pub(super) fn pending_settings(&self) -> bool {
        self.draft.as_ref().is_some_and(project::Draft::dirty)
    }

    #[cfg(windows)]
    pub(super) fn pending_build(&self) -> bool {
        self.export
            .as_ref()
            .is_some_and(super::export_game::Export::dirty)
    }

    pub(super) fn pending_change(&self) -> Option<(Tab, &'static str)> {
        #[cfg(windows)]
        if self.pending_build() {
            return Some((Tab::Build, "Save or cancel Build Profile changes first"));
        }
        if self.pending_order() {
            Some((Tab::Scenes, "Save or cancel Scene List changes first"))
        } else if self.pending_settings() {
            Some((
                Tab::Project,
                "Save or cancel Project Settings changes first",
            ))
        } else {
            None
        }
    }

    pub(super) fn at_bottom(&self) -> bool {
        self.active.is_some() && !self.right
    }

    pub(super) fn hide_bottom(&mut self) {
        if self.at_bottom() {
            self.active = None;
        }
    }

    pub(super) fn reset_project(&mut self) {
        self.tabs.retain(|&t| t == Tab::Preferences);
        self.active = self.active.and_then(|_| self.tabs.last().copied());
        self.project = Settings::default();
        self.draft = None;
        self.scenes = None;
        #[cfg(windows)]
        {
            self.export = None;
        }
    }

    pub(super) fn close(&mut self, tab: Tab) {
        self.tabs.retain(|&t| t != tab);
        self.active = self.tabs.last().copied();
        match tab {
            Tab::Project => self.draft = None,
            Tab::Scenes => self.scenes = None,
            #[cfg(windows)]
            Tab::Build => self.export = None,
            _ => {}
        }
    }
}

impl EditorApp<'_> {
    pub(super) fn open_tab(&mut self, tab: Tab) {
        self.immersive = false;
        if !self.windows.tabs.contains(&tab) {
            self.windows.tabs.push(tab);
        }
        self.windows.active = Some(tab);
    }

    // 退出或换工程时先回到未提交的目录，不能把场景保存误当成保存工程设置。
    pub(super) fn can_leave_project(&mut self) -> bool {
        if self.windows.exporting() {
            #[cfg(windows)]
            self.open_tab(Tab::Build);
            self.status = Some("Wait for the export to finish".into());
        } else if let Some((tab, hint)) = self.windows.pending_change() {
            self.open_tab(tab);
            self.status = Some(hint.into());
        } else {
            return true;
        }
        false
    }

    pub(super) fn window_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Window", |ui| {
            ui.set_min_width(168.);
            if ui.button("Scene").clicked() {
                self.game.show_scene();
                self.immersive = false;
                ui.close_menu();
            }
            if ui.button("Game").clicked() {
                self.game.open();
                self.immersive = false;
                self.hud = None;
                ui.close_menu();
            }
            ui.separator();
            if ui
                .add_enabled(
                    self.state.project_root().is_some(),
                    egui::Button::new("Content Browser").frame(false),
                )
                .clicked()
            {
                self.show_content(ui.ctx());
                ui.close_menu();
            }
            if ui.button("Play Log").clicked() {
                self.diagnostics.open = true;
                self.immersive = false;
                self.windows.hide_bottom();
                ui.close_menu();
            }
            ui.separator();
            for tab in [
                Tab::Preferences,
                Tab::Project,
                Tab::Scenes,
                #[cfg(windows)]
                Tab::Build,
            ] {
                let enabled = tab == Tab::Preferences || self.state.current_scene().is_some();
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(tab.title())
                            .frame(false)
                            .selected(self.windows.active == Some(tab) && !self.immersive),
                    )
                    .on_disabled_hover_text("Open a project first")
                    .clicked()
                {
                    self.request_tab(tab);
                    ui.close_menu();
                }
            }
            ui.separator();
            self.windows.layout.buttons(ui, true);
        });
    }

    fn request_tab(&mut self, tab: Tab) {
        match tab {
            Tab::Scenes => self.request_scene_manager(),
            #[cfg(windows)]
            Tab::Build => self.request_export(),
            _ => self.open_tab(tab),
        }
    }

    pub(super) fn work_windows(&mut self, ctx: &egui::Context) -> bool {
        let Some(tab) = self.windows.active else {
            return false;
        };
        let frame = egui::Frame::none()
            .fill(PANEL)
            .inner_margin(egui::Margin::symmetric(9., 6.));
        let size = ctx.available_rect().size();
        if self.windows.right && size.x >= 1000. {
            egui::SidePanel::right("work-right")
                .frame(frame)
                .resizable(true)
                .width_range(478.0..=(size.x * 0.5).max(500.))
                .default_width(520.)
                .show(ctx, |ui| self.work_body(ui, tab, true));
            true
        } else {
            self.windows.right = false;
            egui::TopBottomPanel::bottom("work-bottom")
                .frame(frame)
                .resizable(true)
                .height_range(212.0..=(size.y * 0.62).max(216.))
                .default_height((size.y * 0.45).clamp(250., 360.))
                .show(ctx, |ui| self.work_body(ui, tab, false));
            false
        }
    }

    fn work_body(&mut self, ui: &mut Ui, tab: Tab, right: bool) {
        ui.set_min_size(ui.available_size());
        let mut close = false;
        let mut hide = false;
        let can_dock = ui.ctx().screen_rect().width() >= 1000.;
        let can_close = match tab {
            Tab::Project => !self.windows.pending_settings(),
            Tab::Scenes => !self.windows.pending_order(),
            #[cfg(windows)]
            Tab::Build => !self.windows.exporting() && !self.windows.pending_build(),
            _ => true,
        };
        let running = self.windows.exporting();
        let mut commands = |ui: &mut Ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = ui
                    .add_enabled(can_close, egui::Button::new("Close"))
                    .on_disabled_hover_text(if running {
                        "Export in progress"
                    } else {
                        "Save or cancel changes first"
                    })
                    .clicked();
                if can_dock
                    && ui
                        .button(if right { "Dock Bottom" } else { "Dock Right" })
                        .clicked()
                {
                    self.windows.right = !right;
                }
                hide = ui
                    .button(if right { "Show Inspector" } else { "Hide" })
                    .clicked();
            });
        };
        let narrow = ui.available_width() < 740.;
        ui.horizontal_wrapped(|ui| {
            for &item in &self.windows.tabs {
                if ui.selectable_label(tab == item, item.title()).clicked() {
                    self.windows.active = Some(item);
                }
            }
            if !narrow {
                commands(ui);
            }
        });
        if narrow {
            ui.horizontal(|ui| {
                commands(ui);
            });
        }
        ui.separator();
        if close {
            self.windows.close(tab);
        } else if hide {
            self.windows.active = None;
        } else {
            ui.push_id(tab, |ui| match tab {
                Tab::Preferences => self.preferences(ui),
                Tab::Project => self.project_settings(ui),
                Tab::Scenes => self.show_scene_manager(ui),
                #[cfg(windows)]
                Tab::Build => self.show_export(ui),
            });
        }
    }
}
