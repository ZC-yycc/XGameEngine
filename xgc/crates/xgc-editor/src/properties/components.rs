//! 组件选择和写入使用同一份注册表。持续多帧的输入不能凭对象编号认领新世界。
use super::{Context, EditorState, EntityId};
use xgc_reflect::Component;
use xgc_world::{ComponentId, Parent, PrefabInstance};

#[derive(Clone)]
pub(crate) struct Target {
    context: Context,
    pub(crate) entity: EntityId,
}

impl Target {
    pub(crate) fn capture(state: &EditorState, entity: EntityId) -> Self {
        Self {
            context: Context::capture(state),
            entity,
        }
    }

    pub(crate) fn current(&self, state: &EditorState) -> bool {
        self.context.current(state)
            && state.inspected() == Some(self.entity)
            && state.world().key(self.entity).is_some()
    }

    pub(super) fn check(&self, state: &EditorState) -> Result<(), String> {
        if state.is_playing() {
            return Err("Read-only during Play".into());
        }
        if !self.current(state) {
            return Err("Inspector target changed. Start again.".into());
        }
        Ok(())
    }

    pub(crate) fn add(&self, state: &mut EditorState, name: &str) -> Result<(), String> {
        self.check(state)?;
        if let Some(reason) = managed(name) {
            return Err(reason.into());
        }
        state.add_component(self.entity, name)
    }

    pub(crate) fn remove(
        &self,
        state: &mut EditorState,
        id: u32,
        size: [u32; 2],
    ) -> Result<(), String> {
        self.check(state)?;
        match ComponentId(id) {
            PrefabInstance::ID => Err("Use Prefabs to edit this instance".into()),
            // 拆父级和层级拖放共用保持世界位姿的计划，锁定时不能改选当前对象。
            Parent::ID => state
                .reparent(&[self.entity], None, size)
                .and_then(|changed| {
                    changed
                        .then_some(())
                        .ok_or_else(|| "No parent to remove".into())
                }),
            _ => state.remove_component(self.entity, id),
        }
    }
}

fn managed(name: &str) -> Option<&'static str> {
    match name {
        Parent::NAME => Some("Drag the object onto its parent in Hierarchy"),
        PrefabInstance::NAME => Some("Use Prefabs to place an instance"),
        _ => None,
    }
}

pub(crate) struct Choice {
    pub(crate) name: String,
    pub(crate) present: bool,
}

impl Choice {
    pub(crate) fn help(&self) -> Option<&'static str> {
        managed(&self.name).or(self.present.then_some("Already added"))
    }
}

pub(crate) struct Catalog {
    pub(crate) target: Target,
    entries: Vec<Choice>,
}

impl Catalog {
    pub(crate) fn open(state: &EditorState, entity: EntityId) -> Self {
        let key = state.world().key(entity);
        let mut entries: Vec<_> = state
            .component_registry()
            .schema()
            .types
            .into_iter()
            .map(|schema| Choice {
                name: schema.name,
                present: key
                    .is_some_and(|key| state.world().has_component(key, ComponentId(schema.id))),
            })
            .collect();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Self {
            target: Target::capture(state, entity),
            entries,
        }
    }

    /// 回车不能跳过已有项或受管项，避免模糊命中时误加相邻组件。
    pub(crate) fn search(&self, query: &str) -> (Vec<&Choice>, Option<&str>) {
        let q = query.trim().to_lowercase();
        let rows: Vec<_> = self
            .entries
            .iter()
            .filter(|row| q.is_empty() || row.name.to_lowercase().contains(&q))
            .collect();
        let enter = match rows.as_slice() {
            [row] if !q.is_empty() && row.help().is_none() => Some(row.name.as_str()),
            _ => None,
        };
        (rows, enter)
    }
}
