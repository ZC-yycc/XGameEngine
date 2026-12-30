//! 名称与编号分列。折叠箭头、显隐和拾取开关单独命中，其余行区域用于选择和右键。
use super::{egui, pos2, vec2, Camera, MeshRenderer, PrefabInstance, UiElement, World};
use crate::{app::theme::*, EntityRow};

pub(super) enum Action {
    Move(super::parenting::Moving),
    Rename,
    Toggle(super::visibility::Column),
    Copy,
    Duplicate,
    Group,
    Isolate,
    LockPicking(bool),
    Fold,
    Choose { focus: bool },
    Reveal,
    Root,
    Source,
}

pub(super) fn symbol(world: &World, key: xgc_base::EntityKey) -> (Icon, egui::Color32) {
    if let Some(instance) = world.get::<PrefabInstance>(key) {
        (
            if instance.root {
                Icon::Layers
            } else {
                Icon::Cube
            },
            BLUE,
        )
    } else if world.has::<Camera>(key) {
        (Icon::Camera, GOLD)
    } else if world.has::<UiElement>(key) {
        (Icon::Image, egui::Color32::from_rgb(178, 142, 247))
    } else if world.has::<MeshRenderer>(key) {
        (Icon::Cube, egui::Color32::from_rgb(137, 194, 239))
    } else {
        (Icon::Details, MUTED)
    }
}

pub(super) struct Entry<'a> {
    pub state: &'a crate::EditorState,
    pub flags: Option<&'a super::visibility::Flags>,
    pub instance: Option<super::instances::Description<'a>>,
    pub row: EntityRow,
    pub depth: usize,
    pub stride: f32,
    pub context: bool,
    pub selected: bool,
    pub collapsed: Option<bool>,
    pub symbol: (Icon, egui::Color32),
    pub hide_id: bool,
}

