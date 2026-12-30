//! 层级拖放只改变分支根。按局部值重算旧姿态，再一次性推演全部新父级。
use super::{
    global_commands, hierarchy_nodes, local_commands, propagate, set_field,
    world_to_local_position, Node,
};
use crate::{
    Command, ComponentData, GlobalTransform, Parent, Plan, PrefabInstance, Transform, UiElement,
    UiLayoutTree, World,
};
use std::collections::{BTreeMap, BTreeSet};
use xgc_base::EntityId;
use xgc_reflect::{Component, Value};

mod group;

fn change_parent(entity: EntityId, old: Option<EntityId>, target: Option<EntityId>) -> Command {
    match (old, target) {
        (_, None) => Command::RemoveComponent {
            entity,
            component: Parent::ID,
        },
        (None, Some(parent)) => Command::AddComponent {
            entity,
            component: ComponentData::from_component(&Parent { entity: parent }),
        },
        (Some(_), Some(parent)) => {
            set_field(entity, Parent::ID, "entity", Value::Entity(parent.raw()))
        }
    }
}

fn to_local(
    id: EntityId,
    current: GlobalTransform,
    parent: Option<GlobalTransform>,
) -> Result<Transform, String> {
    let Some(parent) = parent else {
        return Ok(Transform {
            position: current.position,
            rotation: current.rotation,
            scale: current.scale,
        });
    };
    if parent.scale.iter().any(|axis| axis.abs() <= f32::EPSILON) {
        return Err("Cannot move under a parent with zero scale".into());
    }
    let position = world_to_local_position(&parent, current.position, id)
        .map_err(|_| "Cannot invert the parent transform")?;
    Ok(Transform {
        position,
        rotation: parent.to_local_rotation(current.rotation),
        scale: std::array::from_fn(|axis| current.scale[axis] / parent.scale[axis]),
    })
}

pub(super) fn tops(
    nodes: &BTreeMap<EntityId, Node>,
    items: impl IntoIterator<Item = EntityId>,
) -> BTreeSet<EntityId> {
    let mut visited = BTreeSet::new();
    let mut roots = BTreeSet::new();
    for mut id in items {
        while visited.insert(id) {
            let Some(node) = nodes.get(&id) else {
                break;
            };
            if let Some(parent) = node.parent.filter(|p| nodes.contains_key(p)) {
                id = parent;
            } else {
                roots.insert(id);
                break;
            }
        }
    }
    roots
}

impl World {
    /// 根据完整父链判定最外层分支，不能用过滤后的行深度或选中顺序推断。
    pub fn selection_roots(&self, selection: &[EntityId]) -> Result<Vec<EntityId>, String> {
        self.resolve_selection_roots(selection, true)
    }

    /// 只有改父级能主动修复孤儿。复制和分组不允许携带失效的上级引用。
    pub(crate) fn resolve_selection_roots(
        &self,
        selection: &[EntityId],
        allow_orphans: bool,
    ) -> Result<Vec<EntityId>, String> {
        let picked = selection.iter().copied().collect::<BTreeSet<_>>();
        if picked.is_empty() {
            return Err("Select an object first".into());
        }
        let mut roots = Vec::new();
        let mut known = BTreeMap::new();
        for &id in &picked {
            let mut cursor = id;
            let mut path = Vec::new();
            let mut seen = BTreeSet::new();
            let top = loop {
                if let Some(&root) = known.get(&cursor) {
                    break root;
                }
                if !seen.insert(cursor) {
                    return Err(format!("Parent cycle at #{cursor}"));
                }
                let Some(key) = self.key(cursor) else {
                    // 显示树把孤立分支列为顶层。允许拖回 Scene 来修复已有的失效引用。
                    if allow_orphans && cursor != id {
                        break None;
                    }
                    return Err(format!("Missing object #{id}"));
                };
                path.push(cursor);
                let Some(parent) = self.get::<Parent>(key) else {
                    break None;
                };
                cursor = parent.entity;
            };
            let mut owner = top;
            for item in path.into_iter().rev() {
                if picked.contains(&item) && owner.is_none() {
                    owner = Some(item);
                }
                known.insert(item, owner);
            }
            if owner == Some(id) {
                roots.push(id);
            }
        }
        Ok(roots)
    }

