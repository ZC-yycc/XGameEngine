//! 编辑器无头状态模型：场景打开 / 保存、实体选择、Inspector 字段、Play 快照。
//!
//! UI 层只读这里的状态并发编辑命令；这样编辑器逻辑可以脱离窗口测试。

pub mod assets_ops;
pub mod authoring;
#[cfg(windows)]
pub mod build_ops;
#[cfg(test)]
mod city;
#[cfg(test)]
mod city_bench;
#[cfg(test)]
mod fixtures;
pub mod game_view;
pub mod gizmo;
pub mod hierarchy;
mod history;
pub mod hud_ops;
pub mod native;
pub mod particle_ops;
pub mod personal;
pub mod play;
pub mod play_log;
pub mod plugin_catalog;
pub mod prefab_ops;
pub mod profiler;
pub mod properties;
pub mod resource_ops;
pub mod scene_ops;
pub mod scene_view;
#[cfg(test)]
#[path = "../../../tests/support/scratch.rs"]
mod scratch;
pub mod script_editor;
pub mod transform_ops;
#[cfg(test)]
mod ui_isolation;
pub mod workspace;
pub mod workspace_input;
pub use assets_ops::{AssetEntry, AssetKind};
pub use scene_ops::changes as scene_changes;
pub use transform_ops::snap;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use xgc_base::{EntityId, EntityKey};
use xgc_host::{FixedStepClock, ScriptedRunner};
use xgc_reflect::{Component, FieldSchema, Registry, Value};
use xgc_sim::InputMap;
use xgc_store::{
    create_snapshot, load_world_with_bytes, save_snapshot_if_unchanged, ProjectSession,
};
use xgc_world::{
    plan_transform, Camera, Command, ComponentData, ComponentId, GlobalTransform, Material,
    MeshRenderer, Name, Parent, Plan, Transform, World,
};

use history::HistoryEntry;

pub struct EntityRow {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
}

pub struct FieldRow {
    pub schema: FieldSchema,
    pub value: Value,
}

pub struct ComponentRow {
    pub id: u32,
    pub name: String,
    pub fields: Vec<FieldRow>,
}

/// 只读打开编辑器状态，供 CI 与 Agent 验证编辑器入口不依赖原生窗口。
/// 不创建窗口或项目锁文件。
pub fn headless_check(path: Option<PathBuf>) -> Result<String, String> {
    let state = match path {
        Some(path) => EditorState::open_snapshot(path)?,
        None => EditorState::demo(),
    };
    let project = state.project_name().unwrap_or("-");
    let scene_path = state
        .path()
        .map_or_else(|| "-".to_owned(), |path| path.display().to_string());
    Ok(format!(
        "entities={} state_hash={:016x} project={} scene={}",
        state.world().len(),
        state.world().state_hash(),
        project,
        scene_path,
    ))
}

/// 修订号、关卡代次和实体编号都可能重复。采样与导航必须属于同一编辑世界或同一轮试玩。
struct WorldSource {
    scene: authoring::SceneToken,
    play: Option<(Arc<()>, u64)>,
}

impl WorldSource {
    fn capture(state: &EditorState) -> Self {
        Self {
            scene: state.scene_context.clone(),
            play: state
                .play_scene_generation()
                .map(|generation| (state.edit_context.clone(), generation)),
        }
    }
    fn current(&self, state: &EditorState) -> bool {
        self.scene.check(state).is_ok()
            && match (&self.play, state.play_scene_generation()) {
                (None, None) => true,
                (Some((edit, old)), Some(now)) => {
                    *old == now && Arc::ptr_eq(edit, &state.edit_context)
                }
                _ => false,
            }
    }
}

struct PlaySession {
    last_frame: Option<std::time::Instant>,
    next_script_scan: Option<std::time::Instant>,
    scene_stepped: bool,
    inspector_pin: Option<EntityId>,
    assets: xgc_asset::AssetPaths,
    selected: Option<EntityId>,
    runner: ScriptedRunner,
    input: Option<InputMap>,
    paused: bool,
    clock: FixedStepClock,
}

struct SceneFile {
    path: PathBuf,
    /// 与编辑世界同一次加载或保存的原文，供项目保存和预制体 Apply 确认场景版本。
    bytes: Vec<u8>,
}

