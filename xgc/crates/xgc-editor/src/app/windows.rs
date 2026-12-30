//! 底部和左右两侧各自容纳一组页签。切换页签只改变可见性，草稿与任务归所属窗口。
use super::{scene_manager::SceneManager, theme::*, EditorApp};
pub(super) use docking::SourceReturn;
use docking::{Change, Groups, Zone};
use eframe::egui::{self, Ui};
mod animation;
mod animator;
mod curves;
mod docking;
mod edges;

mod layout;
mod lighting;
mod loading;
mod material_plan;
mod mixer;
mod panels;
mod project;
mod replay;
mod settings;
mod timeline;
pub(super) use project::settings_error;
use settings::Settings;

#[derive(Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) enum Tab {
    Hierarchy,
    Inspector,
    Assets,
    Log,
    Occlusion,
    Stats,
    Profiler,
    Gizmos,
    Animation,
    Animator,
    Lighting,
    Mixer,
    Curves,
    Timeline,
    Loading,
    MaterialPlan,
    ReplayReview,
    PrefabReview,
    Placement,
    Projects,
    Copy,
    SaveScene,
    Resources,
    Dependencies,
    Import,
    Changes,
    #[cfg(windows)]
    Plugins,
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
            Self::Stats => "Stats",
            Self::Profiler => "Profiler",
            Self::Gizmos => "Gizmos",
            Self::Animation => "Animation",
            Self::Animator => "Animator",
            Self::Lighting => "Lighting",
            Self::Mixer => "Audio Mixer",
            Self::Curves => "Particle Curves",
            Self::Timeline => "Timeline",
            Self::Loading => "Scene Loading",
            Self::MaterialPlan => "Material Editor",
            Self::ReplayReview => "Replay Review",
            Self::PrefabReview => "Prefab Review",
            Self::Placement => "Prefab Placement",
            Self::Copy => "Save Project As",
            Self::SaveScene => "Save Scene As",
            Self::Projects => "Project Manager",
            Self::Resources => "Resource Picker",
            Self::Dependencies => "Dependencies",
            Self::Import => "Asset Import",
            Self::Changes => "Scene Changes",
            #[cfg(windows)]
            Self::Plugins => "Native Plugins",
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
    animation: animation::Panel,
    animator: animator::Panel,
    lighting: lighting::Panel,
    mixer: mixer::Panel,
    curves: curves::Panel,
    timeline: timeline::Panel,
    models: loading::View,
    materials: material_plan::Panel,
    replay: replay::Panel,
    pub(super) particle_draft: Option<super::inspector::ParticleDraft>,
    monitor: Option<Box<project::ControllerMonitor>>,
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
    pub(super) plugins: super::native_plugins::Panel,
    pub(super) changes: super::scene_changes::Changes,
    #[cfg(windows)]
    pub(super) export: Option<super::export_game::Export>,
}

impl Windows {
    #[cfg(test)]
    pub(super) fn curve_area(&self) -> egui::Rect {
        self.curves.area.unwrap()
    }

    pub(super) fn reopen_tree(&mut self) {
        self.groups.tree_closed = false;
        self.hide(Zone::Left);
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
            && self.active(Zone::Left).is_none()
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

    pub(super) fn pending_resource(&self) -> Option<(&'static str, &'static str)> {
        self.picker.as_ref().and_then(|picker| picker.draft())
    }

    pub(super) fn animation_draft(&self) -> Option<&'static str> {
        self.animation.draft_label()
    }

    pub(super) fn graph_draft(&self) -> bool {
        self.animator.pending()
    }

