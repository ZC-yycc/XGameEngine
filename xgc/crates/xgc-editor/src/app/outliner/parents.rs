//! 属性面板锁定时只在层级定位父级，保持当前检查目标。
use super::EditorApp;
use crate::hierarchy::parenting::parent;

impl EditorApp<'_> {
    pub(in crate::app) fn parent_label(&self) -> Option<String> {
        let world = self.state.world();
        let id = parent(world, self.state.inspected()?)?;
        let row = self.state.entity_row(id, world.key(id)?);
        let label = format!("#{id}");
        Some(if row.name == label || row.name.trim().is_empty() {
            label
        } else {
            format!("{} {label}", row.name)
        })
    }

    pub(in crate::app) fn visit_parent(&mut self) {
        if let Some(child) = self.state.inspector_pin() {
            if let Some(id) = parent(self.state.world(), child) {
                self.show_tree();
                self.reveal_object(id);
            }
        } else if self.tree.trail.up(&mut self.state, &mut self.field_query) {
            self.field_details = None;
        }
    }

    pub(in crate::app) fn visit_back(&mut self) {
        if let Some(fields) = self.tree.trail.back(&mut self.state) {
            self.field_query = fields;
            self.field_details = None;
        }
    }
}
