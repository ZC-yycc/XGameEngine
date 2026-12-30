//! 空对象、模型、子树和预制体共用提交边界，规划完成才向项目领取身份。
use xgc_base::EntityId;
use xgc_world::{
    Command, ComponentData, EntityData, GlobalTransform, MeshRenderer, Name, Plan, SceneBranch,
    Transform, World,
};

use crate::EditorState;

impl EditorState {
    /// 新建实体（Name + Transform），返回持久 ID。
    pub fn spawn_entity(&mut self, name: &str) -> Result<EntityId, String> {
        self.spawn_object(name, None)
    }

    pub(crate) fn spawn_object(
        &mut self,
        name: &str,
        model: Option<String>,
    ) -> Result<EntityId, String> {
        self.spawn_batch(|world, id| {
            let mut data = EntityData::new(id);
            data.components
                .push(ComponentData::from_component(&Name { value: name.into() }));
            data.components
                .push(ComponentData::from_component(&Transform::default()));
            if let Some(model) = model {
                data.components
                    .push(ComponentData::from_component(&GlobalTransform::default()));
                data.components
                    .push(ComponentData::from_component(&MeshRenderer { model }));
            }
            Ok((world.plan(vec![Command::Spawn { data }]), id))
        })
    }

    pub(crate) fn paste_branch(&mut self, branch: &SceneBranch) -> Result<EntityId, String> {
        self.spawn_batch(|world, first| Ok((world.plan_paste(branch, first)?, first)))
    }

    pub(super) fn spawn_batch(
        &mut self,
        build: impl FnOnce(&World, EntityId) -> Result<(Plan, EntityId), String>,
    ) -> Result<EntityId, String> {
        if self.is_playing() {
            return Err("Stop Play before creating entities".into());
        }
        let local = self.world.next_entity_id();
        let first = match &self.project {
            Some(project) => project
                .authoring_entity_id_start(local)
                .map_err(|err| err.to_string())?,
            None => local,
        };
        first
            .validate()
            .map_err(|err| format!("Cannot create entity. {err}"))?;
        let (plan, root) = build(&self.world, first)?;
        if !plan.is_valid() || plan.is_empty() {
            return Err(format!(
                "Invalid entity creation plan  {:?}",
                plan.diagnostics
            ));
        }
        if let Some(project) = &mut self.project {
            // 分组还会修改已有对象，只有连续的 Spawn 消耗项目身份。
            let mut spawned = plan.commands.iter().filter_map(|cmd| match cmd {
                Command::Spawn { data } => Some(data.id),
                _ => None,
            });
            if spawned.next() != Some(first) {
                return Err("Unexpected object ID in the creation plan.".into());
            }
            let mut last = first;
            for id in spawned {
                if last.raw().checked_add(1) != Some(id.raw()) {
                    return Err("Non-contiguous object IDs in the creation plan.".into());
                }
                last = id;
            }
            let binding = self
                .scene
                .as_deref()
                .zip(self.file.as_ref().map(|file| file.path.as_path()));
            project
                .claim_entity_ids(binding, first, last, local)
                .map_err(|err| err.to_string())?;
        }
        self.apply_edit_plan(&plan)?;
        self.select(Some(root));
        Ok(root)
    }
}