    pub(super) fn light_draft(&self) -> bool {
        self.lighting.pending()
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
        if self.materials.pending() {
            return Some((
                Tab::MaterialPlan,
                "Apply or cancel the material review first",
            ));
        }
        if self.particle_draft.is_some() {
            return Some((Tab::Curves, "Apply or cancel the particle draft first"));
        }
        if self.light_draft() {
            return Some((Tab::Lighting, "Apply or cancel lighting changes first"));
        }
        if self.graph_draft() {
            return Some((Tab::Animator, "Apply or cancel the graph draft first"));
        }
        if self.animation_draft().is_some() {
            return Some((Tab::Animation, "Apply or cancel the animation draft first"));
        }
        if let Some((_, hint)) = self.pending_resource() {
            return Some((Tab::Resources, hint));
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

    pub(super) fn poll_replay(&mut self, ctx: &egui::Context) {
        self.replay.poll(ctx);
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
        self.animation = Default::default();
        self.animator = Default::default();
        self.lighting = Default::default();
        self.mixer = Default::default();
        self.curves = Default::default();
        self.timeline = Default::default();
        self.models = Default::default();
        self.materials = Default::default();
        self.replay = Default::default();
        self.monitor = None;
        self.draft = None;
        self.picker = None;
        self.review = None;
        self.reference_return = None;
        self.scenes = None;
        #[cfg(windows)]
        {
            self.export = None;
            self.plugins = Default::default();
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
            Tab::Animation => self.animation = Default::default(),
            Tab::Animator => self.animator = Default::default(),
            Tab::Lighting => self.lighting = Default::default(),
            Tab::Mixer => self.mixer = Default::default(),
            Tab::Curves => self.curves = Default::default(),
            Tab::Timeline => self.timeline = Default::default(),
            Tab::Project => {
                self.draft = None;
                self.monitor = None;
            }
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

    // 退出或换工程时先回到未提交的目录，不能把场景保存误当成保存工程设置。
    pub(super) fn can_leave_project(&mut self) -> bool {
        if !self.name_ready() {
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
            // 600 点高时两列长菜单会被推到顶边，挡住用于再次收起它的 Window。
            let short = ui.ctx().screen_rect().height() < 680.;
            let columns = if short { 3 } else { 2 };
            let width = if short { 136. } else { 186. };
            let pair_width = if short { 207. } else { 186. };
            ui.set_min_width(if short { 420. } else { 386. });
            ui.spacing_mut().item_spacing.y = 2.;
            let entry = |ui: &mut Ui, text: &str, enabled, selected, size| {
                ui.add_enabled(
                    enabled,
                    egui::Button::new(text)
                        .min_size(egui::vec2(size, 22.))
                        .frame(false)
                        .selected(selected),
                )
            };
            ui.horizontal(|ui| {
                if entry(ui, "Scene", true, false, pair_width).clicked() {
                    self.windows.restore();
                    self.game.show_scene();
                    self.immersive = false;
                    ui.close_menu();
                }
                if entry(ui, "Game", true, false, pair_width).clicked() {
                    self.windows.restore();
                    self.game.open();
                    self.immersive = false;
                    self.hud = None;
                    ui.close_menu();
                }
            });
            ui.horizontal(|ui| {
                if entry(
                    ui,
                    "Content Browser",
                    self.state.project_root().is_some(),
                    false,
                    pair_width,
                )
                .clicked()
                {
                    self.show_content(ui.ctx());
                    ui.close_menu();
                }
                if entry(ui, "Play Log", true, false, pair_width).clicked() {
                    self.show_log();
                    ui.close_menu();
                }
            });
            ui.separator();
            for row in [
                (Tab::Stats, "Inspect Scene and Game render counters"),
                (Tab::Profiler, "Inspect captured viewport frames"),
                (Tab::Occlusion, "Inspect frustum culling in a rendered view"),
                (
                    Tab::Gizmos,
                    "Control Scene icons, guides and selection feedback",
                ),
                (
                    Tab::Animation,
                    "Inspect model clips, keyframes and curves   Ctrl+6",
                ),
                (
                    Tab::Animator,
                    "Edit animation graphs and inspect live transitions",
                ),
                (Tab::Mixer, "Monitor Play audio buses and solo channels"),
                (Tab::Curves, "Edit radius and color over particle lifetime"),
                (
                    Tab::Timeline,
                    "Author and preview camera cuts, particle bursts and events",
                ),
                (
                    Tab::Loading,
                    "Prepare and activate scenes in the Play world",
                ),
                (
                    Tab::MaterialPlan,
                    "Review selected material changes and copy an MCP edit plan",
                ),
                (
                    Tab::ReplayReview,
                    "Compare local player runs and export a reproduction",
                ),
            ]
            .chunks(columns)
            {
                ui.horizontal(|ui| {
                    for &(tab, hint) in row {
                        if entry(ui, tab.title(), true, self.windows.visible(tab), width)
                            .on_hover_text(hint)
                            .clicked()
                        {
                            self.open_tab(tab);
                            ui.close_menu();
                        }
                    }
                });
            }
            ui.separator();
            // 在 720p 也给首项 Scene 和底部的面板操作留出完整点击区域。
            for row in [
                Tab::Resources,
                Tab::Dependencies,
                Tab::Import,
                #[cfg(windows)]
                Tab::Plugins,
                Tab::PrefabReview,
                Tab::Placement,
                Tab::Changes,
                Tab::Scenes,
                Tab::Projects,
                if self.state.project_root().is_some() {
                    Tab::Copy
                } else {
                    Tab::SaveScene
                },
                Tab::Preferences,
                Tab::Project,
                #[cfg(windows)]
                Tab::Build,
                Tab::Lighting,
            ]
            .chunks(columns)
            {
                ui.horizontal(|ui| {
                    for &tab in row {
                        let enabled = matches!(
                            tab,
                            Tab::Preferences
                                | Tab::Lighting
                                | Tab::PrefabReview
                                | Tab::Placement
                                | Tab::Projects
                                | Tab::SaveScene
                                | Tab::Changes
                        ) || self.state.current_scene().is_some()
                            || (matches!(tab, Tab::Resources | Tab::Dependencies | Tab::Import)
                                && self.state.project_root().is_some());
                        if entry(
                            ui,
                            tab.title(),
                            enabled,
                            self.windows.visible(tab) && !self.immersive,
                            width,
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
                });
            }
            ui.separator();
            self.windows.layout.buttons(ui, true);
            ui.separator();
            self.arrange_menu(ui);
        });
    }

    pub(super) fn request_tab(&mut self, tab: Tab) {
        match tab {
            #[cfg(windows)]
            Tab::Plugins => {
                self.windows.plugins.reopen();
                self.open_tab(tab);
            }
            Tab::Changes => {
                self.windows.changes.refresh_on_open();
                self.open_tab(tab);
            }
            Tab::Copy => self.request_project_copy(),
            Tab::SaveScene => self.request_first_save(),
            Tab::Projects => self.request_projects(),
            Tab::Scenes => self.request_scene_manager(),
            #[cfg(windows)]
            Tab::Build => self.request_export(),
            _ => self.open_tab(tab),
        }
    }

    pub(super) fn work_windows(&mut self, ctx: &egui::Context) -> (bool, bool) {
        let left = self.windows.active(Zone::Left);
        let bottom = self.windows.active(Zone::Bottom);
        let right = self.windows.active(Zone::Right);
        let frame = egui::Frame::none()
            .fill(PANEL)
            .inner_margin(egui::Margin::symmetric(8., 5.));
        if let Some(tab) = bottom {
            let h = ctx.available_rect().height();
            let range = 212.0..=(h * 0.62).max(216.);
            let name = "work-bottom";
            layout::constrained_panel(ctx, name, 1, range, |limit| {
                egui::TopBottomPanel::bottom(name)
                    .frame(frame)
                    .resizable(true)
                    .height_range(limit)
                    .default_height(
                        if matches!(
                            tab,
                            Tab::Resources
                                | Tab::Dependencies
                                | Tab::Import
                                | Tab::Changes
                                | Tab::Lighting
                                | Tab::PrefabReview
                                | Tab::Mixer
                                | Tab::Curves
                                | Tab::Timeline
                                | Tab::Loading
                                | Tab::MaterialPlan
                                | Tab::ReplayReview
                                | Tab::Projects
                                | Tab::Copy
                        ) {
                            (h * 0.58).clamp(250., 410.)
                        } else {
                            (h * 0.45).clamp(250., 360.)
                        },
                    )
                    .show(ctx, |ui| self.work_body(ui, tab, Zone::Bottom, false));
            });
        }
        // 先确定本帧显示的页签，再调整边栏。双侧同时打开时给中央区保留操作空间。
        let width = ctx.screen_rect().width();
        let range = if left.is_some() && right.is_some() {
            450.0..=((width - 340.) * 0.5).max(450.)
        } else {
            478.0..=(width * 0.5).max(500.)
        };
        for (tab, zone, name) in [
            (right, Zone::Right, "work-right"),
            (left, Zone::Left, "work-left"),
        ] {
            if let Some(tab) = tab {
                let panel = if zone == Zone::Left {
                    egui::SidePanel::left(name)
                } else {
                    egui::SidePanel::right(name)
                };
                layout::constrained_panel(ctx, name, 0, range.clone(), |limit| {
                    panel
                        .frame(frame)
                        .resizable(true)
                        .default_width(520.)
                        .width_range(limit)
                        .show(ctx, |ui| self.work_body(ui, tab, zone, false));
                });
            }
        }
        (left.is_some(), right.is_some())
    }
}
