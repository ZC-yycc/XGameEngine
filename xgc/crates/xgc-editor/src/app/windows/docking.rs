//! 左、右、底部三个可独立显示的工具区。窗口数据始终只在原模型中，移动和窄屏折叠只改变页签排列。
use super::{super::theme::*, EditorApp, Tab, Windows};
use eframe::egui::{self, Ui};
use serde::{Deserialize, Serialize};
mod strip;

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Zone {
    #[default]
    Bottom,
    Right,
    Left,
}

impl Zone {
    const ALL: [Self; 3] = [Self::Bottom, Self::Right, Self::Left];

    fn button(self) -> &'static str {
        match self {
            Self::Bottom => "Dock Bottom",
            Self::Right => "Dock Right",
            Self::Left => "Dock Left",
        }
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    tabs: Vec<Tab>,
    active: Option<Tab>,
}

impl Group {
    fn remove(&mut self, tab: Tab) {
        if let Some(i) = self.tabs.iter().position(|&t| t == tab) {
            self.tabs.remove(i);
            if self.active == Some(tab) {
                self.active = self.tabs.get(i).or_else(|| self.tabs.last()).copied();
            }
        }
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Groups {
    pub(super) tree_closed: bool,
    pub(super) inspector_closed: bool,
    bottom: Group,
    right: Group,
    #[serde(default)]
    left: Group,
    focus: Zone,
}

impl Groups {
    fn zone(&self, zone: Zone) -> &Group {
        match zone {
            Zone::Bottom => &self.bottom,
            Zone::Right => &self.right,
            Zone::Left => &self.left,
        }
    }

    fn zone_mut(&mut self, zone: Zone) -> &mut Group {
        match zone {
            Zone::Bottom => &mut self.bottom,
            Zone::Right => &mut self.right,
            Zone::Left => &mut self.left,
        }
    }

    pub(super) fn tabs(&self) -> impl Iterator<Item = Tab> + '_ {
        Zone::ALL
            .into_iter()
            .flat_map(|z| self.zone(z).tabs.iter().copied())
    }

    pub(super) fn valid(&self) -> bool {
        !(self.tree_closed && self.owner(Tab::Hierarchy).is_some()
            || self.inspector_closed && self.owner(Tab::Inspector).is_some())
            && [&self.bottom, &self.right, &self.left]
                .into_iter()
                .all(|group| group.active.is_none_or(|tab| group.tabs.contains(&tab)))
            && self
                .tabs()
                .enumerate()
                .all(|(i, t)| !self.tabs().take(i).any(|u| u == t))
    }

    pub(super) fn standalone(&mut self) {
        for group in [&mut self.bottom, &mut self.right, &mut self.left] {
            group.tabs.retain(|t| {
                matches!(
                    t,
                    Tab::Preferences
                        | Tab::Hierarchy
                        | Tab::Inspector
                        | Tab::Log
                        | Tab::Occlusion
                        | Tab::Gizmos
                        | Tab::Animation
                        | Tab::Animator
                        | Tab::Lighting
                        | Tab::Mixer
                        | Tab::Curves
                        | Tab::Timeline
                        | Tab::Loading
                        | Tab::MaterialPlan
                        | Tab::ReplayReview
                        | Tab::Stats
                        | Tab::Profiler
                        | Tab::PrefabReview
                        | Tab::Placement
                        | Tab::Projects
                        | Tab::Changes
                        | Tab::SaveScene
                )
            });
            group.active = group.active.and_then(|tab| {
                if group.tabs.contains(&tab) {
                    Some(tab)
                } else {
                    group.tabs.first().copied()
                }
            });
        }
    }

    pub(super) fn owner(&self, tab: Tab) -> Option<Zone> {
        Zone::ALL
            .into_iter()
            .find(|&z| self.zone(z).tabs.contains(&tab))
    }

    pub(super) fn select(&mut self, tab: Tab) {
        self.focus = self.owner(tab).unwrap_or(self.focus);
        let group = self.zone_mut(self.focus);
        if !group.tabs.contains(&tab) {
            group.tabs.push(tab);
        }
        group.active = Some(tab);
    }

    pub(super) fn dock(&mut self, tab: Tab, zone: Zone) {
        if self.owner(tab) != Some(zone) {
            self.remove(tab);
        }
        self.focus = zone;
        self.select(tab);
    }

    pub(super) fn remove(&mut self, tab: Tab) {
        if let Some(zone) = self.owner(tab) {
            self.zone_mut(zone).remove(tab);
            self.refocus();
        }
    }

    fn refocus(&mut self) {
        if self.zone(self.focus).active.is_none() {
            self.focus = Zone::ALL
                .into_iter()
                .find(|&zone| self.zone(zone).active.is_some())
                .unwrap_or(Zone::Bottom);
        }
    }

    pub(super) fn both_sides(&self) -> bool {
        self.left.active.is_some() && self.right.active.is_some()
    }

    pub(super) fn place(&mut self, tab: Tab, target: Zone, anchor: Option<(Tab, bool)>) {
        if (self.owner(tab).is_none() && !tab.resident())
            || anchor.is_some_and(|(other, _)| other == tab)
        {
            return;
        }
        self.remove(tab);
        let group = self.zone_mut(target);
        let index = anchor
            .and_then(|(other, after)| {
                group
                    .tabs
                    .iter()
                    .position(|&t| t == other)
                    .map(|i| i + usize::from(after))
            })
            .unwrap_or(group.tabs.len());
        group.tabs.insert(index, tab);
        self.select(tab);
    }
}

pub(super) enum Change {
    Place(Tab, Zone, Option<(Tab, bool)>),
    Zoom(Option<Tab>),
    Home(Tab),
    View(crate::app::game::Dock, bool),
}

// 定位时记录实际让位的组。窄屏共用底栏，回来时可能已被拉宽，不能用新宽度猜原位置。
pub(in crate::app) struct SourceReturn {
    owner: Option<Zone>,
    displaced: Vec<(Zone, Option<Tab>)>,
    zoom: Option<Tab>,
    focus: Zone,
}

impl Windows {
    pub(in crate::app) fn source_return(&self) -> SourceReturn {
        let owner = self.groups.owner(Tab::Assets);
        let displaced = Zone::ALL
            .into_iter()
            .filter(|&zone| owner.map_or(self.compact || zone == Zone::Bottom, |z| z == zone))
            .map(|zone| (zone, self.groups.zone(zone).active))
            .collect();
        SourceReturn {
            owner,
            displaced,
            zoom: self.zoom,
            focus: self.groups.focus,
        }
    }

