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
    isolated: BranchMask,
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
        self.isolated.rebuild(rows);
        // 隔离结果只合入本帧的有效遮罩，手动开关仍保留在 local。
        if !self.isolated.local.is_empty() {
            self.hidden.affected.extend(
                rows.iter()
                    .map(|row| row.0)
                    .filter(|id| !self.isolated.affected.contains(id)),
            );
        }
    }

    pub(super) fn reset_menu(&mut self, ui: &mut egui::Ui) {
        for (which, label) in [
            (Column::Visibility, "Show All in Scene"),
            (Column::Picking, "Enable All Picking"),
        ] {
            let mask = self.mask(which);
            if ui
                .add_enabled(
                    !mask.affected.is_empty(),
                    egui::Button::new(label).frame(false),
                )
                .clicked()
            {
                *mask = BranchMask::default();
                if which == Column::Visibility {
                    self.isolated = BranchMask::default();
                }
                ui.close_menu();
            }
        }
    }

    pub(super) fn is_isolated(&self) -> bool {
        !self.isolated.local.is_empty()
    }

    pub(super) fn picking_locked(&self, state: &crate::EditorState) -> bool {
        state
            .world()
            .selection_roots(&state.selection())
            .is_ok_and(|roots| roots.iter().all(|id| self.locked.local.contains(id)))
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
            let excluded = column == Column::Visibility
                && self.is_isolated()
                && !self.isolated.affected.contains(&id);
            let inherited = excluded || (active && !mask.local.contains(&id));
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
            let hint = if excluded {
                "Outside the isolated selection"
            } else if inherited {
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
        self.flags.rebuild(&self.rows);
    }
    pub(in crate::app) fn isolating(&self) -> bool {
        self.flags.is_isolated()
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
            || self.isolating()
            || !self.flags.hidden.local.is_empty()
            || !self.flags.locked.local.is_empty()
        {
            self.refresh(state);
        }
    }
}

impl super::EditorApp<'_> {
    fn scene_roots(&mut self) -> Result<Vec<EntityId>, String> {
        self.tree.refresh(&self.state);
        let world = self.state.world();
        let ids = world.selection_roots(&self.state.selection())?;
        if ids.iter().any(|id| {
            world.key(*id).is_none_or(|key| {
                world.has::<super::UiElement>(key) && !world.has::<super::MeshRenderer>(key)
            })
        }) {
            return Err("Select Scene objects. HUD elements use the UI canvas.".into());
        }
        Ok(ids)
    }

    pub(in crate::app) fn toggle_isolation(&mut self) {
        if self.tree.isolating() {
            self.tree.flags.isolated = BranchMask::default();
            self.tree.flags.rebuild(&self.tree.rows);
            self.status = Some("Scene isolation ended.".into());
            return;
        }
        if self.state.is_playing() {
            return;
        }
        self.status = Some(match self.scene_roots() {
            Ok(roots) if roots.iter().all(|id| self.tree.hidden().contains(id)) => {
                "Show a selected branch before isolating it.".into()
            }
            Ok(roots) => {
                self.tree.flags.isolated.local.extend(roots);
                self.tree.flags.rebuild(&self.tree.rows);
                "Selection isolated in Scene. Press Shift+H to exit.".into()
            }
            Err(e) => e,
        });
    }

    pub(super) fn lock_picking(&mut self, locked: bool) {
        if self.state.is_playing() {
            return;
        }
        self.status = Some(match self.scene_roots() {
            Ok(roots) => {
                let mask = &mut self.tree.flags.locked;
                for root in roots {
                    if locked {
                        mask.local.insert(root);
                    } else {
                        mask.local.remove(&root);
                    }
                }
                mask.rebuild(&self.tree.rows);
                if locked {
                    "Scene picking locked for selected branches."
                } else {
                    "Removed local picking locks. Ancestor locks still apply."
                }
                .into()
            }
            Err(e) => e,
        });
    }
}
