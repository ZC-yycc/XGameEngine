//! 场景从项目加载后，编辑身份与磁盘基准一起绑定到会话。

use std::path::{Path, PathBuf};

use serde_json::{json, Value as Json};
use xgc_base::{plugin_metadata::NativePluginDeclaration, scene_catalog::SceneFile, EntityId};
use xgc_host::prefab::{load_instance_prefab, ProjectPrefabs};
use xgc_reflect::ComponentId;
use xgc_store::{
    create_snapshot, load_world_with_bytes, project::matches_snapshot_location,
    save_snapshot_if_unchanged, ProjectSession,
};
use xgc_world::{builtin_registry, Command, Component, Plan, PrefabInstance, World};

use crate::{finite_vec3, required_str, required_u64, Agent};

/// 字段还原的预览依据。只保留目标成员，提交时重新沿资产链解析，避免一直持有整份预制体。
pub(super) struct FieldRevert {
    entity: EntityId,
    component: ComponentId,
    member: PrefabInstance,
    file: PathBuf,
    address: xgc_world::PrefabFieldMatch,
    model: Option<xgc_host::authoring::ModelReview>,
    plan: Plan,
}

impl FieldRevert {
    fn read(
        agent: &Agent<'_>,
        entity: EntityId,
        component: ComponentId,
        field: &str,
    ) -> Result<Self, String> {
        let member = agent
            .world
            .key(entity)
            .and_then(|key| agent.world.get::<PrefabInstance>(key))
            .ok_or_else(|| format!("实体 {entity} 没有预制体来源"))?;
        let scene = agent.project_scene();
        let project = scene
            .map(|s| ProjectPrefabs::new(s.session.root()))
            .transpose()?;
        let (file, prefab) = match &project {
            Some(p) => p.load_instance(&member.source, &agent.registry)?,
            None => load_instance_prefab(None, &member.source, &agent.registry)?,
        };
        let (plan, mut fields) = agent.world.plan_prefab_field_reverts(
            &[(entity, &prefab)],
            component,
            field,
            &agent.registry,
        )?;
        let address = fields.remove(&entity).ok_or("缺少字段来源")?;
        // 只验证本次实际还原的模型。旧值可以损坏，空网格表示清空引用。
        let is_model = (component == xgc_world::MeshRenderer::ID && address.local == "model")
            || (address.source_lod.is_some() && address.local.ends_with(".model"));
        let model = if is_model {
            let raw = plan
                .commands
                .iter()
                .find_map(|cmd| match cmd {
                    Command::SetField {
                        entity: id,
                        field,
                        value,
                        ..
                    } if *id == entity && *field == address.local => Some(value),
                    _ => None,
                })
                .unwrap_or(&address.current)
                .as_string()
                .ok_or("模型引用应为字符串")?;
            if raw.is_empty() {
                None
            } else {
                let paths = scene.map_or(&[][..], |s| s.session.manifest().search_paths.as_slice());
                Some(
                    xgc_host::authoring::ModelReview::read(project.as_ref(), paths, raw).map_err(
                        |err| format!("无法还原来源模型 {raw}，请核对资源及其依赖。{err}"),
                    )?,
                )
            }
        } else {
            None
        };
        Ok(Self {
            entity,
            component,
            member: member.clone(),
            file,
            address,
            model,
            plan,
        })
    }

    pub(super) fn checked(self, agent: &Agent<'_>) -> Result<Plan, String> {
        let current = Self::read(agent, self.entity, self.component, &self.address.local)
            .map_err(|e| format!("字段来源复核失败，请重新预览：{e}"))?;
        if self.file != current.file
            || self.member != current.member
            || self.address != current.address
            || self.model != current.model
            || self.plan.commands != current.plan.commands
            || self.plan.base_revision != current.plan.base_revision
        {
            return Err("预制体来源或实例已变化，请重新预览字段".into());
        }
        Ok(self.plan)
    }
}

pub(super) enum SceneDocument {
    Registered(Box<ProjectScene>),
    Standalone { path: PathBuf, bytes: Vec<u8> },
}

impl SceneDocument {
    pub(super) fn project(&self) -> Option<&ProjectScene> {
        match self {
            Self::Registered(scene) => Some(scene),
            Self::Standalone { .. } => None,
        }
    }

