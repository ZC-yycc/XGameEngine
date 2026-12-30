//! 面板停靠只调整位置。同一份层级树、属性选择、资源搜索和日志始终只绘制一次。
use super::{docking::Zone, EditorApp, Tab, Windows};
use eframe::egui::{self, Ui};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Placement {
    Home,
    Bottom,
    Left,
    Right,
    Maximize,
    Close,
}

impl Windows {
    pub(in crate::app) fn docked(&self, tab: Tab) -> bool {
        self.groups.tabs().any(|t| t == tab)
    }

    pub(in crate::app) fn home(&self, tab: Tab) -> bool {
        !self.docked(tab)
            && match tab {
                Tab::Hierarchy => !self.groups.tree_closed,
                Tab::Inspector => !self.groups.inspector_closed,
                _ => true,
            }
    }

    pub(in crate::app) fn hide_tool(&mut self, tab: Tab) {
        if let Some(zone) = self.groups.owner(tab) {
            self.hide(zone);
        } else {
            self.restore();
        }
    }
}

impl EditorApp<'_> {
    pub(super) fn arrange_menu(&mut self, ui: &mut Ui) {
        // Window 靠右，子菜单会被挤回父菜单后面。位置操作直接放在同一张表。
        ui.horizontal(|ui| {
            ui.strong("Arrange Panels");
            ui.colored_label(super::MUTED, "Drag a panel title to a highlighted dock");
        });
        egui::Grid::new("panel-positions")
            .spacing([5., 5.])
            .show(ui, |ui| {
                for tab in [Tab::Hierarchy, Tab::Inspector, Tab::Assets, Tab::Log] {
                    ui.strong(tab.title());
                    let enabled = tab != Tab::Assets || self.state.project_root().is_some();
                    for (action, name, hint) in [
                        (Placement::Home, "Home", "Show at the default location"),
                        (Placement::Left, "Left", "Open in the left dock"),
                        (Placement::Bottom, "Bottom", "Open in the bottom dock"),
                        (Placement::Right, "Right", "Open in the right dock"),
                        (
                            Placement::Maximize,
                            "Maximize",
                            "Expand this panel over the workspace",
                        ),
                        (
                            Placement::Close,
                            "Close",
                            "Hide this panel until you reopen it",
                        ),
                    ] {
                        let selected = match action {
                            Placement::Left => self.windows.groups.owner(tab) == Some(Zone::Left),
                            Placement::Right => self.windows.groups.owner(tab) == Some(Zone::Right),
                            Placement::Bottom => {
                                self.windows.groups.owner(tab) == Some(Zone::Bottom)
                            }
                            Placement::Maximize => self.windows.zoom == Some(tab),
                            Placement::Home => {
                                self.windows.home(tab)
                                    && match tab {
                                        Tab::Assets => self.content_visible(ui.ctx()),
                                        Tab::Log => self.home_log() && !self.windows.at_bottom(),
                                        Tab::Hierarchy => self.windows.active(Zone::Left).is_none(),
                                        Tab::Inspector => {
                                            self.windows.active(Zone::Right).is_none()
                                        }
                                        _ => false,
                                    }
                            }
                            Placement::Close => false,
                        };
                        if ui
                            .add_enabled(
                                enabled,
                                egui::Button::new(name).frame(true).selected(selected),
                            )
                            .on_hover_text(hint)
                            .clicked()
                        {
                            self.place_panel(ui.ctx(), tab, action);
                            ui.close_menu();
                        }
                    }
                    ui.end_row();
                }
            });
    }

    pub(super) fn place_panel(&mut self, ctx: &egui::Context, tab: Tab, placement: Placement) {
        self.immersive = false;
        self.windows.restore();
        if placement == Placement::Close {
            self.close_work_tab(tab);
            return;
        }
        if placement == Placement::Maximize {
            self.windows.zoom = Some(tab);
            return;
        }
        match tab {
            Tab::Hierarchy => self.windows.groups.tree_closed = false,
            Tab::Inspector => self.windows.groups.inspector_closed = false,
            Tab::Assets => self.content_open = Some(true),
            Tab::Log => self.diagnostics.open = true,
            _ => return,
        }
        let windows = &mut self.windows;
        if placement == Placement::Home {
            windows.groups.remove(tab);
            match tab {
                Tab::Hierarchy => windows.hide(Zone::Left),
                Tab::Inspector => windows.hide(Zone::Right),
                Tab::Assets => self.show_content(ctx),
                Tab::Log => self.show_log(),
                _ => {}
            }
        } else {
            let zone = match placement {
                Placement::Bottom => Zone::Bottom,
                Placement::Left => Zone::Left,
                Placement::Right => Zone::Right,
                _ => unreachable!(),
            };
            windows.groups.dock(tab, zone);
        }
    }

    pub(super) fn close_work_tab(&mut self, tab: Tab) {
        self.windows.close(tab);
        match tab {
            Tab::Hierarchy => {
                self.cancel_removal();
                self.windows.groups.tree_closed = true;
            }
            Tab::Inspector => self.windows.groups.inspector_closed = true,
            Tab::Occlusion => self.occlusion = Default::default(),
            Tab::Placement => self.precise.clear_preview(),
            Tab::Log => self.diagnostics.open = false,
            Tab::Assets => self.content_open = Some(false),
            _ => {}
        }
    }

    pub(in crate::app) fn resident_panel(&mut self, ui: &mut Ui, tab: Tab) {
        // 默认分区与页签共用内容。放大时原分区和显隐状态不变。
        if !self.windows.visible(tab) && super::docking::zoom_shortcut(ui) {
            self.windows.change = Some(super::Change::Zoom(Some(tab)));
            ui.ctx().request_repaint();
        }
        if tab != Tab::Log && self.windows.exporting() {
            ui.disable();
        }
        match tab {
            Tab::Hierarchy => self.hierarchy(ui),
            Tab::Inspector => {
                // 只记录本面板在本帧输出的可编辑光标，避免把其他面板的搜索或游戏输入当作属性输入。
                let previous = ui.output(|o| o.ime);
                self.inspector(ui);
                self.inspector_text = if ui.output(|o| o.ime.is_some() && o.ime != previous) {
                    ui.memory(|m| m.focused())
                } else {
                    None
                };
            }
            Tab::Assets => self.assets_panel(ui),
            Tab::Log => self.diagnostics_panel(ui),
            _ => unreachable!(),
        }
    }

    pub(in crate::app) fn show_inspector(&mut self) {
        self.immersive = false;
        self.windows.groups.inspector_closed = false;
        if self.windows.docked(Tab::Inspector) {
            self.open_tab(Tab::Inspector);
        } else {
            self.windows.hide(Zone::Right);
        }
    }

    pub(in crate::app) fn show_log(&mut self) {
        self.diagnostics.open = true;
        self.immersive = false;
        if self.windows.docked(Tab::Log) {
            self.open_tab(Tab::Log);
        } else {
            self.windows.hide_bottom();
        }
    }
}
