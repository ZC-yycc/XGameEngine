//! 只复制当前场景的分支。来源标记里的编号属于资产，不能当作场景引用重写。
use super::{
    field_revert::remap_references, find_root, local_ids, read_component, rebuild_globals, Command,
    Component, ComponentData, EntityData, EntityId, GlobalTransform, Parent, Plan, PrefabInstance,
    Transform, World,
};
use std::collections::{BTreeMap, BTreeSet};

pub struct SceneBranch {
    items: Vec<EntityData>,
    roots: Vec<usize>,
}

impl SceneBranch {
    /// 只借用剪贴板快照，供编辑器检查仍可能粘贴的组件引用。
    pub fn entities(&self) -> &[EntityData] {
        &self.items
    }

    /// 整批连续分配身份。仅在 plan_paste 校验范围且提交成功后用于显示新的根选择。
    pub fn pasted_roots(&self, first: EntityId) -> Vec<EntityId> {
        self.roots
            .iter()
            .map(|&offset| EntityId::from_raw(first.raw() + offset as u64))
            .collect()
    }
}

impl World {
    /// 多棵子树必须共享一份身份映射，避免跨分支的实体引用仍然指向原件。
    pub fn copy_branches(
        &self,
        branches: &[Vec<EntityId>],
        keep_parents: bool,
    ) -> Result<SceneBranch, String> {
        let mut snapshot = SceneBranch {
            items: Vec::new(),
            roots: Vec::new(),
        };
        let mut seen = BTreeSet::new();
        let roots = branches
            .iter()
            .filter_map(|group| group.first().copied())
            .collect::<Vec<_>>();
        if self.resolve_selection_roots(&roots, false)?.len() != branches.len() {
            return Err("Overlapping or empty scene branches.".into());
        }
        for group in branches {
            if !group.iter().all(|&id| seen.insert(id)) {
                return Err("Overlapping scene branches.".into());
            }
            snapshot.roots.push(snapshot.items.len());
            snapshot
                .items
                .extend(self.capture_branch(group, keep_parents)?);
        }
        Ok(snapshot)
    }
    /// ids 来自完整层级遍历，第一项为复制根。普通粘贴移至场景根，原位复制保留父节点。
    fn capture_branch(
        &self,
        ids: &[EntityId],
        keep_parents: bool,
    ) -> Result<Vec<EntityData>, String> {
        let &root = ids.first().ok_or("没有可复制的对象")?;
        let mut included = BTreeSet::new();
        let mut items = Vec::with_capacity(ids.len());
        for &id in ids {
            let key = self.key(id).ok_or_else(|| format!("对象 #{id} 已不存在"))?;
            let parent = self.get::<Parent>(key).map(|p| p.entity);
            if (id != root && !parent.is_some_and(|p| included.contains(&p)))
                || !included.insert(id)
            {
                return Err(format!("对象 #{id} 不在同一分支或重复"));
            }
            let mut data = self.entity_data(id).ok_or("无法读取对象")?;
            if self.has::<PrefabInstance>(key) && !included.contains(&find_root(self, id)?.0) {
                data.components
                    .retain(|c| c.component != PrefabInstance::ID);
            }
            items.push(data);
        }

        // 切断原父级之前，按编辑世界的父链合成实际姿态，避免沿用失效的派生字段。
        if let Some(parent) = self.get::<Parent>(self.key(root).unwrap()) {
            if included.contains(&parent.entity) {
                return Err("复制分支的父级存在循环".into());
            }
            if keep_parents {
                return Ok(items);
            }
            // 与打开场景一致，组织节点没有世界姿态时，叶子可能只有一份有效的世界值。
            // 先保存它再脱离父级，不能从不存在的局部值推算出原点。
            let independent = ids.len() == 1
                && !self.has::<Transform>(self.key(root).unwrap())
                && !self.has::<GlobalTransform>(self.key(parent.entity).ok_or("Missing parent.")?);
            rebuild_globals(&mut items, Some(self), &[], independent.then_some(root))?;
            let root = &mut items[0];
            root.components.retain(|c| c.component != Parent::ID);
            if let Some(global) = root
                .components
                .iter()
                .find(|c| c.component == GlobalTransform::ID)
            {
                let pose = read_component::<GlobalTransform>(global)?;
                root.components.retain(|c| c.component != Transform::ID);
                root.components
                    .push(ComponentData::from_component(&Transform {
                        position: pose.position,
                        rotation: pose.rotation,
                        scale: pose.scale,
                    }));
            }
        }
        Ok(items)
    }

    /// 只读构造连续 Spawn。外部引用必须仍在当前场景，失效时拒绝整批粘贴。
    pub fn plan_paste(&self, branch: &SceneBranch, first: EntityId) -> Result<Plan, String> {
        let range = local_ids(first, branch.items.len())?;
        let mapping: BTreeMap<_, _> = branch
            .items
            .iter()
            .zip(range)
            .map(|(item, raw)| (item.id, EntityId::from_raw(raw)))
            .collect();
        let mut commands = Vec::with_capacity(branch.items.len());
        for mut data in branch.items.iter().cloned() {
            data.id = mapping[&data.id];
            data.revision = 0;
            for component in &mut data.components {
                if component.component == PrefabInstance::ID {
                    continue;
                }
                for (_, value) in &mut component.fields {
                    remap_references(value, &|id| {
                        if let Some(&mapped) = mapping.get(&id) {
                            Ok(mapped)
                        } else if self.key(id).is_some() {
                            Ok(id)
                        } else {
                            Err(format!("引用的对象 #{id} 已不存在，请重新复制"))
                        }
                    })?;
                }
            }
            commands.push(Command::Spawn { data });
        }
        Ok(self.plan(commands))
    }
}
