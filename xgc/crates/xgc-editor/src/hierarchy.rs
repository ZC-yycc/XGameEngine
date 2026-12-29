//! 完整树的遍历顺序也是复制、聚焦和删除的分支边界。折叠和筛选只投影可见行。
use crate::EditorState;
use std::collections::{HashMap, HashSet};
use xgc_base::EntityId;
use xgc_world::{Command, Name, Parent, World};

pub(crate) fn branch(rows: &[(EntityId, usize, bool)], root: EntityId) -> Vec<EntityId> {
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

#[derive(PartialEq)]
pub(crate) struct Removal {
    root: EntityId,
    revision: u64,
    epoch: u64,
    pub(crate) entries: Vec<(EntityId, String)>,
}

impl Removal {
    pub(crate) fn current(&self, state: &EditorState) -> bool {
        !state.is_playing()
            && state.selected() == Some(self.root)
            && self.revision == state.world().revision()
            && self.epoch == state.world().hierarchy_epoch()
    }
}

impl EditorState {
    pub(crate) fn review_removal(&self) -> Result<Removal, String> {
        if self.is_playing() {
            return Err("Stop Play before deleting entities".into());
        }
        let root = self.selected().ok_or("No entity selected")?;
        let world = self.world();
        let mut cursor = root;
        let mut ancestors = HashSet::new();
        // 显示层对环路有兜底，删除时不能据此猜哪一项是根。
        while let Some(key) = world.key(cursor) {
            if !ancestors.insert(cursor) {
                return Err(format!(
                    "Cannot delete #{root}. Fix the parent cycle at #{cursor} first."
                ));
            }
            let Some(parent) = world.get::<Parent>(key) else {
                break;
            };
            cursor = parent.entity;
        }
        let mut rows = Vec::new();
        rebuild(&mut rows, world);
        let entries = branch(&rows, root)
            .into_iter()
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
            return Err(format!("Entity {root} does not exist"));
        }
        Ok(Removal {
            root,
            revision: world.revision(),
            epoch: world.hierarchy_epoch(),
            entries,
        })
    }

    /// 由后代到根提交一次计划。撤销、重做和保存点只记录一次。
    pub(crate) fn apply_removal(&mut self, review: &Removal) -> Result<(), String> {
        if !review.current(self) || self.review_removal()? != *review {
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
        self.apply_removal(&self.review_removal()?)
    }
}