pub struct EditorState {
    world: World,
    /// 仅标识本次编辑上下文。修订号随撤销回退，无法区分不同历史分支或重开的场景。
    edit_context: Arc<()>,
    /// 草稿与剪贴板可跨选择存活，只有换掉编辑世界才使它们失效。
    scene_context: authoring::SceneToken,
    rename: Option<(authoring::Rename, String)>,
    placement: Box<prefab_ops::placement::Placement>,
    prefab_source_epoch: std::cell::Cell<u64>,
    prefab_review: Option<Box<prefab_ops::apply::Review>>,
    resource_picker: Option<Box<resource_ops::selection::Selection>>,
    reference_return: Option<Box<resource_ops::selection::Trail>>,
    /// 属于整个工程的操作可以跨场景保留，但重开同一路径也必须重新审核。
    project_context: Arc<()>,
    /// 同一工程内多次保存后即使入口和顺序改回原值，旧清单草稿也不能再次提交。
    catalog_revision: Arc<()>,
    opened_project: Option<Box<scene_ops::project::Opened>>,
    project_copy: Option<Box<scene_ops::copy::Session>>,
    leave: scene_ops::draft::Session,
    views: scene_ops::views::Session,
    /// 单世界没有项目声明，只有独立组件目录。
    registry: Registry,
    file: Option<SceneFile>,
    /// 从项目打开时才有；保存仍写当前场景文件。
    project: Option<ProjectSession>,
    /// 当前场景在 `project.xgc` 里的登记名；单场景打开时为 None。
    scene: Option<String>,
    selected: Option<EntityId>,
    group: Vec<EntityId>,
    inspector_pin: Option<EntityId>,
    play: Option<PlaySession>,
    play_log: play_log::PlayLog,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    /// 保存点在当前历史分支的步数。被新分支覆盖或被历史上限裁掉时为 None。
    saved_at: Option<usize>,
    checkpoint_pending: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new(World::new())
    }
}