    pub(super) fn baseline(&self) -> (&Path, &[u8]) {
        match self {
            Self::Registered(scene) => (&scene.path, &scene.bytes),
            Self::Standalone { path, bytes } => (path, bytes),
        }
    }

    pub(super) fn set_baseline(&mut self, updated: Vec<u8>) {
        match self {
            Self::Registered(scene) => scene.bytes = updated,
            Self::Standalone { bytes, .. } => *bytes = updated,
        }
    }
}

pub(super) struct ProjectScene {
    pub(super) session: ProjectSession,
    pub(super) scene: String,
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
}

impl ProjectScene {
    pub(super) fn native_plugins(&self) -> &[NativePluginDeclaration] {
        &self.session.manifest().native_plugins
    }

    pub(super) fn preview_scene<'a>(
        &self,
        project: &'a ProjectSession,
    ) -> Result<Option<&'a SceneFile>, String> {
        let path = project.manifest_path();
        let same_project =
            if self.native_plugins().is_empty() && project.manifest().native_plugins.is_empty() {
                self.session.matches_manifest_path(path)
            } else {
                // 这里决定原生执行入口，不把可能启用了区分大小写的目录视为同一项目。
                self.session.manifest_path() == path
            };
        if !same_project {
            return Ok(None);
        }
        project
            .scene_file_at(&self.path)
            .map(|file| file.filter(|file| file.world == self.scene))
            .map_err(|err| err.to_string())
    }
}

