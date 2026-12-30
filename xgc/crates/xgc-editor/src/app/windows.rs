//! 底部与右侧各自容纳一组页签。切换页签只改变可见性，草稿与任务归所属窗口。
use super::{scene_manager::SceneManager, theme::*, EditorApp};
pub(super) use docking::SourceReturn;
use docking::{Change, Groups, Zone};
use eframe::egui::{self, Ui};
mod docking;

mod layout;
mod panels;
mod project;
mod settings;
pub(super) use project::settings_error;
use settings::Settings;

#[derive(Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) enum Tab {
    Hierarchy,
    Inspector,
    Assets,
    Log,
    Occlusion,
    Gizmos,
    GameSettings,
    PrefabReview,
    Placement,
    Projects,
    Copy,
    SaveScene,
    Resources,
    Preferences,
    Project,
    Scenes,
    #[cfg(windows)]
    Build,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Hierarchy => "Hierarchy",
            Self::Inspector => "Inspector",
            Self::Assets => "Content Browser",
            Self::Log => "Play Log",
            Self::Occlusion => "Occlusion",
            Self::Gizmos => "Gizmos",
            Self::GameSettings => "Game Settings",
            Self::PrefabReview => "Prefab Review",
            Self::Placement => "Prefab Placement",
            Self::Copy => "Save Project As",
            Self::SaveScene => "Save Scene As",
            Self::Projects => "Project Manager",
            Self::Resources => "Resource Picker",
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
    groups: Groups,
    compact: bool,
    zoom: Option<Tab>,
    change: Option<Change>,
    preferences: Settings,
    project: Settings,
    draft: Option<project::Draft>,
    pub(super) picker: Option<Box<super::resource_picker::Picker>>,
    pub(super) review: Option<Box<super::apply_review::Review>>,
    pub(super) gallery: super::project_manager::Gallery,
    pub(super) copy: Option<Box<super::project_copy::CopyPanel>>,
    pub(super) file: Option<Box<super::scene_prompt::file::FileDraft>>,
    pub(super) manager: Option<Box<super::project_manager::ProjectManager>>,
    pub(super) reference_return: Option<super::resource_picker::Return>,
    pub(super) scenes: Option<SceneManager>,
    #[cfg(windows)]
    pub(super) export: Option<super::export_game::Export>,
}

impl Windows {
    pub(super) fn reopen_tree(&mut self) {
        self.groups.tree_closed = false;
    }

    pub(super) fn dock_placement(&mut self, right: bool) {
        self.restore();
        self.groups.dock(
            Tab::Placement,
            if right { Zone::Right } else { Zone::Bottom },
        );
    }

    pub(super) fn columns(&self, width: f32) -> bool {
        self.layout.columns
            && width >= 1740.
            && self.active(Zone::Bottom).is_none()
            && self.active(Zone::Right).is_none()
    }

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

    pub(super) fn pending_model(&self) -> bool {
        self.picker.as_ref().is_some_and(|picker| picker.named())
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
        if self.pending_model() {
            return Some((Tab::Resources, "Create or cancel the model draft first"));
        }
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
        self.active(Zone::Bottom).is_some() || self.maximized()
    }

    pub(super) fn hide_bottom(&mut self) {
        self.restore();
        if self.active(Zone::Bottom).is_some() {
            self.hide(Zone::Bottom);
        }
    }

    pub(super) fn reset_project(&mut self) {
        self.close(Tab::Projects);
        self.close(Tab::Copy);
        self.copy = None;
        self.close(Tab::SaveScene);
        self.file = None;
        self.manager = None;
        self.groups.standalone();
        self.zoom = None;
        self.change = None;
        self.project = Settings::default();
        self.draft = None;
        self.picker = None;
        self.review = None;
        self.reference_return = None;
        self.scenes = None;
        #[cfg(windows)]
        {
            self.export = None;
        }
    }

