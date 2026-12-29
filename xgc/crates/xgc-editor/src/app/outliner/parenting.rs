//! 层级多选只允许操作可见对象。放下后再验证目标、旧分支和编辑世界。
use super::{egui, EditorApp, EntityId, Tree};
use crate::app::theme::*;
use std::collections::HashSet;

#[derive(Clone)]
pub(super) struct Moving {
    pub(super) source: EntityId,
    pub(super) selection: Vec<EntityId>,
    pub(super) epoch: u64,
    pub(super) revision: u64,
}

pub(super) fn dropped(ui: &egui::Ui, response: &egui::Response) -> Option<Moving> {
    response.dnd_hover_payload::<Moving>()?;
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    ui.painter()
        .rect_stroke(response.rect.shrink(1.), 2., egui::Stroke::new(1.5, BLUE));
    response
        .dnd_release_payload::<Moving>()
        .map(|item| (*item).clone())
}

impl Tree {
    fn index(&self, id: EntityId) -> Option<usize> {
        self.visible.iter().position(|&i| self.rows[i].0 == id)
    }
}

impl EditorApp<'_> {
    pub(super) fn choose_row(&mut self, id: EntityId, modifiers: egui::Modifiers) {
        if self.state.is_playing() || (!modifiers.command && !modifiers.ctrl && !modifiers.shift) {
            self.state.select(Some(id));
            return;
        }
        let mut picked = self.state.selection();
        if modifiers.shift {
            let range = picked
                .first()
                .and_then(|&a| self.tree.index(a))
                .zip(self.tree.index(id));
            if let Some((start, end)) = range {
                if !modifiers.command && !modifiers.ctrl {
                    picked.truncate(1);
                }
                let mut seen = picked.iter().copied().collect::<HashSet<_>>();
                for &row in &self.tree.visible[start.min(end)..=start.max(end)] {
                    let member = self.tree.rows[row].0;
                    if seen.insert(member) {
                        picked.push(member);
                    }
                }
            } else {
                picked = vec![id];
            }
        } else if picked.contains(&id) {
            picked.retain(|&member| member != id);
        } else {
            picked.push(id);
        }
        self.state.select_many(picked);
    }

    pub(super) fn visible_group(&mut self) -> HashSet<EntityId> {
        let group = self.state.group();
        if group.is_empty() {
            return HashSet::new();
        }
        let selected = group.iter().copied().collect::<HashSet<_>>();
        let remaining = self
            .tree
            .visible
            .iter()
            .filter(|&&i| selected.contains(&self.tree.rows[i].0))
            .count();
        if remaining != selected.len() {
            self.state.select(None);
            return HashSet::new();
        }
        selected
    }

    pub(super) fn drop_row(&mut self, item: Moving, target: Option<EntityId>) {
        if self.state.is_playing() || self.windows.exporting() || !self.name_ready() {
            return;
        }
        let world = self.state.world();
        if world.hierarchy_epoch() != item.epoch
            || world.revision() != item.revision
            || self.state.selection() != item.selection
        {
            self.status = Some("Selection or hierarchy changed. Drag again.".into());
            return;
        }
        let selection = if item.selection.contains(&item.source) {
            item.selection
        } else {
            vec![item.source]
        };
        self.status = Some(match self.reparent(&selection, target) {
            Err(error) => error,
            Ok(false) => "Parent unchanged".to_owned(),
            Ok(true) => {
                self.object_query.clear();
                self.tree.search = None;
                self.tree.root_closed = false;
                let first = selection[0];
                self.state.select_many(selection);
                self.last_selection = None;
                self.tree.refresh(&self.state);
                self.tree.unfiltered(self.state.world(), Some(first));
                target.map_or_else(
                    || "Moved to Scene root".to_owned(),
                    |p| format!("Moved under #{p}"),
                )
            }
        });
    }

    /// 属性栏移除父级和层级拖放必须用相同的画幅和变换计划，只有拖放会改选区。
    pub(in crate::app) fn reparent(
        &mut self,
        selection: &[EntityId],
        target: Option<EntityId>,
    ) -> Result<bool, String> {
        if self.state.is_playing() || self.windows.exporting() {
            return Err("Finish Play or export before changing parents".into());
        }
        let size = self
            .hud
            .as_ref()
            .map_or(self.game.size, |canvas| canvas.size);
        let plan = self.state.world().plan_reparent(selection, target, size)?;
        if plan.is_empty() {
            return Ok(false);
        }
        self.state
            .apply_edit_plan(&plan)
            .map_err(|_| "Could not move the complete selection")?;
        Ok(true)
    }

    pub(in crate::app) fn group_inspector(&mut self, ui: &mut egui::Ui) -> bool {
        let ids = self.state.group();
        if ids.is_empty() {
            return false;
        }
        let mut clear = false;
        let area = heading(ui, Icon::Details, "Inspector", |ui| {
            clear = ui
                .button("Clear")
                .on_hover_text("Clear selection")
                .clicked();
        });
        heading_count(ui, area, format!("{} selected", ids.len()));
        ui.label(
            "Drag a selected row to move the group. Select one object to edit its properties.",
        );
        let mut choose = None;
        egui::ScrollArea::vertical()
            .id_salt("selected-objects")
            .auto_shrink([false, true])
            .show_rows(ui, ui.spacing().interact_size.y, ids.len(), |ui, rows| {
                for &id in &ids[rows] {
                    if let Some(key) = self.state.world().key(id) {
                        let row = self.state.entity_row(id, key);
                        let label = format!("#{id}  {}", row.name);
                        if ui
                            .add(egui::Button::new(&label).truncate())
                            .on_hover_text(label)
                            .clicked()
                        {
                            choose = Some(id);
                        }
                    }
                }
            });
        if let Some(id) = choose {
            self.reveal_object(id);
        } else if clear {
            self.state.select(None);
        }
        true
    }
}
