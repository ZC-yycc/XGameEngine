//! 场景从项目加载后，编辑身份与磁盘基准一起绑定到会话。

use std::path::{Path, PathBuf};

use serde_json::{json, Value as Json};
use xgc_base::{plugin_metadata::NativePluginDeclaration, scene_catalog::SceneFile, EntityId};
use xgc_host::prefab::{load_instance_prefab, ProjectPrefabs};
use xgc_reflect::ComponentId;
use xgc_store::{load_world_with_bytes, save_snapshot_with_bytes, ProjectSession};
use xgc_world::{builtin_registry, Command, Plan, PrefabInstance, World};

use crate::{finite_vec3, required_str, required_u64, Agent};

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
        let source = self
            .world
            .key(entity)
            .and_then(|key| self.world.get::<PrefabInstance>(key))
            .ok_or_else(|| format!("实体 {entity} 没有预制体来源"))?;
        let root = self.project_scene().map(|scene| scene.session.root());
        let (_, prefab) = load_instance_prefab(root, &source.source, &self.registry)?;
        let plan = self.world.plan_prefab_field_revert(
            &prefab,
            entity,
            component,
            field,
            &self.registry,
        )?;
        if plan.is_empty() {
            return Ok(self.plan_preview(&plan, None));
        }
        // 局部变换可能生成多条派生命令，不能假定第一条就是用户选定的字段。
        let values: Vec<_> = plan
            .commands
            .iter()
            .map(|command| match command {
                Command::SetField { value, .. } => json!(value),
                _ => unreachable!("字段还原只生成 SetField"),
            })
            .collect();
        let mut response = self.store_plan(plan);
        for (i, after) in values.into_iter().enumerate() {
            response["preview"][i]["after"] = after;
        }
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
        let binding = match &mut self.document {
            Some(SceneDocument::Registered(binding))
                if binding
                    .session
                    .matches_scene_location(&binding.scene, &binding.path, target)
                    .map_err(|err| err.to_string())? =>
            {
                Some(binding)
            }
            _ => None,
        };
        if let Some(binding) = binding {
            binding.bytes = binding
                .session
                .save_scene_if_unchanged(&binding.scene, &binding.path, &data, &binding.bytes)
                .map_err(|err| err.to_string())?;
        } else {
            let bytes = save_snapshot_with_bytes(target, &data).map_err(|err| err.to_string())?;
            if let Some(SceneDocument::Standalone {
                path,
                bytes: baseline,
            }) = &mut self.document
            {
                if target.canonicalize().is_ok_and(|saved| saved == *path) {
                    *baseline = bytes;
                }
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