impl Entry<'_> {
    pub fn draw(
        self,
        ui: &mut egui::Ui,
        filtering: bool,
        editable: bool,
    ) -> (Option<Action>, bool) {
        let id = self.row.id;
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), self.stride));
        let strip = 44.;
        let indent = (self.depth.min(6) as f32 * 12.).min((rect.width() - 113. - strip).max(0.));
        let arrow = egui::Rect::from_min_size(rect.min + vec2(indent, 0.), vec2(16., self.stride));
        // 后注册的箭头优先命中，左侧缩进和右侧编号仍属于整行。
        let res = ui.interact(
            rect,
            ui.make_persistent_id(("row", id)),
            if editable {
                egui::Sense::click_and_drag()
            } else {
                egui::Sense::click()
            },
        );
        if editable
            && res.drag_started_by(egui::PointerButton::Primary)
            && ui.input(|i| i.pointer.press_origin()).is_some_and(|p| {
                (self.collapsed.is_none() || !arrow.contains(p))
                    && (self.flags.is_none() || p.x < rect.right() - 54.)
            })
        {
            res.dnd_set_drag_payload(super::parenting::Moving {
                source: id,
                selection: self.state.selection(),
                epoch: self.state.world().hierarchy_epoch(),
                revision: self.state.world().revision(),
            });
        }
        if self.selected || res.hovered() || res.has_focus() {
            ui.painter()
                .rect_filled(rect, 2., if self.selected { ACTIVE } else { BORDER });
        }
        let mut action = None;
        if let Some(closed) = self.collapsed {
            let mut fold = ui.interact(
                arrow,
                ui.make_persistent_id(("fold", id)),
                egui::Sense::click(),
            );
            fold.rect = egui::Rect::from_center_size(arrow.center(), egui::Vec2::splat(11.));
            egui::collapsing_header::paint_default_icon(ui, if closed { 0. } else { 1. }, &fold);
            if fold.clicked() {
                action = Some(Action::Fold);
            }
        }
        let p = ui.painter();
        let center = pos2(arrow.right() + 9., rect.center().y);
        let muted = self.context && !self.selected && !res.hovered() && !res.has_focus();
        let foreground = if muted { MUTED } else { INK };
        glyph(
            p,
            egui::Rect::from_center_size(center, vec2(15., 15.)),
            self.symbol.0,
            if self.selected {
                INK
            } else if muted {
                MUTED
            } else {
                self.symbol.1
            },
        );
        let number = format!("#{id}");
        let name = if self.row.name.trim().is_empty() {
            &number
        } else {
            &self.row.name
        };
        let mut right = rect.right() - 10. - strip;
        let start = center.x + 14.;
        if !self.hide_id && name != &number {
            let tint = if self.selected { INK } else { MUTED };
            let font = egui::TextStyle::Body.resolve(ui.style());
            let mut job = egui::text::LayoutJob::simple_singleline(number.clone(), font, tint);
            job.wrap =
                egui::text::TextWrapping::truncate_at_width(((right - start) * 0.4).max(20.));
            let text = p.layout_job(job);
            right -= text.size().x;
            p.galley(pos2(right, center.y - text.size().y / 2.), text, tint);
            right -= 6.;
        }
        if let Some((icon, color)) = self.instance.as_ref().and_then(|info| info.marker()) {
            let marker = egui::Rect::from_center_size(pos2(right - 7., center.y), vec2(14., 14.));
            glyph(p, marker, icon, if self.selected { INK } else { color });
            right -= 18.;
        }
        let mut job = egui::text::LayoutJob::simple_singleline(
            name.clone(),
            egui::TextStyle::Body.resolve(ui.style()),
            foreground,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - start).max(6.));
        let text = p.layout_job(job);
        p.galley(pos2(start, center.y - text.size().y / 2.), text, foreground);
        if let Some(column) = self
            .flags
            .and_then(|flags| flags.buttons(ui, rect, id, self.selected))
        {
            action = Some(Action::Toggle(column));
        } else if res.clicked() {
            action = Some(Action::Choose {
                focus: crate::app::clicks::twice(&res, id),
            });
        }
        if editable {
            if let Some(item) = super::parenting::dropped(ui, &res) {
                action = Some(Action::Move(item));
            }
        }
        res.context_menu(|ui| {
            if editable && ui.button("Rename").on_hover_text("F2").clicked() {
                action = Some(Action::Rename);
                ui.close_menu();
            }
            if let Some(info) = &self.instance {
                info.show(ui, false);
                ui.separator();
                if info.root.is_some_and(|root| root != id)
                    && ui.button("Select Instance Root").clicked()
                {
                    action = Some(Action::Root);
                    ui.close_menu();
                }
                if info.project && ui.button("Show Source Asset").clicked() {
                    action = Some(Action::Source);
                    ui.close_menu();
                } else if !info.project {
                    if let Some(path) = info.path {
                        if ui.button("Copy Source Path").clicked() {
                            ui.ctx().copy_text(path.to_owned());
                            ui.close_menu();
                        }
                    }
                }
            }
            if editable
                && ui
                    .button("Copy Object")
                    .on_hover_text("Copy this branch or all selected branches    Ctrl+C")
                    .clicked()
            {
                action = Some(Action::Copy);
                ui.close_menu();
            }
            if editable
                && ui
                    .button("Duplicate")
                    .on_hover_text("Duplicate this branch or the selection in place    Ctrl+D")
                    .clicked()
            {
                action = Some(Action::Duplicate);
                ui.close_menu();
            }
            if editable
                && self.selected
                && ui
                    .button("Group Selection")
                    .on_hover_text("Create a parent at the selection center    Ctrl+G")
                    .clicked()
            {
                action = Some(Action::Group);
                ui.close_menu();
            }
            if editable && self.selected {
                if let Some(flags) = self.flags {
                    ui.separator();
                    let isolate = if flags.is_isolated() {
                        "Exit Isolation"
                    } else {
                        "Isolate Selection"
                    };
                    if ui
                        .button(isolate)
                        .on_hover_text("Show only the selected branches in Scene    Shift+H")
                        .clicked()
                    {
                        action = Some(Action::Isolate);
                        ui.close_menu();
                    }
                    let locked = flags.picking_locked(self.state);
                    if ui
                        .button(if locked {
                            "Unlock Picking"
                        } else {
                            "Lock Picking"
                        })
                        .on_hover_text("Toggle picking on selected branches in Scene only")
                        .clicked()
                    {
                        action = Some(Action::LockPicking(!locked));
                        ui.close_menu();
                    }
                    ui.separator();
                }
            }
            if ui.button("Copy ID").clicked() {
                ui.ctx().copy_text(id.to_string());
                ui.close_menu();
            }
            if filtering && ui.button("Show in Hierarchy").clicked() {
                action = Some(Action::Reveal);
                ui.close_menu();
            }
        });
        let menu = res.context_menu_opened();
        res.on_hover_ui(|ui| {
            ui.label(name);
            if name != &number {
                ui.label(&number);
            }
            if let Some(info) = &self.instance {
                info.show(ui, true);
            }
            if let Some(parent) = self.row.parent {
                ui.label(format!("Parent #{parent}"));
            }
        });
        (action, menu)
    }
}