impl Agent<'_> {
    pub(super) fn project_scene(&self) -> Option<&ProjectScene> {
        self.document.as_ref().and_then(SceneDocument::project)
    }

    pub(super) fn plan_prefab_instantiate(&mut self, params: &Json) -> Result<Json, String> {
        let prefab = required_str(params, "prefab")?;
        let position = params
            .get("position")
            .filter(|value| !value.is_null())
            .map(|value| finite_vec3(value, "position"))
            .transpose()?;
        let binding = self.project_scene().ok_or("请先加载已登记的项目场景")?;
        let project = ProjectPrefabs::new(binding.session.root())?;
        let path = project.source_path(prefab)?;
        let (data, source) = project.load_for_instantiation(&path, &self.registry)?;
        let first = binding
            .session
            .authoring_entity_id_start(self.world.next_entity_id())
            .map_err(|err| err.to_string())?;
        let (plan, root) = self
            .world
            .plan_prefab_instantiate(&data, &source, position, first)?;
        if !plan.is_valid() {
            return Ok(self.plan_preview(&plan, None));
        }
        let mut response = self.store_plan(plan);
        response["root"] = json!(root.to_string());
        Ok(response)
    }

    pub(super) fn plan_prefab_field_revert(&mut self, params: &Json) -> Result<Json, String> {
        let entity = EntityId::from_raw(required_u64(params, "entity")?);
        let component = params
            .get("component")
            .and_then(Json::as_u64)
            .and_then(|id| u32::try_from(id).ok())
            .map(ComponentId)
            .ok_or("参数 component 必须是 u32")?;
        let field = required_str(params, "field")?;
        let review = FieldRevert::read(self, entity, component, field)?;
        if review.plan.is_empty() {
            return Ok(self.plan_preview(&review.plan, None));
        }
        let response = self.plan_preview(&review.plan, Some(self.next_plan));
        self.enqueue(crate::edit_apply::PendingPlan::Field(Box::new(review)));
        Ok(response)
    }

    pub(super) fn plan_prefab_revert(&mut self, params: &Json) -> Result<Json, String> {
        let entity = EntityId::from_raw(required_u64(params, "entity")?);
        let source = self
            .world
            .key(entity)
            .and_then(|key| self.world.get::<PrefabInstance>(key))
            .ok_or_else(|| format!("实体 {entity} 没有预制体来源"))?;
        let root = self.project_scene().map(|scene| scene.session.root());
        let (_, prefab) = load_instance_prefab(root, &source.source, &self.registry)?;
        // 预览用清单水位，提交时 edit.apply 再为 Spawn 的新成员统一领号，和实例化保持同一条边界。
        let first = match self.project_scene() {
            Some(binding) => binding
                .session
                .authoring_entity_id_start(self.world.next_entity_id())
                .map_err(|err| err.to_string())?,
            None => self.world.next_entity_id(),
        };
        let (plan, mapping, root) = self.world.plan_prefab_revert(&prefab, entity, first)?;
        if !plan.is_valid() {
            return Ok(self.plan_preview(&plan, None));
        }
        let entities: Vec<_> = mapping
            .iter()
            .map(|(source_id, entity)| {
                json!({
                    "source_id": source_id.to_string(),
                    "entity": entity.to_string(),
                })
            })
            .collect();
        let mut response = self.store_plan(plan);
        response["root"] = json!(root.to_string());
        response["entities"] = json!(entities);
        Ok(response)
    }

    pub(super) fn load(&mut self, params: &Json) -> Result<Json, String> {
        let path = Path::new(required_str(params, "path")?);
        let project = ProjectSession::containing_scene(path).map_err(|err| err.to_string())?;
        let (data, binding) = if let Some((session, scene)) = project {
            let (path, data, bytes) = session
                .load_scene_for_authoring(&scene)
                .map_err(|err| err.to_string())?;
            let binding = ProjectScene {
                session,
                scene,
                path,
                bytes,
            };
            (data, SceneDocument::Registered(Box::new(binding)))
        } else {
            let path = path.canonicalize().map_err(|err| err.to_string())?;
            let (data, bytes) = load_world_with_bytes(&path).map_err(|err| err.to_string())?;
            (data, SceneDocument::Standalone { path, bytes })
        };
        // 描述、字段寻址和实体构造使用会话校验过的同一目录，不加载 DLL。
        let (mut world, registry) = match binding.project() {
            Some(binding) => {
                let components = binding.session.project_components();
                (components.create_world(), components.registry().clone())
            }
            None => (World::new(), builtin_registry()),
        };
        world
            .restore_world_data(&data)
            .map_err(|message| format!("恢复失败：{message}"))?;
        xgc_sim::HierarchySystem::refresh_scene_globals(&mut world);
        let mut result = self.replace_edit_world(world);
        if let Some(binding) = binding.project() {
            result["next_entity_id"] = json!(binding.session.manifest().next_entity_id.to_string());
        }
        self.registry = registry;
        self.document = Some(binding);
        Ok(result)
    }

    pub(super) fn save(&mut self, params: &Json) -> Result<Json, String> {
        let path = required_str(params, "path")?;
        let target = Path::new(path);
        let data = self.world.world_data();
        match &mut self.document {
            Some(SceneDocument::Registered(binding))
                if binding
                    .session
                    .matches_scene_location(&binding.scene, &binding.path, target)
                    .map_err(|err| err.to_string())? =>
            {
                binding.bytes = binding
                    .session
                    .save_scene_if_unchanged(&binding.scene, &binding.path, &data, &binding.bytes)
                    .map_err(|err| err.to_string())?;
            }
            Some(SceneDocument::Standalone { path, bytes })
                if matches_snapshot_location(path, target).map_err(|err| err.to_string())? =>
            {
                *bytes = save_snapshot_if_unchanged(path, &data, bytes)
                    .map_err(|err| err.to_string())?;
            }
            _ => {
                // 导出不改原文档的绑定，也不替用户覆盖从未加载的文件。
                create_snapshot(target, &data).map_err(|err| err.to_string())?;
            }
        }
        Ok(json!({
            "path": path,
            "revision": data.revision,
            "entities": data.entities.len(),
        }))
    }

    pub(super) fn claim_plan_ids(&mut self, plan: &Plan) -> Result<(), String> {
        let Some(SceneDocument::Registered(binding)) = &mut self.document else {
            return Ok(());
        };
        // 只为可应用的新计划领号。Undo 与日志回放直接还原原有身份。
        if !plan.is_valid() || plan.base_revision != self.world.revision() {
            return Ok(());
        }
        let mut ids = plan.commands.iter().filter_map(|command| match command {
            Command::Spawn { data } => Some(data.id),
            _ => None,
        });
        if let Some(first) = ids.next() {
            let (first, last) = ids.fold((first, first), |(low, high), id| {
                (low.min(id), high.max(id))
            });
            binding
                .session
                .claim_entity_ids(
                    Some((&binding.scene, &binding.path)),
                    first,
                    last,
                    self.world.next_entity_id(),
                )
                .map_err(|err| err.to_string())?;
        }
        Ok(())
    }
}