    pub(in crate::app) fn return_from_source(&mut self, spot: SourceReturn) {
        let owner = self.groups.owner(Tab::Assets);
        if owner != spot.owner || self.zoom.is_some_and(|t| t != Tab::Assets) {
            return;
        }
        for (zone, active) in spot.displaced {
            let group = self.groups.zone_mut(zone);
            // 用户在定位期间开启了别的页签，或已经关闭原页签，尊重这些调整。
            if group.active != owner.map(|_| Tab::Assets)
                || active.is_some_and(|tab| !group.tabs.contains(&tab))
            {
                continue;
            }
            group.active = active;
            if zone == spot.focus {
                self.groups.focus = zone;
            }
        }
        self.groups.refocus();
        self.zoom = spot.zoom.filter(|&t| {
            self.docked(t)
                || matches!(t, Tab::Hierarchy | Tab::Inspector | Tab::Log | Tab::Assets)
                    && self.home(t)
        });
    }

    pub(super) fn active(&self, zone: Zone) -> Option<Tab> {
        if self.compact {
            let focus = self.groups.focus;
            if zone != Zone::Bottom {
                return None;
            }
            self.groups.zone(focus).active.or_else(|| {
                Zone::ALL
                    .into_iter()
                    .find_map(|z| self.groups.zone(z).active)
            })
        } else {
            self.groups.zone(zone).active
        }
    }

