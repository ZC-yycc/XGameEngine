//! 普通三维容器也走改父级的世界姿态计算。只暂存新节点，无需复制整座世界来制作计划。
use super::{
    change_parent, BTreeMap, BTreeSet, Command, ComponentData, EntityId, GlobalTransform, Node,
    Parent, Plan, PrefabInstance, Transform, UiElement, World,
};
use crate::{EntityData, Name};

impl World {
    /// 兄弟分支留在共同父级下。不同父级的分支移至场景根的新组内。
    pub fn plan_group(&self, selection: &[EntityId], group: EntityId) -> Result<Plan, String> {
        let roots = self.resolve_selection_roots(selection, false)?;
        let mut changes = Vec::with_capacity(roots.len() + 1);
        let mut parents = BTreeSet::new();
        let mut verified = BTreeSet::new();
        for &id in &roots {
            let key = self.key(id).ok_or("Missing group member.")?;
            if self
                .get::<PrefabInstance>(key)
                .is_some_and(|link| !link.root)
            {
                return Err("Select the prefab root to group this instance.".into());
            }
            if self.has::<UiElement>(key) {
                return Err("Use a HUD parent for UI elements.".into());
            }
            let old = self.get::<Parent>(key).map(|p| p.entity);
            let mut next = old;
            while let Some(parent) = next {
                if !verified.insert(parent) {
                    break;
                }
                let key = self
                    .key(parent)
                    .ok_or("Repair missing parents before grouping.")?;
                if !self.has::<GlobalTransform>(key)
                    || !self.has::<Transform>(key)
                    || self.has::<UiElement>(key)
                {
                    return Err(format!("Check the 3D transforms on parent #{parent}."));
                }
                if self.get::<PrefabInstance>(key).is_some_and(|p| !p.root) {
                    return Err("Select the prefab root before grouping.".into());
                }
                next = self.get::<Parent>(key).map(|p| p.entity);
            }
            parents.insert(old);
            changes.push(change_parent(id, old, Some(group)));
        }
        let parent = if parents.len() == 1 {
            parents.pop_first().flatten()
        } else {
            None
        };
        if parent
            .and_then(|id| self.key(id))
            .is_some_and(|k| self.has::<PrefabInstance>(k))
            && self.contains_instance(&roots)
        {
            return Err("Cannot nest prefab instances.".into());
        }
        self.reparent_transforms(&roots, parent, &mut changes, Some(group))?;
        let plan = self.plan(changes);
        if !plan.is_valid() {
            return Err("Cannot create a group for this selection.".into());
        }
        Ok(plan)
    }
}

pub(super) fn insert(
    group: EntityId,
    parent: Option<EntityId>,
    roots: &[EntityId],
    globals: &BTreeMap<EntityId, GlobalTransform>,
    nodes: &mut BTreeMap<EntityId, Node>,
    changes: &mut Vec<Command>,
) -> Result<GlobalTransform, String> {
    // 同父时在该局部空间取平均，组的旋转与缩放为单位值，避免对有旋转的父级做二次分解。
    let position = std::array::from_fn(|axis| {
        let sum = roots
            .iter()
            .map(|id| {
                (if parent.is_some() {
                    nodes[id].local.position[axis]
                } else {
                    globals[id].position[axis]
                }) as f64
            })
            .sum::<f64>();
        (sum / roots.len() as f64) as f32
    });
    let local = Transform {
        position,
        ..Default::default()
    };
    let global = match parent {
        Some(id) => GlobalTransform::compose(&globals[&id], &local),
        None => GlobalTransform::from_local(&local),
    };
    if !super::super::finite(&global.position) {
        return Err("Group center out of range.".into());
    }
    let mut data = EntityData::new(group);
    data.components.extend([
        ComponentData::from_component(&Name {
            value: "Group".into(),
        }),
        ComponentData::from_component(&local),
        ComponentData::from_component(&global),
    ]);
    if let Some(entity) = parent {
        data.components
            .push(ComponentData::from_component(&Parent { entity }));
    }
    changes.insert(0, Command::Spawn { data });
    nodes.insert(
        group,
        Node {
            parent,
            local,
            global,
        },
    );
    Ok(global)
}
