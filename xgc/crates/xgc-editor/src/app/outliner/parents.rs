//! 父级导航只改变当前选择。返回之前复查父子关系，不带着旧场景的 ID 跳转。
use super::{EditorApp, EntityId, Parent, Tree, World};
use crate::EditorState;

pub(super) struct Visit {
    child: EntityId,
    parent: EntityId,
    fields: String,
    generation: Option<u64>,
}

fn parent(world: &World, child: EntityId) -> Option<EntityId> {
    let id = world.get::<Parent>(world.key(child)?)?.entity;
    (id != child && world.key(id).is_some()).then_some(id)
}

impl Tree {
    pub(in crate::app) fn back_available(&mut self, state: &EditorState) -> bool {
        if self.visits.last().is_some_and(|visit| {
            visit.generation != state.play_scene_generation()
                || Some(visit.parent) != state.selected()
                || parent(state.world(), visit.child) != Some(visit.parent)
        }) {
            self.visits.clear();
        }
        !self.visits.is_empty()
    }
}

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
        let Some(child) = self.state.inspected() else {
            return;
        };
        let Some(parent) = parent(self.state.world(), child) else {
            return;
        };
        if self.state.inspector_pin().is_some() {
            self.show_tree();
            self.reveal_object(parent);
            return;
        }
        if self.tree.visits.iter().any(|step| step.child == parent) {
            return;
        }
        self.tree.visits.push(Visit {
            child,
            parent,
            fields: std::mem::take(&mut self.field_query),
            generation: self.state.play_scene_generation(),
        });
        self.state.select(Some(parent));
        self.field_details = None;
    }

    pub(in crate::app) fn visit_back(&mut self) {
        if self.tree.back_available(&self.state) {
            if let Some(visit) = self.tree.visits.pop() {
                self.state.select(Some(visit.child));
                self.field_query = visit.fields;
                self.field_details = None;
            }
        }
    }
}
