//! 编辑器临时状态只按当前树的实体身份索引。父级恢复后保留子项自己的开关。
use super::{egui, pos2, vec2, EntityId, HashSet, Tree};
use crate::app::theme::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Column {
    Visibility,
    Picking,
}

#[derive(Default, Clone)]
struct BranchMask {
    local: HashSet<EntityId>,
    affected: HashSet<EntityId>,
}
impl BranchMask {
    fn rebuild(&mut self, rows: &[(EntityId, usize, bool)]) {
        self.affected.clear();
        if self.local.is_empty() {
            return;
        }
        let mut below = usize::MAX;
        for &(id, depth, _) in rows {
            if depth <= below {
                below = if self.local.contains(&id) {
                    depth
                } else {
                    usize::MAX
                };
            }
            if below != usize::MAX {
                self.affected.insert(id);
            }
        }
        self.local.retain(|id| self.affected.contains(id));
    }
}

#[derive(Default, Clone)]
pub(super) struct Flags {
    hidden: BranchMask,
    locked: BranchMask,
}
impl Flags {
    fn mask(&mut self, column: Column) -> &mut BranchMask {
        match column {
            Column::Visibility => &mut self.hidden,
            Column::Picking => &mut self.locked,
        }
    }
    pub(super) fn rebuild(&mut self, rows: &[(EntityId, usize, bool)]) {
        self.hidden.rebuild(rows);
        self.locked.rebuild(rows);
    }

    pub(super) fn reset_menu(&mut self, ui: &mut egui::Ui) {
        for (which, label) in [
            (Column::Visibility, "Show All in Scene"),
            (Column::Picking, "Enable All Picking"),
        ] {
            let mask = self.mask(which);
            if ui
                .add_enabled(
                    !mask.local.is_empty(),
                    egui::Button::new(label).frame(false),
                )
                .clicked()
            {
                *mask = BranchMask::default();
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
        for (index, (column, mask, turn_off, turn_on, inherit)) in [
            (
                Column::Visibility,
                &self.hidden,
                "Hide branch in Scene",
                "Show branch in Scene",
                "Hidden by an ancestor",
            ),
            (
                Column::Picking,
                &self.locked,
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
            let active = mask.affected.contains(&id);
            let inherited = active && !mask.local.contains(&id);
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
    pub(super) fn toggle(&mut self, id: EntityId, column: Column) {
        let mask = self.flags.mask(column);
        if !mask.local.remove(&id) {
            mask.local.insert(id);
        }
        mask.rebuild(&self.rows);
    }
    pub(in crate::app) fn hidden(&self) -> &HashSet<EntityId> {
        &self.flags.hidden.affected
    }
    pub(in crate::app) fn pickable(&self, id: EntityId) -> bool {
        !self.hidden().contains(&id) && !self.flags.locked.affected.contains(&id)
    }
    pub(in crate::app) fn sync_flags(&mut self, state: &crate::EditorState) {
        // 层级窗口关闭后仍需跟踪重新挂接、删除和运行时换场。
        if self.saved_flags.is_some()
            || !self.flags.hidden.local.is_empty()
            || !self.flags.locked.local.is_empty()
        {
            self.refresh(state);
        }
    }
}
