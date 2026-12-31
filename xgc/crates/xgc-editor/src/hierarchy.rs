//! 完整树的遍历顺序也是复制、聚焦和删除的分支边界。折叠和筛选只投影可见行。
pub mod outline;
pub mod parenting;
#[cfg(test)]
pub(crate) mod tests;

use crate::EditorState;
use std::collections::{HashMap, HashSet};
use xgc_base::EntityId;
use xgc_world::{Command, Name, Parent, World};

pub fn branch(rows: &[(EntityId, usize, bool)], root: EntityId) -> Vec<EntityId> {
    let Some(start) = rows.iter().position(|row| row.0 == root) else {
        return Vec::new();
    };
    let depth = rows[start].1;
    std::iter::once(root)
        .chain(
            rows[start + 1..]
                .iter()
                .take_while(|row| row.1 > depth)
                .map(|row| row.0),
        )
        .collect()
}

pub(crate) fn rebuild(rows: &mut Vec<(EntityId, usize, bool)>, world: &World) {
    let mut children = HashMap::<EntityId, Vec<EntityId>>::new();
    let mut ids: Vec<_> = world.entity_keys().collect();
    ids.sort_unstable_by_key(|&(id, _)| id);
    let mut roots = Vec::new();
    for &(id, key) in &ids {
        match world
            .get::<Parent>(key)
            .map(|p| p.entity)
            .filter(|&p| world.key(p).is_some())
        {
            Some(p) => children.entry(p).or_default().push(id),
            None => roots.push(id),
        }
    }
    rows.clear();
    let mut stack = Vec::new();
    let mut seen = HashSet::new();
    // 迭代遍历避免深树爆栈，失去父级或含环的对象仍然可见。
    for id in roots.into_iter().chain(ids.into_iter().map(|p| p.0)) {
        if seen.contains(&id) {
            continue;
        }
        stack.push((id, 0));
        while let Some((id, depth)) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            rows.push((id, depth, children.contains_key(&id)));
            if let Some(branch) = children.get(&id) {
                stack.extend(branch.iter().rev().map(|&id| (id, depth + 1)));
            }
        }
    }
}

/// 选中父子重叠时只展开最外层分支。根由 World::selection_roots 排序并校验。
pub(crate) fn members<'a>(
    rows: &'a [(EntityId, usize, bool)],
    roots: &'a [EntityId],
) -> impl Iterator<Item = EntityId> + 'a {
    let mut limit = None;
    rows.iter().filter_map(move |&(id, depth, _)| {
        if limit.is_some_and(|d| depth <= d) {
            limit = None;
        }
        if roots.binary_search(&id).is_ok() {
            limit = Some(depth);
        }
        limit.map(|_| id)
    })
}

pub struct Removal {
    context: std::sync::Arc<()>,
    selection: Vec<EntityId>,
    revision: u64,
    epoch: u64,
    pub(crate) entries: Vec<(EntityId, String)>,
}

impl Removal {
    pub(crate) fn current(&self, state: &EditorState) -> bool {
        !state.is_playing()
            && state.pending_rename().is_none()
            && std::sync::Arc::ptr_eq(&self.context, &state.edit_context)
            && state.selection() == self.selection
            && self.revision == state.world().revision()
            && self.epoch == state.world().hierarchy_epoch()
    }
}

impl EditorState {
    /// 独立叶子直接删除，多对象（含隐藏后代）必须由创作者确认完整清单。
    pub fn request_removal(&mut self) -> Result<Option<Removal>, String> {
        let review = self.review_removal()?;
        if review.entries.len() == 1 {
            self.apply_removal(&review)?;
            return Ok(None);
        }
        Ok(Some(review))
    }

    fn review_removal(&mut self) -> Result<Removal, String> {
        self.ensure_name_ready()?;
        if self.is_playing() {
            return Err("Stop Play before deleting entities".into());
        }
        self.sync_filtered_selection();
        let selection = self.selection();
        let world = self.world();
        let roots = world.selection_roots(&selection)?;
        let mut rows = Vec::new();
        rebuild(&mut rows, world);
        let entries = members(&rows, &roots)
            .map(|id| {
                let label = world
                    .key(id)
                    .and_then(|k| world.get::<Name>(k))
                    .map(|n| n.value.as_str())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or("Unnamed");
                (id, label.to_owned())
            })
            .collect::<Vec<_>>();
        if entries.is_empty() {
            return Err("No objects to delete".into());
        }
        Ok(Removal {
            context: self.edit_context.clone(),
            selection,
            revision: world.revision(),
            epoch: world.hierarchy_epoch(),
            entries,
        })
    }

    /// 由后代到根提交一次计划。撤销、重做和保存点只记录一次。
    pub fn apply_removal(&mut self, review: &Removal) -> Result<(), String> {
        if !review.current(self) || self.review_removal()?.entries != review.entries {
            return Err("Selection or branch changed. Review the deletion again.".into());
        }
        let commands = review
            .entries
            .iter()
            .rev()
            .map(|&(entity, _)| Command::Despawn { entity })
            .collect();
        self.apply_edit_plan(&self.world.plan(commands))?;
        self.select(None);
        Ok(())
    }

    pub fn delete_selected(&mut self) -> Result<(), String> {
        let review = self.review_removal()?;
        self.apply_removal(&review)
    }
}