    /// 与移动命令分离的只读计划。调用者只有在用户放下后才能提交。
    pub fn plan_reparent(
        &self,
        selection: &[EntityId],
        target: Option<EntityId>,
        viewport: [u32; 2],
    ) -> Result<Plan, String> {
        let roots = self.selection_roots(selection)?;
        let mut chain = BTreeSet::new();
        let mut next = target;
        let mut instance = false;
        let mut member = false;
        while let Some(id) = next {
            if !chain.insert(id) || roots.binary_search(&id).is_ok() {
                return Err(format!("Parent cycle at #{id}"));
            }
            let key = self
                .key(id)
                .ok_or_else(|| format!("Missing object #{id}"))?;
            if let Some(link) = self.get::<PrefabInstance>(key) {
                instance = true;
                member |= !link.root;
            }
            next = self.get::<Parent>(key).map(|p| p.entity);
        }
        let mut changes = Vec::new();
        let mut hud = Vec::new();
        let mut moving = Vec::new();
        let target_ui = target
            .and_then(|id| self.key(id))
            .is_some_and(|k| self.has::<UiElement>(k));
        for id in roots {
            let key = self.key(id).ok_or("Missing selected object")?;
            let old = self.get::<Parent>(key).map(|p| p.entity);
            if old == target {
                continue;
            }
            if let Some(link) = self.get::<PrefabInstance>(key) {
                if !link.root {
                    return Err("Move the prefab root instead of a linked member".into());
                }
            }
            if member {
                return Err("Attach objects to the prefab root instead of a linked member".into());
            }
            if let Some(element) = self.get::<UiElement>(key) {
                if target.is_some() && !target_ui {
                    return Err("Move HUD elements to a HUD parent or Scene".into());
                }
                hud.push((id, element));
            } else if target_ui {
                return Err("Move 3D objects to a 3D parent or Scene".into());
            }
            changes.push(change_parent(id, old, target));
            moving.push(id);
        }
        if moving.is_empty() {
            return Ok(self.plan(changes));
        }
        if instance && self.contains_instance(&moving) {
            return Err("Cannot nest a prefab instance inside another instance".into());
        }
        if !hud.is_empty() {
            let size = viewport.map(|n| n as f32);
            let mut tree = UiLayoutTree::default();
            tree.resolve(self, size);
            let parent = target
                .and_then(|id| tree.get(id))
                .map_or([0., 0., size[0], size[1]], |l| l.rect);
            for (id, element) in hud {
                let old = tree
                    .parent_rect(id)
                    .ok_or("Cannot resolve the old HUD parent")?;
                for (field, anchor, offset) in [
                    ("offset_min", element.anchor_min, element.offset_min),
                    ("offset_max", element.anchor_max, element.offset_max),
                ] {
                    let new: [f32; 2] = std::array::from_fn(|i| {
                        offset[i] + (old[i] - parent[i]) + anchor[i] * (old[i + 2] - parent[i + 2])
                    });
                    if new != offset {
                        if !super::finite(&new) {
                            return Err("HUD offset out of range".into());
                        }
                        changes.push(set_field(
                            id,
                            UiElement::ID,
                            field,
                            Value::Vec2(new.map(f64::from)),
                        ));
                    }
                }
            }
        }
        self.reparent_transforms(&moving, target, &mut changes, None)?;
        let plan = self.plan(changes);
        if !plan.is_valid() {
            return Err("Cannot apply the complete hierarchy change".into());
        }
        Ok(plan)
    }

    // 普通容器也可能包着实例。沿每条父链最多走一次，避免只检查拖动的行。
    fn contains_instance(&self, moving: &[EntityId]) -> bool {
        let mut visited = BTreeSet::new();
        for (mut id, key) in self.entity_keys() {
            if !self.has::<PrefabInstance>(key) {
                continue;
            }
            while visited.insert(id) {
                if moving.binary_search(&id).is_ok() {
                    return true;
                }
                let Some(parent) = self.key(id).and_then(|k| self.get::<Parent>(k)) else {
                    break;
                };
                id = parent.entity;
            }
        }
        false
    }

    fn reparent_transforms(
        &self,
        moving: &[EntityId],
        target: Option<EntityId>,
        changes: &mut Vec<Command>,
        new_group: Option<EntityId>,
    ) -> Result<(), String> {
        let mut nodes = hierarchy_nodes(self);
        let involved = || moving.iter().copied().chain(target);
        let mut added = BTreeSet::new();
        let parents: BTreeSet<_> = self
            .entity_keys()
            .filter_map(|(_, k)| self.get::<Parent>(k).map(|p| p.entity))
            .collect();
        if new_group.is_some_and(|id| self.key(id).is_some() || parents.contains(&id)) {
            return Err("Group ID is already in use.".into());
        }
        for id in involved() {
            let key = self.key(id).ok_or("Missing object")?;
            let Some(local) = self.get::<Transform>(key).copied() else {
                if self.has::<UiElement>(key) && !nodes.contains_key(&id) {
                    continue;
                }
                return Err(format!("Add core.transform to #{id} first"));
            };
            // 新建空物体只有局部姿态。已有父链或后代时不能静默激活从未参与传播的关系。
            if let std::collections::btree_map::Entry::Vacant(slot) = nodes.entry(id) {
                if self.has::<Parent>(key) || parents.contains(&id) {
                    return Err(format!("Add core.global_transform to #{id} first"));
                }
                added.insert(id);
                slot.insert(Node {
                    local,
                    parent: None,
                    global: GlobalTransform::from_local(&local),
                });
            }
        }
        let before = propagate(&nodes, tops(&nodes, involved()))
            .map_err(|_| "Invalid current world transform")?;
        let parent = match new_group {
            Some(id) => Some(group::insert(
                id,
                target,
                moving,
                &before.globals,
                &mut nodes,
                changes,
            )?),
            None => target.and_then(|id| before.globals.get(&id).copied()),
        };
        for &id in moving {
            let Some(node) = nodes.get_mut(&id) else {
                continue;
            };
            let current = before
                .globals
                .get(&id)
                .ok_or("Cannot resolve the old parent chain")?;
            let local = to_local(id, *current, parent)?;
            if !super::finite(&local.position)
                || !super::finite(&local.scale)
                || !super::finite(&local.rotation)
            {
                return Err("Local transform out of range".into());
            }
            changes.extend(local_commands(id, &node.local, &local));
            node.local = local;
            node.parent = new_group.or(target);
        }
        let after = propagate(&nodes, tops(&nodes, involved()))
            .map_err(|_| "New world transform out of range")?;
        for id in after.order {
            let pose = after.globals[&id];
            if added.contains(&id) {
                changes.push(Command::AddComponent {
                    entity: id,
                    component: ComponentData::from_component(&pose),
                });
            } else {
                global_commands(changes, id, nodes[&id].global, pose);
            }
        }
        Ok(())
    }
}