    pub(in crate::app) fn visible(&self, tab: Tab) -> bool {
        self.zoom.map_or_else(
            || Zone::ALL.into_iter().any(|z| self.active(z) == Some(tab)),
            |t| t == tab,
        )
    }

    pub(super) fn hide(&mut self, zone: Zone) {
        self.zoom = None;
        if self.compact && zone == Zone::Bottom {
            for z in Zone::ALL {
                self.groups.zone_mut(z).active = None;
            }
        } else {
            self.groups.zone_mut(zone).active = None;
        }
        self.groups.refocus();
    }

    pub(in crate::app) fn restore(&mut self) -> bool {
        self.zoom.take().is_some()
    }

    pub(in crate::app) fn maximized(&self) -> bool {
        self.zoom.is_some()
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn maximized_tool(&mut self, ui: &mut Ui) {
        if let Some(tab) = self.windows.zoom {
            let zone = self.windows.groups.owner(tab).unwrap_or(Zone::Bottom);
            egui::Frame::none()
                .fill(PANEL)
                .inner_margin(egui::Margin::symmetric(8., 5.))
                .show(ui, |ui| self.work_body(ui, tab, zone, true));
        }
    }

    pub(in crate::app) fn work_windows(&mut self, ctx: &egui::Context) -> (bool, bool) {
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
            let release = self.resize_release(egui::Id::new(name));
            super::layout::constrained_panel(ctx, name, 1, range, release, |limit| {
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
                let release = self.resize_release(egui::Id::new(name));
                super::layout::constrained_panel(ctx, name, 0, range.clone(), release, |limit| {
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

    pub(super) fn work_body(&mut self, ui: &mut Ui, tab: Tab, zone: Zone, zoomed: bool) {
        ui.set_min_size(ui.available_size());
        let mut close = false;
        let mut hide = false;
        let mut dock = None;
        let mut zoom = false;
        let can_dock = !self.windows.compact && !zoomed;
        let running = self.windows.exporting();
        // 这两页的草稿由编辑器持有，关闭显示后仍可通过底栏找回。
        let can_close =
            matches!(tab, Tab::Curves | Tab::MaterialPlan) || !self.windows.has_draft(tab);
        #[cfg(windows)]
        let can_close = can_close && (tab != Tab::Build || !running);
        let hide_label = match zone {
            Zone::Right if self.windows.home(Tab::Inspector) => "Show Inspector",
            Zone::Left if self.windows.home(Tab::Hierarchy) => "Show Hierarchy",
            _ => "Hide",
        };
        let mut commands = |ui: &mut Ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui
                    .add_enabled(can_close, egui::Button::new("Close"))
                    .on_disabled_hover_text(if running {
                        "Export in progress"
                    } else {
                        "Save or cancel changes first"
                    })
                    .clicked();
                if can_dock {
                    for dest in Zone::ALL {
                        if dest != zone && ui.button(dest.button()).clicked() {
                            dock = Some(dest);
                        }
                    }
                }
                zoom = ui
                    .button(if zoomed { "Restore" } else { "Maximize" })
                    .on_hover_text("Shift+Space over the window")
                    .clicked();
                if !zoomed {
                    hide = ui.button(hide_label).clicked();
                }
            });
        };
        let narrow = ui.available_width() < 1120.;
        let step = if !zoomed
            && !self.game.focused
            && ui.rect_contains_pointer(ui.max_rect())
            && !ui.ctx().wants_keyboard_input()
            && !crate::app::toolbar::menu_open(ui.ctx())
            && !crate::app::toolbar::dragging(ui.ctx())
        {
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::CTRL, egui::Key::PageDown) {
                    Some(true)
                } else if i.consume_key(egui::Modifiers::CTRL, egui::Key::PageUp) {
                    Some(false)
                } else {
                    None
                }
            })
        } else {
            None
        };
        ui.horizontal(|ui| {
            if zoomed {
                zoom_label(ui, tab, &mut self.windows.change);
            } else {
                let width = ui.available_width() - if narrow { 0. } else { 350. };
                self.windows.tab_strip(ui, zone, tab, width, step);
            }
            if !narrow {
                commands(ui);
            }
        });
        if narrow {
            ui.horizontal(|ui| commands(ui));
        }
        ui.separator();
        if close {
            self.close_work_tab(tab);
            return;
        }
        if hide {
            self.windows.hide(zone);
            return;
        }
        let shortcut = zoom_shortcut(ui);
        if let Some(dest) = dock {
            self.windows.change = Some(Change::Place(tab, dest, None));
        } else if zoom || shortcut {
            self.windows.change = Some(Change::Zoom((!zoomed).then_some(tab)));
        }
        if self.windows.change.is_some() {
            ui.ctx().request_repaint();
        }
        ui.push_id(tab, |ui| match tab {
            Tab::Hierarchy | Tab::Inspector | Tab::Assets | Tab::Log => {
                self.resident_panel(ui, tab)
            }
            Tab::Preferences => self.preferences(ui),
            Tab::Occlusion => self.visibility_panel(ui),
            Tab::Gizmos => self.gizmos_panel(ui),
            Tab::Animation => {
                let recording = self.windows.animation.recording();
                let revision = self.state.world().revision();
                self.windows.animation.draw(ui, &mut self.state);
                // 创建成功同时提交绑定计划。取消录制或编辑事件都不应重扫。
                if recording
                    && !self.windows.animation.recording()
                    && revision != self.state.world().revision()
                {
                    self.refresh_assets();
                }
            }
            Tab::Animator => self.windows.animator.draw(ui, &mut self.state),
            Tab::Lighting => self.lighting_panel(ui),
            Tab::Mixer => self.mixer_panel(ui),
            Tab::Curves => self.curve_panel(ui),
            Tab::Timeline => self.timeline_panel(ui),
            Tab::Loading => self.loading_panel(ui),
            Tab::MaterialPlan => self.windows.materials.draw(ui, &mut self.state),
            Tab::ReplayReview => self.windows.replay.draw(ui, &self.state),
            Tab::Stats | Tab::Profiler => self.stats_panel(ui, tab == Tab::Profiler),
            Tab::PrefabReview => self.prefab_review(ui),
            Tab::Placement => self.precise_controls(ui, false),
            Tab::Copy => self.project_copy(ui),
            Tab::SaveScene => self.scene_file(ui),
            Tab::Projects => self.show_projects(ui),
            Tab::Resources => self.show_resources(ui),
            Tab::Dependencies => self.show_dependencies(ui),
            Tab::Import => self.show_import(ui),
            Tab::Changes => self.show_changes(ui),
            #[cfg(windows)]
            Tab::Plugins => self.show_plugins(ui),
            Tab::Project => self.project_settings(ui),
            Tab::Scenes => self.show_scene_manager(ui),
            #[cfg(windows)]
            Tab::Build => self.show_export(ui),
        });
    }
}

pub(super) fn zoom_shortcut(ui: &Ui) -> bool {
    ui.rect_contains_pointer(ui.max_rect())
        && !ui.ctx().wants_keyboard_input()
        && !crate::app::toolbar::menu_open(ui.ctx())
        && !crate::app::toolbar::dragging(ui.ctx())
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Space))
}

fn zoom_label(ui: &mut Ui, tab: Tab, change: &mut Option<Change>) {
    if crate::app::clicks::twice(&ui.selectable_label(true, tab.title()), tab) {
        *change = Some(Change::Zoom(None));
    }
}