    pub(super) fn close(&mut self, tab: Tab) {
        self.groups.remove(tab);
        if self.zoom == Some(tab) {
            self.zoom = None;
        }
        match tab {
            Tab::SaveScene => {
                if let Some(panel) = &mut self.file {
                    panel.cancel_leave();
                }
            }
            Tab::Project => self.draft = None,
            Tab::Resources => self.picker = None,
            Tab::PrefabReview => self.review = None,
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
        self.windows.restore();
        self.windows.groups.select(tab);
    }

    pub(super) fn open_game_settings(&mut self) {
        let Some(play) = &mut self.state.play else {
            return;
        };
        play.settings.open(&mut play.runner);
        if self.windows.groups.owner(Tab::GameSettings).is_none() {
            self.windows.groups.dock(Tab::GameSettings, Zone::Right);
        }
        self.open_tab(Tab::GameSettings);
    }

    pub(super) fn preview_ready(&mut self) -> bool {
        if self
            .state
            .play
            .as_ref()
            .is_some_and(|p| p.settings.pending(&p.runner))
        {
            self.open_game_settings();
            self.status = Some("Apply or cancel your Game Settings changes first".into());
            return false;
        }
        true
    }

    fn game_settings(&mut self, ui: &mut Ui) {
        let Some(play) = &mut self.state.play else {
            return;
        };
        let saved = play
            .settings
            .show_preview(ui, &mut play.runner, &mut play.input);
        if !play.settings.is_open() {
            self.windows.close(Tab::GameSettings);
            if saved {
                self.play_audio.clear();
                self.status = Some("Saved Play preview settings".into());
            } else {
                self.status = Some("Canceled Game Settings changes".into());
            }
        }
    }

    // 退出或换工程时先回到未提交的目录，不能把场景保存误当成保存工程设置。
    pub(super) fn can_leave_project(&mut self) -> bool {
        if !self.name_ready() || !self.preview_ready() {
            return false;
        }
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
            ui.set_min_width(386.);
            if ui.button("Scene").clicked() {
                self.windows.restore();
                self.game.show_scene();
                self.immersive = false;
                ui.close_menu();
            }
            if ui.button("Game").clicked() {
                self.windows.restore();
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
                self.show_log();
                ui.close_menu();
            }
            ui.horizontal(|ui| {
                if self.state.is_playing() && ui.button(Tab::GameSettings.title()).clicked() {
                    self.open_game_settings();
                    ui.close_menu();
                }
                for (tab, hint) in [
                    (Tab::Occlusion, "Inspect frustum culling in a rendered view"),
                    (
                        Tab::Gizmos,
                        "Control Scene icons, guides and selection feedback",
                    ),
                ] {
                    if ui
                        .add_sized(
                            [114., 22.],
                            egui::Button::new(tab.title())
                                .frame(false)
                                .selected(self.windows.visible(tab)),
                        )
                        .on_hover_text(hint)
                        .clicked()
                    {
                        self.open_tab(tab);
                        ui.close_menu();
                    }
                }
            });
            ui.separator();
            for tab in [
                Tab::Resources,
                Tab::PrefabReview,
                Tab::Placement,
                Tab::Projects,
                if self.state.project_root().is_some() {
                    Tab::Copy
                } else {
                    Tab::SaveScene
                },
                Tab::Preferences,
                Tab::Project,
                Tab::Scenes,
                #[cfg(windows)]
                Tab::Build,
            ] {
                let enabled = matches!(
                    tab,
                    Tab::Preferences
                        | Tab::PrefabReview
                        | Tab::Placement
                        | Tab::Projects
                        | Tab::SaveScene
                ) || self.state.current_scene().is_some()
                    || (tab == Tab::Resources && self.state.project_root().is_some());
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(tab.title())
                            .frame(false)
                            .selected(self.windows.visible(tab) && !self.immersive),
                    )
                    .on_disabled_hover_text("Open a project first")
                    .clicked()
                {
                    if tab == Tab::Placement {
                        self.open_precise(None);
                    } else {
                        self.request_tab(tab);
                    }
                    ui.close_menu();
                }
            }
            ui.separator();
            self.windows.layout.buttons(ui, true);
            ui.separator();
            self.arrange_menu(ui);
        });
    }

    fn request_tab(&mut self, tab: Tab) {
        match tab {
            Tab::Copy => self.request_project_copy(),
            Tab::SaveScene => self.request_first_save(),
            Tab::Projects => self.request_projects(),
            Tab::Scenes => self.request_scene_manager(),
            #[cfg(windows)]
            Tab::Build => self.request_export(),
            _ => self.open_tab(tab),
        }
    }

    pub(super) fn work_windows(&mut self, ctx: &egui::Context) -> bool {
        let bottom = self.windows.active(Zone::Bottom);
        let right = self.windows.active(Zone::Right);
        let frame = egui::Frame::none()
            .fill(PANEL)
            .inner_margin(egui::Margin::symmetric(8., 5.));
        if let Some(tab) = bottom {
            let h = ctx.available_rect().height();
            egui::TopBottomPanel::bottom("work-bottom")
                .frame(frame)
                .resizable(true)
                .height_range(212.0..=(h * 0.62).max(216.))
                .default_height(
                    if matches!(
                        tab,
                        Tab::Resources | Tab::PrefabReview | Tab::Projects | Tab::Copy
                    ) {
                        (h * 0.58).clamp(250., 410.)
                    } else {
                        (h * 0.45).clamp(250., 360.)
                    },
                )
                .show(ctx, |ui| self.work_body(ui, tab, Zone::Bottom, false));
        }
        if let Some(tab) = right {
            let width = ctx.screen_rect().width();
            egui::SidePanel::right("work-right")
                .frame(frame)
                .resizable(true)
                .width_range(478.0..=(width * 0.5).max(500.))
                .default_width(520.)
                .show(ctx, |ui| self.work_body(ui, tab, Zone::Right, false));
        }
        right.is_some()
    }
}
