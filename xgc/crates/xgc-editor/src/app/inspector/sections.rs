//! 普通视图与搜索视图分别记住滚动和折叠。关键词改变时重新展示命中项。
use super::{egui, ComponentRow};
use crate::app::theme::*;
use std::collections::BTreeSet;

// 差异页传来完整路径。按当前组件前缀匹配，不能按最后一个点猜测组件名。
pub(super) fn property<'a>(component: &ComponentRow, query: &'a str) -> Option<&'a str> {
    if !query.contains('.') {
        return None;
    }
    let field = query
        .strip_prefix(&component.name.to_lowercase())?
        .strip_prefix('.')?;
    component
        .fields
        .iter()
        .any(|f| f.schema.name.to_lowercase() == field)
        .then_some(field)
}

#[derive(Default, Clone)]
pub(super) struct Folds {
    pub collapsed: BTreeSet<u32>,
    query: String,
}

impl Folds {
    pub fn update(&mut self, query: &str) -> bool {
        if self.query != query {
            self.collapsed.clear();
            self.query = query.to_owned();
            return true;
        }
        false
    }

    pub fn toggle_all(&mut self, components: &[ComponentRow]) {
        if self.collapsed.is_empty() {
            self.collapsed.extend(components.iter().map(|c| c.id));
        } else {
            self.collapsed.clear();
        }
    }

    pub fn header(
        &mut self,
        ui: &mut egui::Ui,
        component: &ComponentRow,
        ids: &[u32],
        reveal: bool,
        editable: bool,
        derived: bool,
    ) -> bool {
        let mut remove = false;
        egui::Frame::none()
            .fill(BAR)
            .rounding(3.)
            .inner_margin(egui::Margin::symmetric(4., 1.))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, response) = ui.allocate_exact_size(
                        egui::vec2((ui.available_width() - 34.).max(40.), 27.),
                        egui::Sense::click(),
                    );
                    if reveal {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() && !self.collapsed.remove(&component.id) {
                        self.collapsed.insert(component.id);
                    }
                    response.context_menu(|ui| {
                        if ui.button("Expand Only This Component").clicked() {
                            self.collapsed = ids
                                .iter()
                                .copied()
                                .filter(|id| *id != component.id)
                                .collect();
                            ui.close_menu();
                        }
                    });
                    let mut arrow = response.clone();
                    arrow.rect = egui::Rect::from_center_size(
                        r.left_center() + egui::vec2(8., 0.),
                        egui::Vec2::splat(11.),
                    );
                    egui::collapsing_header::paint_default_icon(
                        ui,
                        if self.collapsed.contains(&component.id) {
                            0.
                        } else {
                            1.
                        },
                        &arrow,
                    );
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        component.name.clone(),
                        egui::TextStyle::Button.resolve(ui.style()),
                        if response.hovered() || response.has_focus() {
                            BLUE
                        } else {
                            INK
                        },
                    );
                    let reserve = if derived { 44. } else { 0. };
                    job.wrap = egui::text::TextWrapping::truncate_at_width(
                        (r.width() - 20. - reserve).max(10.),
                    );
                    let text = ui.painter().layout_job(job);
                    ui.painter().galley(
                        r.left_center() + egui::vec2(20., -text.size().y / 2.),
                        text,
                        INK,
                    );
                    if derived {
                        ui.painter().text(
                            r.right_center(),
                            egui::Align2::RIGHT_CENTER,
                            "Read only",
                            egui::TextStyle::Body.resolve(ui.style()),
                            MUTED,
                        );
                    }
                    response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(
                            if component.id
                                == <xgc_world::AudioGain as xgc_reflect::Component>::ID.0
                            {
                                "Runtime gain uses volume, bus and distance"
                            } else if component.id
                                == <xgc_world::UiInteraction as xgc_reflect::Component>::ID.0
                            {
                                "Computed from input in Test Input and Play"
                            } else if component.id
                                == <xgc_world::UiLayout as xgc_reflect::Component>::ID.0
                            {
                                "Computed from anchors, offsets and the parent bounds"
                            } else if derived {
                                "Derived from the local transform and parent"
                            } else {
                                &component.name
                            },
                        );
                    remove = ui
                        .add_enabled_ui(editable, |ui| tool(ui, Icon::Delete, "", MUTED, false))
                        .inner
                        .on_hover_text("Remove Component")
                        .on_disabled_hover_text(
                            if component.id
                                == <xgc_world::PrefabInstance as xgc_reflect::Component>::ID.0
                            {
                                "The prefab instance owns this link"
                            } else {
                                "Stop Play before removing components"
                            },
                        )
                        .clicked();
                });
            });
        remove
    }
}
