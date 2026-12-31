//! 空对象、模型、子树和预制体共用提交边界，规划完成才向项目领取身份。
use xgc_base::EntityId;
use xgc_world::{
    Command, ComponentData, EntityData, GlobalTransform, MeshRenderer, Name, Plan, SceneBranch,
    Transform, World,
};

use crate::{
    resource_ops::{selection::Candidate, Binding, Library},
    EditorState,
};
use std::sync::Arc;
use xgc_reflect::{Component, Value};

#[cfg(test)]
mod tests;

/// 重新加载相同文件时，路径、实体编号和内容都可能相同。仅接受原编辑世界的草稿。
#[derive(Clone, Default)]
pub(super) struct SceneToken(Arc<()>);

impl SceneToken {
    pub(crate) fn check(&self, state: &EditorState) -> Result<(), &'static str> {
        if !Arc::ptr_eq(&self.0, &state.scene_context.0) {
            return Err("Scene changed. Start again.");
        }
        Ok(())
    }
}

pub(crate) struct Clipboard {
    scene: SceneToken,
    branch: SceneBranch,
}

fn validate_name(name: &str) -> Result<(), &'static str> {
    if name.trim().is_empty() {
        return Err("Enter a non-empty name");
    }
    if name.chars().any(char::is_control) {
        return Err("Remove control characters");
    }
    Ok(())
}

pub(crate) struct Rename {
    scene: SceneToken,
    pub(crate) id: EntityId,
    before: Option<String>,
    pub(crate) text: String,
}

impl Rename {
    pub(crate) fn begin(state: &EditorState, id: EntityId) -> Option<Self> {
        if state.is_playing() {
            return None;
        }
        let key = state.world().key(id)?;
        let before = state
            .world()
            .get::<Name>(key)
            .map(|name| name.value.clone());
        Some(Self {
            scene: state.scene_context.clone(),
            id,
            text: before.clone().unwrap_or_default(),
            before,
        })
    }

    pub(crate) fn apply(&self, state: &mut crate::EditorState) -> Result<(), &'static str> {
        if state.is_playing() {
            return Err("Stop Play before renaming");
        }
        self.scene.check(state)?;
        validate_name(&self.text)?;
        let key = state
            .world()
            .key(self.id)
            .ok_or("Object no longer exists")?;
        let current = state
            .world()
            .get::<Name>(key)
            .map(|name| name.value.as_str());
        if current != self.before.as_deref() {
            return Err("Name changed. Cancel and retry.");
        }
        if current == Some(&self.text) {
            return Ok(());
        }
        // 新增名称与初始值必须是同一条命令。撤销后原来没有 Name 的对象仍然无名。
        let command = if current.is_some() {
            Command::SetField {
                entity: self.id,
                component: Name::ID,
                field: "value".into(),
                value: Value::String(self.text.clone()),
            }
        } else {
            Command::AddComponent {
                entity: self.id,
                component: ComponentData::from_component(&Name {
                    value: self.text.clone(),
                }),
            }
        };
        let plan = state.world().plan(vec![command]);
        state
            .apply_edit_plan(&plan)
            .map_err(|_| "Cannot apply this name")
    }
}

pub(crate) fn model_name(path: &str) -> &str {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("Model")
}

pub(crate) struct ObjectDraft {
    scene: SceneToken,
    pub(crate) name: String,
}

impl ObjectDraft {
    pub(crate) fn begin(state: &EditorState) -> Self {
        Self {
            scene: state.scene_context.clone(),
            name: String::new(),
        }
    }

    pub(crate) fn check(&self, state: &EditorState) -> Result<(), String> {
        if state.is_playing() {
            return Err("Read-only during Play".into());
        }
        self.scene.check(state).map_err(str::to_owned)
    }

    pub(crate) fn create_empty(&self, state: &mut EditorState) -> Result<EntityId, String> {
        self.check(state)?;
        state.spawn_entity(self.name.trim())
    }

    pub(crate) fn create_model(
        &self,
        state: &mut EditorState,
        library: &Library,
        candidate: &Candidate,
    ) -> Result<EntityId, String> {
        self.check(state)?;
        let name = if self.name.trim().is_empty() {
            model_name(candidate.path())
        } else {
            self.name.trim()
        };
        let reference = candidate.verified(state, library, Binding::Model)?;
        state.spawn_object(name, Some(reference))
    }
}

impl EditorState {
    /// 新建实体（Name + Transform），返回持久 ID。
    pub fn spawn_entity(&mut self, name: &str) -> Result<EntityId, String> {
        self.spawn_object(name, None)
    }

    fn spawn_object(&mut self, name: &str, model: Option<String>) -> Result<EntityId, String> {
        validate_name(name)?;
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

    pub(crate) fn copy_branch(&self, ids: &[EntityId]) -> Result<Clipboard, String> {
        if self.is_playing() {
            return Err("Stop Play before copying objects".into());
        }
        Ok(Clipboard {
            scene: self.scene_context.clone(),
            branch: self
                .world
                .copy_branch(ids)
                .map_err(|_| "Cannot copy this branch")?,
        })
    }

    pub(crate) fn paste_branch(&mut self, clipboard: &Clipboard) -> Result<EntityId, String> {
        clipboard.scene.check(self)?;
        self.spawn_batch(|world, first| {
            Ok((
                world
                    .plan_paste(&clipboard.branch, first)
                    .map_err(|_| "Cannot paste this branch. Copy it again.")?,
                first,
            ))
        })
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
            // 三个规划入口均按原始顺序提交连续的 Spawn，范围溢出在规划时拒绝。
            let last = EntityId::from_raw(first.raw() + (plan.len() - 1) as u64);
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
