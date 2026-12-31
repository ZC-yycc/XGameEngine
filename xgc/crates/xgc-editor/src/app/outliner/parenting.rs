//! 层级接收拖放，世界验证和提交由编辑器执行。
use super::{egui, EditorApp, EntityId};
use crate::app::theme::*;
use crate::hierarchy::parenting::Moving;

pub(super) fn dropped(ui: &egui::Ui, response: &egui::Response) -> Option<Moving> {
    let drop = crate::app::clicks::drop_target::<Moving>(response)?;
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    ui.painter()
        .rect_stroke(response.rect.shrink(1.), 2., egui::Stroke::new(1.5, BLUE));
    drop.released.then(|| (*drop.item).clone())
}

impl EditorApp<'_> {
    pub(in crate::app) fn parent_layout_size(&self) -> [u32; 2] {
        self.hud
            .as_ref()
            .map_or(self.game.size, |canvas| canvas.size)
    }

    pub(super) fn drop_row(&mut self, item: Moving, target: Option<EntityId>) {
        if self.state.is_playing() || self.windows.exporting() || !self.name_ready() {
            return;
        }
        let size = self.parent_layout_size();
        self.status = Some(match item.commit(&mut self.state, target, size) {
            Err(error) => error,
            Ok(None) => "Parent unchanged".to_owned(),
            Ok(Some(first)) => {
                self.object_query.clear();
                self.tree.outline.leave_search();
                self.tree.root_closed = false;
                self.last_selection = None;
                self.tree.refresh(&self.state);
                self.tree
                    .outline
                    .unfiltered(self.state.world(), Some(first));
                target.map_or_else(
                    || "Moved to Scene root".to_owned(),
                    |p| format!("Moved under #{p}"),
                )
            }
        });
    }
}