impl EditorState {
    pub fn new(world: World) -> Self {
        Self {
            edit_context: Arc::new(()),
            scene_context: authoring::SceneToken::default(),
            rename: None,
            placement: Box::default(),
            prefab_source_epoch: Default::default(),
            prefab_review: None,
            resource_picker: None,
            reference_return: None,
            project_context: Arc::new(()),
            catalog_revision: Arc::new(()),
            opened_project: None,
            project_copy: None,
            leave: Default::default(),
            views: Default::default(),
            registry: world.registry(),
            world,
            file: None,
            project: None,
            scene: None,
            selected: None,
            group: Vec::new(),
            inspector_pin: None,
            saved_at: Some(0),
            checkpoint_pending: false,
            play: None,
            play_log: Default::default(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// 最小可见场景：一台相机 + 一个 quad，便于空编辑器直接看到视口内容。
    pub fn demo() -> Self {
        let mut world = World::new();
        let camera_transform = Transform {
            position: [0.0, 0.0, 5.0],
            ..Default::default()
        };
        world.spawn((
            Name {
                value: "camera".to_string(),
            },
            Camera::default(),
            camera_transform,
            GlobalTransform::from_local(&camera_transform),
        ));
        let transform = Transform {
            scale: [2.0, 2.0, 2.0],
            ..Default::default()
        };
        world.spawn((
            transform,
            GlobalTransform::from_local(&transform),
            MeshRenderer {
                model: "builtin://quad".to_string(),
            },
            Material {
                base_color: [0.3, 0.7, 1.0, 1.0],
                roughness: 0.5,
                roughness_override: true,
                ..Material::default()
            },
        ));
        Self::new(world)
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::load(path.as_ref(), true)
    }

    /// 截图和无头检查只读现存字节，作者入口才取得项目锁、恢复事务。
    pub fn open_snapshot(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::load(path.as_ref(), false)
    }

    fn load(path: &Path, authoring: bool) -> Result<Self, String> {
        let is_project = path.is_dir()
            || path
                .file_name()
                .is_some_and(|name| name == std::ffi::OsStr::new("project.xgc"));
        let binding = if is_project {
            let session =
                ProjectSession::open(path).map_err(|err| format!("Cannot read project. {err}"))?;
            let scene = session.entry_scene().to_owned();
            Some((session, scene))
        } else {
            ProjectSession::containing_scene(path)
                .map_err(|err| format!("Cannot read parent project. {err}"))?
        };
        let (scene_path, data, bytes) = if let Some((session, scene)) = &binding {
            let loaded = if authoring {
                session.load_scene_for_authoring(scene)
            } else {
                session.canonical_scene_path(scene).and_then(|path| {
                    let (data, bytes) = load_world_with_bytes(&path)?;
                    Ok((path, data, bytes))
                })
            };
            loaded.map_err(|err| {
                if is_project {
                    format!("Cannot read startup scene. {err}")
                } else {
                    format!("Cannot read scene. {err}")
                }
            })?
        } else {
            let (data, bytes) =
                load_world_with_bytes(path).map_err(|err| format!("Cannot read world. {err}"))?;
            (path.to_path_buf(), data, bytes)
        };
        let mut world = binding.as_ref().map_or_else(World::new, |(session, _)| {
            session.project_components().create_world()
        });
        world
            .restore_world_data(&data)
            .map_err(|err| format!("Cannot restore world. {err}"))?;
        xgc_sim::HierarchySystem::refresh_scene_globals(&mut world);
        let mut state = Self::new(world);
        state.file = Some(SceneFile {
            path: scene_path,
            bytes,
        });
        if let Some((session, scene)) = binding {
            state.opened_project = Some(Box::new(scene_ops::project::Opened {
                location: scene_ops::project::Location::read(
                    session.manifest_path(),
                    session.manifest().name.clone(),
                ),
                replaced: None,
            }));
            state.project = Some(session);
            state.scene = Some(scene);
        }
        Ok(state)
    }

    pub fn path(&self) -> Option<&Path> {
        self.file.as_ref().map(|file| file.path.as_path())
    }

    /// 项目名；单场景打开时为 None。
    pub fn project_name(&self) -> Option<&str> {
        self.project
            .as_ref()
            .map(|session| session.manifest().name.as_str())
    }

    /// 项目根；单场景打开时为 None。视口与 Play 从这里找项目资产。
    pub fn project_root(&self) -> Option<&Path> {
        self.project.as_ref().map(ProjectSession::root)
    }

    pub fn is_dirty(&self) -> bool {
        self.saved_at != Some(self.undo.len())
    }

    pub fn is_playing(&self) -> bool {
        self.play.is_some()
    }

    /// 供画布与属性手势使用。预览只写入独立世界。
    fn preview_world(&self) -> Result<World, String> {
        let source = self.world();
        let mut preview = source.empty_with_same_components();
        // 实体快照不含场景环境。拖动和试按必须使用同一份实际灯光。
        preview.restore_snapshot(&source.snapshot())?;
        preview.set_environment(source.environment().clone());
        Ok(preview)
    }

    pub fn world(&self) -> &World {
        match &self.play {
            Some(session) => session.runner.world(),
            None => &self.world,
        }
    }

    /// Play 帧的粒子四边形；编辑态没有运行时时钟，因此为空。
    pub fn particle_quads(&self) -> &[xgc_world::ParticleQuad] {
        self.play
            .as_ref()
            .map_or(&[], |session| session.runner.particle_quads())
    }

    fn invalidate_previews(&mut self) {
        // 只有尚未结束的预览持有同一标识时才分配新标识，不必逐帧比较世界快照。
        Arc::make_mut(&mut self.edit_context);
    }

    /// 独占借用可绕过命令直接写组件，取得借用即视为一次编辑。只读调用用 world()。
    pub fn world_mut(&mut self) -> Option<&mut World> {
        if self.play.is_some() {
            None
        } else {
            self.invalidate_previews();
            if let Some(before) = self.prepare_untracked_edit() {
                self.record_undo(before);
            }
            self.views.invalidate_hierarchy();
            Some(&mut self.world)
        }
    }

    pub fn selected(&self) -> Option<EntityId> {
        match &self.play {
            Some(session) => session.selected,
            None => self.selected,
        }
    }

    pub fn select(&mut self, id: Option<EntityId>) {
        match &mut self.play {
            Some(session) => session.selected = id,
            None => {
                if self.selected != id || !self.group.is_empty() {
                    self.invalidate_previews();
                }
                self.group.clear();
                self.selected = id;
            }
        }
    }

    /// 多选期间没有单个可写目标，既有单对象命令不能静默修改其中一项。
    pub fn group(&self) -> &[EntityId] {
        if self.play.is_some() || self.selected.is_some() {
            &[]
        } else {
            &self.group
        }
    }

    pub fn select_many(&mut self, items: Vec<EntityId>) {
        if self.is_playing() {
            return;
        }
        if items.len() < 2 {
            self.select(items.first().copied());
        } else {
            self.invalidate_previews();
            self.selected = None;
            self.group = items;
        }
    }

    pub fn selection(&self) -> Vec<EntityId> {
        self.selected()
            .map_or_else(|| self.group().to_vec(), |id| vec![id])
    }

    fn component_registry(&self) -> &Registry {
        match &self.project {
            Some(project) => project.project_components().registry(),
            None => &self.registry,
        }
    }

    pub fn component_names(&self) -> Vec<String> {
        self.component_registry()
            .schema()
            .types
            .iter()
            .map(|ty| ty.name.clone())
            .collect()
    }

    pub fn add_component(&mut self, entity: EntityId, name: &str) -> Result<(), String> {
        if self.play.is_some() {
            return Err("Stop Play before adding components".to_string());
        }
        let schema = self
            .component_registry()
            .by_name(name)
            .ok_or_else(|| format!("Unknown component  {name}"))?;
        let component = ComponentData {
            component: ComponentId(schema.id),
            fields: schema
                .fields
                .iter()
                .map(|field| (field.name.clone(), field.default.clone()))
                .collect(),
        };
        self.apply_command(Command::AddComponent { entity, component })?;
        if name == GlobalTransform::NAME {
            // 刚添加的世界变换还是默认原点。按场景打开时的规则重算父链，
            // 让视口、拾取和重做立即使用真实位置，仍然只占一次结构编辑历史。
            xgc_sim::HierarchySystem::refresh_scene_globals(&mut self.world);
        }
        Ok(())
    }

    pub fn remove_component(&mut self, entity: EntityId, component: u32) -> Result<(), String> {
        if self.play.is_some() {
            return Err("Stop Play before removing components".to_string());
        }
        self.apply_command(Command::RemoveComponent {
            entity,
            component: ComponentId(component),
        })
    }

    fn apply_command(&mut self, command: Command) -> Result<(), String> {
        let plan = self.world.plan(vec![command]);
        self.apply_edit_plan(&plan)
    }

    fn apply_plan(&mut self, plan: &Plan) -> Result<(), String> {
        if !plan.is_valid() {
            return Err(format!("Invalid command plan  {:?}", plan.diagnostics));
        }
        self.world
            .apply(plan)
            .map_err(|diagnostics| format!("Command failed  {diagnostics:?}"))?;
        Ok(())
    }

    pub fn entities(&self) -> Vec<EntityRow> {
        let mut keys = Vec::new();
        self.collect_entity_keys(&mut keys);
        keys.into_iter()
            .map(|(id, key)| self.entity_row(id, key))
            .collect()
    }

    fn collect_entity_keys(&self, keys: &mut Vec<(EntityId, EntityKey)>) {
        let world = self.world();
        // 每帧从当前世界取句柄，防止换场景、撤销和 Play 切换后沿用旧句柄。
        keys.clear();
        keys.reserve(world.len());
        keys.extend(world.entity_keys());
        keys.sort_unstable_by_key(|&(id, _)| id);
    }

    fn entity_row(&self, id: EntityId, key: EntityKey) -> EntityRow {
        let world = self.world();
        EntityRow {
            id,
            name: world
                .get::<Name>(key)
                .map_or_else(|| format!("#{id}"), |name| name.value.clone()),
            parent: world.get::<Parent>(key).map(|parent| parent.entity),
        }
    }

    /// 锁定属于当前世界。目标消失时保留原编号等待撤销，不回退到可能同名的新选择。
    pub fn inspector_pin(&self) -> Option<EntityId> {
        self.play
            .as_ref()
            .map_or(self.inspector_pin, |session| session.inspector_pin)
    }

    pub fn inspected(&self) -> Option<EntityId> {
        self.inspector_pin().or_else(|| self.selected())
    }

    pub fn toggle_inspector_pin(&mut self) {
        let next = if self.inspector_pin().is_some() {
            None
        } else {
            self.selected()
        };
        if let Some(session) = &mut self.play {
            session.inspector_pin = next;
        } else {
            self.inspector_pin = next;
        }
    }

    pub fn inspector(&self) -> Vec<ComponentRow> {
        let Some(id) = self.inspected() else {
            return Vec::new();
        };
        self.inspector_for(id)
    }

    fn inspector_for(&self, id: EntityId) -> Vec<ComponentRow> {
        self.inspector_rows(self.world(), id)
    }

    fn inspector_rows(&self, world: &World, id: EntityId) -> Vec<ComponentRow> {
        let Some(data) = world.entity_data(id) else {
            return Vec::new();
        };
        let registry = self.component_registry();
        let mut rows = Vec::new();
        for component in &data.components {
            let Some(schema) = registry.get(component.component) else {
                continue;
            };
            let builtin = properties::plugins::Source::find(self, schema.id).is_none();
            let fields = schema
                .fields
                .iter()
                .map(|field| {
                    let value = component
                        .fields
                        .iter()
                        .find(|(name, _)| name == &field.name)
                        .map(|(_, value)| value.clone())
                        .unwrap_or_else(|| field.default.clone());
                    let mut schema = field.clone();
                    if builtin {
                        properties::help::prepare(&mut schema);
                    }
                    FieldRow { schema, value }
                })
                .collect();
            rows.push(ComponentRow {
                id: schema.id,
                name: schema.name.clone(),
                fields,
            });
        }
        rows.sort_by_key(|row| row.id);
        rows
    }

    pub fn edit_field(
        &mut self,
        entity: EntityId,
        component: u32,
        field: &str,
        value: Value,
    ) -> Result<(), String> {
        let plan = self.field_plan(entity, component, field, value)?;
        self.apply_edit_plan(&plan)
    }

    fn field_plan(
        &self,
        entity: EntityId,
        component: u32,
        field: &str,
        value: Value,
    ) -> Result<Plan, String> {
        if self.play.is_some() {
            return Err("Stop Play before editing".to_string());
        }
        // Transform 的 position / rotation / scale 不是单字段覆盖：改局部值后父链与子树
        // 的 GlobalTransform 必须一起重算，否则视口与无头 edit.plan 各说各话。走共享计划，
        // 撤销仍由 apply_edit_plan 统一入栈（多命令变换会记成整世界快照）。
        if ComponentId(component) == Transform::ID {
            if let Some(intent) =
                xgc_world::TransformIntent::from_local_field(entity, field, &value)
            {
                return Ok(self.world.plan(plan_transform(self.world(), &intent)?));
            }
        }
        Ok(self.world.plan(vec![Command::SetField {
            entity,
            component: ComponentId(component),
            field: field.to_string(),
            value,
        }]))
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.ensure_name_ready()?;
        if self.play.is_some() {
            return Err("Stop Play before saving".to_string());
        }
        if self.scene.is_some() {
            self.check_scene_binding(None)?;
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| "No scene path selected".to_string())?;
        let data = self.world.world_data();
        file.bytes = match (&self.project, &self.scene) {
            (Some(project), Some(scene)) => {
                project.save_scene_if_unchanged(scene, &file.path, &data, &file.bytes)
            }
            _ => save_snapshot_if_unchanged(&file.path, &data, &file.bytes),
        }
        .map_err(|err| format!("Save failed. {err}"))?;
        self.mark_saved();
        Ok(())
    }

    pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        self.ensure_name_ready()?;
        if self.play.is_some() {
            return Err("Stop Play before saving".to_string());
        }
        let path = path.as_ref();
        if let (Some(project), Some(scene), Some(file)) = (&self.project, &self.scene, &self.file) {
            if project
                .matches_scene_location(scene, &file.path, path)
                .map_err(|err| format!("Save failed. {err}"))?
            {
                return self.save();
            }
        }
        if self.path() == Some(path) {
            return self.save();
        }
        self.ensure_resources_ready()?;
        let bytes = create_snapshot(path, &self.world.world_data())
            .map_err(|err| format!("Save failed. {err}"))?;
        self.file = Some(SceneFile {
            path: path.to_path_buf(),
            bytes,
        });
        self.scene = None;
        self.leave = Default::default();
        self.project_copy = None;
        self.mark_saved();
        Ok(())
    }
}
