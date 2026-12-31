//! 空对象、模型、子树和预制体共用提交边界，规划完成才向项目领取身份。
use xgc_base::{EntityId, EntityKey};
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
    pub fn check(&self, state: &EditorState) -> Result<(), &'static str> {
        if !Arc::ptr_eq(&self.0, &state.scene_context.0) {
            return Err("Scene changed. Start again.");
        }
        Ok(())
    }
}

pub struct Clipboard {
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

/// 草稿由编辑会话持有。迟到的输入、确认和取消只认发起它们的那次改名。
#[derive(Clone)]
pub struct Rename(Arc<NameTarget>);

struct NameTarget {
    id: EntityId,
    key: EntityKey,
    before: Option<String>,
}

impl Rename {
    pub fn begin(state: &mut EditorState, id: EntityId) -> Result<Self, &'static str> {
        state.ensure_name_ready()?;
        if state.is_playing() {
            return Err("Stop Play before renaming");
        }
        let key = state.world().key(id).ok_or("Object no longer exists")?;
        let before = state
            .world()
            .get::<Name>(key)
            .map(|name| name.value.clone());
        let text = before.clone().unwrap_or_default();
        let draft = Self(Arc::new(NameTarget { id, key, before }));
        state.views.interrupt_row_clicks();
        state.rename = Some((draft.clone(), text));
        Ok(draft)
    }

    pub fn id(&self) -> EntityId {
        self.0.id
    }

    fn buffer<'a>(&self, state: &'a mut EditorState) -> Result<&'a mut String, &'static str> {
        state
            .rename
            .as_mut()
            .filter(|(owner, _)| Arc::ptr_eq(&owner.0, &self.0))
            .map(|(_, text)| text)
            .ok_or("This name draft is no longer active.")
    }

    fn target(&self, state: &EditorState) -> Result<EntityKey, &'static str> {
        if state.is_playing() || state.world().key(self.id()) != Some(self.0.key) {
            return Err("Object no longer exists. Cancel the name draft.");
        }
        Ok(self.0.key)
    }

    /// 显式找回时展开原行，普通选中、查找与改名互不改写目标。
    pub fn reveal(&self, state: &mut EditorState) -> Result<(), &'static str> {
        self.buffer(state)?;
        self.target(state)?;
        state.reveal_object(Some(self.id()));
        Ok(())
    }

    pub fn edit(
        &self,
        state: &mut EditorState,
        text: impl Into<String>,
    ) -> Result<(), &'static str> {
        *self.buffer(state)? = text.into();
        Ok(())
    }

    pub fn cancel(&self, state: &mut EditorState) -> Result<(), &'static str> {
        self.buffer(state)?;
        state.rename = None;
        Ok(())
    }

    /// 一个输入批次结束后再确认，读取最后一次编辑。失败保留全文供修正。
    pub fn apply(&self, state: &mut EditorState) -> Result<(), &'static str> {
        let key = self.target(state)?;
        let current = state
            .world()
            .get::<Name>(key)
            .map(|name| name.value.as_str());
        if current != self.0.before.as_deref() {
            return Err("Name changed. Cancel and retry.");
        }
        let text = self.buffer(state)?.as_str();
        validate_name(text)?;
        if self.0.before.as_deref() != Some(text) {
            // 新增名称和初始值只写一笔，撤销后恢复没有 Name 的对象。
            let command = if self.0.before.is_some() {
                Command::SetField {
                    entity: self.id(),
                    component: Name::ID,
                    field: "value".into(),
                    value: Value::String(text.to_owned()),
                }
            } else {
                Command::AddComponent {
                    entity: self.id(),
                    component: ComponentData::from_component(&Name {
                        value: text.to_owned(),
                    }),
                }
            };
            let plan = state.world().plan(vec![command]);
            state
                .apply_edit_plan(&plan)
                .map_err(|_| "Cannot apply this name")?;
        }
        state.rename = None;
        Ok(())
    }
}

impl EditorState {
    pub fn pending_rename(&self) -> Option<(&Rename, &str)> {
        self.rename
            .as_ref()
            .map(|(owner, text)| (owner, text.as_str()))
    }

    /// 即使场景本身干净，未提交的名称也必须在关闭、切换或写盘前单独处理。
    pub fn ensure_name_ready(&self) -> Result<(), &'static str> {
        if self.rename.is_some() {
            return Err("Apply or cancel the name draft first.");
        }
        Ok(())
    }
}

pub fn model_name(path: &str) -> &str {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("Model")
}

pub struct ObjectDraft {
    scene: Option<SceneToken>,
    pub(crate) name: String,
}

impl ObjectDraft {
    pub fn begin(state: &EditorState) -> Self {
        Self {
            scene: (!state.is_playing()).then(|| state.scene_context.clone()),
            name: String::new(),
        }
    }

    pub fn check(&self, state: &EditorState) -> Result<(), &'static str> {
        if state.is_playing() {
            return Err("Read-only during Play");
        }
        self.scene
            .as_ref()
            .ok_or("Start a new object draft.")?
            .check(state)?;
        state.ensure_name_ready()
    }

    pub fn create_empty(&mut self, state: &mut EditorState) -> Result<EntityId, String> {
        self.submit(state, None)
    }

    /// 仅在创建成功后收回这次提交资格。无效名称与预览仍可修改，不提前领号。
    pub(crate) fn submit(
        &mut self,
        state: &mut EditorState,
        model: Option<(&Library, &Candidate)>,
    ) -> Result<EntityId, String> {
        self.check(state)?;
        let mut name = self.name.trim();
        let reference = if let Some((library, candidate)) = model {
            if name.is_empty() {
                name = model_name(candidate.path());
            }
            Some(candidate.verified(state, library, Binding::Model)?)
        } else {
            None
        };
        let object = state.spawn_object(name, reference)?;
        self.scene = None;
        state.reveal_object(Some(object));
        Ok(object)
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

    pub fn copy_branch(&self, ids: &[EntityId]) -> Result<Clipboard, String> {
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

    pub fn paste_branch(&mut self, clipboard: &Clipboard) -> Result<EntityId, String> {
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
        self.ensure_name_ready()?;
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
