//! 层级行只显示场景开关，继承关系按完整层级计算。
use super::{egui, pos2, vec2, EntityId, Tree};
use crate::app::theme::*;
use crate::scene_view::flags::{Column, SceneFlags};

impl SceneFlags {
    pub(super) fn reset_menu(&mut self, ui: &mut egui::Ui) {
        for (which, label) in [
            (Column::Visibility, "Show All in Scene"),
            (Column::Picking, "Enable All Picking"),
        ] {
            if ui
                .add_enabled(self.any(which), egui::Button::new(label).frame(false))
                .clicked()
            {
                self.reset(which);
                ui.close_menu();
            }
        }
    }

    pub(super) fn buttons(
        &self,
        ui: &egui::Ui,
        row: egui::Rect,
        id: EntityId,
        selected: bool,
    ) -> Option<Column> {
        let mut result = None;
        for (index, (column, turn_off, turn_on, inherit)) in [
            (
                Column::Visibility,
                "Hide branch in Scene",
                "Show branch in Scene",
                "Hidden by an ancestor",
            ),
            (
                Column::Picking,
                "Disable Scene picking for branch",
                "Enable Scene picking for branch",
                "Picking disabled by an ancestor",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = egui::Rect::from_min_size(
                pos2(row.right() - 54. + 22. * index as f32, row.top()),
                vec2(22., row.height()),
            );
            let response = ui.interact(
                rect,
                ui.make_persistent_id(("scene-flag", column, id)),
                egui::Sense::click(),
            );
            let active = self.affected(column, id);
            let inherited = self.inherited(column, id);
            let hovered = response.hovered();
            let stroke = if inherited {
                MUTED
            } else if active {
                GOLD
            } else if hovered {
                BLUE
            } else if selected {
                INK
            } else {
                MUTED
            };
            if hovered && !inherited {
                ui.painter().rect_filled(rect.shrink(1.), 2., BAR);
            }
            let glyph_rect = egui::Rect::from_center_size(rect.center(), vec2(15., 15.));
            glyph(
                ui.painter(),
                glyph_rect,
                match column {
                    Column::Visibility => Icon::Eye,
                    Column::Picking => Icon::Pointer,
                },
                stroke,
            );
            if active {
                ui.painter().line_segment(
                    [glyph_rect.left_bottom(), glyph_rect.right_top()],
                    egui::Stroke::new(1.7, stroke),
                );
            }
            let clicked = response.clicked();
            let hint = if inherited {
                inherit
            } else if active {
                turn_on
            } else {
                turn_off
            };
            response.on_hover_text(format!(
                "{hint}\nScene only. Game and project files are unchanged."
            ));
            if clicked && !inherited {
                result = Some(column);
            }
        }
        result
    }
}

impl Tree {
    pub(in crate::app) fn sync_flags(&mut self, state: &crate::EditorState) {
        // 层级窗口关闭后仍需跟踪重新挂接、删除和运行时换场。
        if self.flags.needs_sync() {
            self.refresh(state);
        }
    }
}
