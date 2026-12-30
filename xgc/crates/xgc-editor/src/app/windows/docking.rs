//! 两个可独立显示的工具区。窗口数据始终只在原模型中，移动和窄屏折叠只改变页签排列。
use super::{super::theme::*, EditorApp, Tab, Windows};
use eframe::egui::{self, Ui};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Zone {
    #[default]
    Bottom,
    Right,
}

impl Zone {
    fn other(self) -> Self {
        match self {
            Self::Bottom => Self::Right,
            Self::Right => Self::Bottom,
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
    focus: Zone,
}

impl Groups {
    fn zone(&self, zone: Zone) -> &Group {
        match zone {
            Zone::Bottom => &self.bottom,
            Zone::Right => &self.right,
        }
    }

    fn zone_mut(&mut self, zone: Zone) -> &mut Group {
        match zone {
            Zone::Bottom => &mut self.bottom,
            Zone::Right => &mut self.right,
        }
    }

    pub(super) fn tabs(&self) -> impl Iterator<Item = Tab> + '_ {
        self.bottom.tabs.iter().chain(&self.right.tabs).copied()
    }

    pub(super) fn valid(&self) -> bool {
        !(self.tree_closed && self.owner(Tab::Hierarchy).is_some()
            || self.inspector_closed && self.owner(Tab::Inspector).is_some())
            && [&self.bottom, &self.right]
                .into_iter()
                .all(|group| group.active.is_none_or(|tab| group.tabs.contains(&tab)))
            && self
                .tabs()
                .enumerate()
                .all(|(i, t)| !self.tabs().take(i).any(|u| u == t))
    }

    pub(super) fn standalone(&mut self) {
        for group in [&mut self.bottom, &mut self.right] {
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
        [Zone::Bottom, Zone::Right]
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
            if self.zone(zone).active.is_none() && self.zone(zone.other()).active.is_some() {
                self.focus = zone.other();
            }
        }
    }

    fn place(&mut self, tab: Tab, target: Zone, anchor: Option<(Tab, bool)>) {
        if self.owner(tab).is_none() || anchor.is_some_and(|(other, _)| other == tab) {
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
}

// 临时查看资源只借用一个停靠区。返回时不能重新打开已关闭的页签，
// 或把浏览期间调整的整个布局覆盖掉。
pub(in crate::app) struct SourceReturn {
    owner: Option<Zone>,
    active: Option<Tab>,
    zoom: Option<Tab>,
    focus: Zone,
}

impl Windows {
    pub(in crate::app) fn source_return(&self) -> SourceReturn {
        let owner = self.groups.owner(Tab::Assets);
        let zone = owner.unwrap_or(if self.compact {
            self.groups.focus
        } else {
            Zone::Bottom
        });
        SourceReturn {
            owner,
            active: self.groups.zone(zone).active,
            zoom: self.zoom,
            focus: self.groups.focus,
        }
    }

    pub(in crate::app) fn return_from_source(&mut self, spot: SourceReturn) {
        let owner = self.groups.owner(Tab::Assets);
        if owner != spot.owner || self.zoom.is_some_and(|t| t != Tab::Assets) {
            return;
        }
        let zone = owner.unwrap_or(if self.compact {
            spot.focus
        } else {
            Zone::Bottom
        });
        let group = self.groups.zone_mut(zone);
        if group.active != owner.map(|_| Tab::Assets) {
            return;
        }
        if spot.active.is_none_or(|tab| group.tabs.contains(&tab)) {
            group.active = spot.active;
            self.groups.focus = spot.focus;
        }
        self.zoom = spot.zoom.filter(|&t| {
            self.docked(t)
                || matches!(t, Tab::Hierarchy | Tab::Inspector | Tab::Log | Tab::Assets)
                    && self.home(t)
        });
    }

    // 同一帧的两个停靠区必须看到同一份布局，尤其不能在松开鼠标的那一帧画两次同一页。
    pub(in crate::app) fn begin_frame(&mut self, width: f32) {
        self.compact = width < 1000.;
        match self.change.take() {
            Some(Change::Place(tab, zone, anchor)) => {
                self.groups.place(tab, zone, anchor);
                self.zoom = None;
            }
            Some(Change::Zoom(tab)) => self.zoom = tab,
            None => {}
        }
    }

    pub(super) fn active(&self, zone: Zone) -> Option<Tab> {
        if self.compact {
            let focus = self.groups.focus;
            if zone == Zone::Right {
                return None;
            }
            self.groups
                .zone(focus)
                .active
                .or(self.groups.zone(focus.other()).active)
        } else {
            self.groups.zone(zone).active
        }
    }

    pub(in crate::app) fn visible(&self, tab: Tab) -> bool {
        self.zoom.map_or_else(
            || {
                [Zone::Bottom, Zone::Right]
                    .into_iter()
                    .any(|z| self.active(z) == Some(tab))
            },
            |t| t == tab,
        )
    }

    pub(super) fn hide(&mut self, zone: Zone) {
        self.zoom = None;
        self.groups.zone_mut(zone).active = None;
        if self.compact {
            self.groups.zone_mut(zone.other()).active = None;
        }
        if self.groups.zone(zone.other()).active.is_some() {
            self.groups.focus = zone.other();
        }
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

    fn tool_tabs(&mut self, ui: &mut Ui, zone: Zone, selected: Tab) {
        let windows = &mut self.windows;
        let tabs: Vec<_> = if windows.compact {
            windows.groups.tabs().collect()
        } else {
            windows.groups.zone(zone).tabs.clone()
        };
        for tab in tabs {
            let response = ui
                .add(
                    egui::Button::new(tab.title())
                        .selected(selected == tab)
                        .sense(egui::Sense::click_and_drag()),
                )
                .on_hover_text(
                    "Drag onto another tab to move. Double-click to maximize or restore.",
                );
            response.dnd_set_drag_payload(tab);
            if response.clicked() {
                windows.groups.select(tab);
            }
            if crate::app::clicks::twice(&response, tab) {
                windows.change = Some(Change::Zoom(Some(tab)));
            }
            if response
                .dnd_hover_payload::<Tab>()
                .is_some_and(|other| *other != tab)
            {
                let rect = response.rect;
                let after = ui.input(|i| {
                    i.pointer
                        .hover_pos()
                        .is_some_and(|p| p.x >= rect.center().x)
                });
                let x = if after {
                    rect.right() + 1.
                } else {
                    rect.left() - 1.
                };
                ui.painter()
                    .vline(x, rect.y_range(), egui::Stroke::new(2., BLUE));
                if let Some(source) = response.dnd_release_payload::<Tab>() {
                    let target = windows.groups.owner(tab).unwrap();
                    windows.change = Some(Change::Place(*source, target, Some((tab, after))));
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    pub(super) fn work_body(&mut self, ui: &mut Ui, tab: Tab, zone: Zone, zoomed: bool) {
        ui.set_min_size(ui.available_size());
        let mut close = false;
        let mut hide = false;
        let mut dock = false;
        let mut zoom = false;
        let can_dock = !self.windows.compact && !zoomed;
        let can_close = match tab {
            Tab::Resources => self.windows.pending_resource().is_none(),
            Tab::Animation => self.windows.animation_draft().is_none(),
            Tab::Animator => !self.windows.graph_draft(),
            Tab::Lighting => !self.windows.light_draft(),
            Tab::Project => !self.windows.pending_settings(),
            Tab::Scenes => !self.windows.pending_order(),
            #[cfg(windows)]
            Tab::Build => !self.windows.exporting() && !self.windows.pending_build(),
            _ => true,
        };
        let running = self.windows.exporting();
        let inspector_home = self.windows.home(Tab::Inspector);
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
                    dock = ui
                        .button(if zone == Zone::Right {
                            "Dock Bottom"
                        } else {
                            "Dock Right"
                        })
                        .on_hover_text("Move this tab to the other dock")
                        .clicked();
                }
                zoom = ui
                    .button(if zoomed { "Restore" } else { "Maximize" })
                    .on_hover_text("Shift+Space over the window")
                    .clicked();
                if !zoomed {
                    hide = ui
                        .button(if zone == Zone::Right && inspector_home {
                            "Show Inspector"
                        } else {
                            "Hide"
                        })
                        .clicked();
                }
            });
        };
        let narrow = ui.available_width() < 1120.;
        ui.horizontal_wrapped(|ui| {
            if zoomed {
                zoom_label(ui, tab, &mut self.windows.change);
            } else {
                self.tool_tabs(ui, zone, tab);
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
        if dock {
            self.windows.change = Some(Change::Place(tab, zone.other(), None));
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
            Tab::Animation => self.windows.animation.draw(ui, &mut self.state),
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
        && !ui.memory(|m| m.any_popup_open())
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Space))
}

fn zoom_label(ui: &mut Ui, tab: Tab, change: &mut Option<Change>) {
    if crate::app::clicks::twice(&ui.selectable_label(true, tab.title()), tab) {
        *change = Some(Change::Zoom(None));
    }
}
