//! 固定步预览只消费编辑世界的数据副本，宿主与派生缓存每次重新构建。

use std::path::{Path, PathBuf};

use serde_json::{json, Value as Json};
use xgc_base::{plugin_metadata::NativePluginDeclaration, scene_catalog::SceneFile, EntityId};
use xgc_host::{asset_paths, native::NativePluginTrust, project_input_map, ScriptedRunner};
use xgc_sim::Simulation;
use xgc_store::ProjectSession;
use xgc_world::{World, WorldData};

use crate::{query::FieldRef, required_str, required_u64, Agent};

pub(super) const MAX_FRAMES: u64 = 300;
pub(super) const MAX_WATCHES: usize = 16;
pub(super) const MIN_DT: f64 = 1.0 / 240.0;
pub(super) const MAX_DT: f64 = 1.0;
/// CLI 启动时固定项目命名空间。两个来自 RPC 的路径即使一致，也不能替代启动者授权。
pub(super) struct NativePreview<'trust> {
    manifest: PathBuf,
    trust: NativePluginTrust<'trust>,
}

impl<'trust> NativePreview<'trust> {
    pub(super) fn new(project: &ProjectSession, trust: NativePluginTrust<'trust>) -> Self {
        Self {
            manifest: project.manifest_path().to_owned(),
            trust,
        }
    }

    fn authorize(
        permission: Option<&Self>,
        project: &ProjectSession,
    ) -> Result<NativePluginTrust<'trust>, String> {
        let trust = permission.map_or_else(NativePluginTrust::default, |context| context.trust);
        trust
            .check(&project.manifest().native_plugins)
            .map_err(|err| format!("Agent 预览 native_plugins 授权失败：{err}"))?;
        if permission.is_none_or(|context| project.manifest_path() != context.manifest) {
            return Err("native_plugins 预览必须使用启动项目的规范清单".into());
        }
        Ok(trust)
    }
}

/// 显式记录的起点和逐帧观察。连接只保留最近一次成功记录。
pub(super) struct RecordedPreview {
    id: String,
    initial: WorldData,
    dt: Option<f32>,
    project: Option<RecordedProject>,
    hashes: Vec<u64>,
    watch: Vec<Watch>,
}

struct RecordedProject {
    manifest: PathBuf,
    scene: Option<SceneStart>,
    native_plugins: Vec<NativePluginDeclaration>,
}

struct SceneStart {
    file: SceneFile,
    current: String,
    next_entity_id: u64,
}

impl SceneStart {
    fn new(project: &ProjectSession, file: &SceneFile) -> Self {
        let manifest = project.manifest();
        let current = if file.world == project.entry_scene() {
            manifest.scene_catalog.entry_scene.clone()
        } else {
            file.scene.clone()
        };
        Self {
            file: file.clone(),
            current,
            next_entity_id: manifest.next_entity_id,
        }
    }
}

pub(super) fn run(agent: &mut Agent, params: &Json) -> Result<Json, String> {
    let params = params
        .as_object()
        .ok_or_else(|| "sim.run 参数必须是包含 frames 的对象".to_string())?;
    if let Some(key) = params.keys().find(|key| {
        !matches!(
            key.as_str(),
            "frames" | "dt" | "project" | "watch" | "record"
        )
    }) {
        return Err(format!("sim.run 不支持参数 {key}"));
    }
    let frames = params
        .get("frames")
        .and_then(Json::as_u64)
        .filter(|&frames| frames <= MAX_FRAMES)
        .ok_or_else(|| format!("frames 必须是 0 到 {MAX_FRAMES} 之间的整数"))?;
    let dt = params.get("dt").map(parse_dt).transpose()?;
    let project = params.get("project").map(parse_project).transpose()?;
    let record = match params.get("record") {
        Some(value) => value.as_bool().ok_or("record 必须是布尔值")?,
        None => false,
    };
    let samples = frames as usize + 1;
    let mut watch = parse_watch(agent, params.get("watch"), samples)?;
    let project = project.map(open_project).transpose()?;
    let scene = preview_scene(agent, project.as_ref())?;
    let initial = agent.world().world_data();
    let mut preview = Preview::new(
        &initial,
        dt,
        project.as_ref(),
        scene.as_ref(),
        agent.native_preview.as_ref(),
    )?;
    let mut hashes = Vec::with_capacity(samples);
    for frame in 0..=frames {
        hashes.push(preview.frame_hash(frame)?);
        for watch in &mut watch {
            let value = watch.read(preview.world())?;
            watch.values.push(value);
        }
    }
    let checkpoints: Vec<_> = hashes
        .iter()
        .enumerate()
        .map(|(frame, hash)| json!({"frame": frame, "state_hash": format!("{hash:016x}")}))
        .collect();
    let observations: Vec<_> = watch.iter().map(Watch::json).collect();
    let mut result =
        json!({"frames_run": frames, "state_hash": checkpoints[frames as usize]["state_hash"]});
    result["checkpoints"] = Json::Array(checkpoints);
    result["watch"] = Json::Array(observations);
    if record {
        let id = format!("tr-{}", agent.next_trace);
        agent.next_trace = agent.next_trace.checked_add(1).ok_or("记录编号已用尽")?;
        result["trace_id"] = json!(id);
        agent.recorded_preview = Some(RecordedPreview {
            id,
            initial,
            dt,
            project: project.map(|project| RecordedProject {
                manifest: project.manifest_path().to_owned(),
                scene,
                native_plugins: project.manifest().native_plugins.clone(),
            }),
            hashes,
            watch,
        });
    }
    Ok(result)
}

pub(super) fn replay(agent: &Agent, params: &Json) -> Result<Json, String> {
    let id = required_str(params, "trace_id")?;
    if params.as_object().is_some_and(|params| params.len() != 1) {
        return Err("sim.replay 只接受 trace_id 参数".into());
    }
    let trace = agent
        .recorded_preview
        .as_ref()
        .filter(|trace| trace.id == id)
        .ok_or_else(|| format!("当前连接找不到记录 {id}"))?;
    let (project, scene) = if let Some(record) = &trace.project {
        let project = open_project(&record.manifest)?;
        if !project.matches_manifest_path(&record.manifest) {
            return Err(format!(
                "记录的项目清单路径已变：{}",
                record.manifest.display()
            ));
        }
        if record.native_plugins != project.manifest().native_plugins {
            return Err("记录的 native_plugins 声明已变，无法按原插件回放".into());
        }
        if let Some(scene) = &record.scene {
            let catalog = &project.manifest().scene_catalog;
            if catalog.find_world(&scene.file.world) != Some(&scene.file) {
                return Err(format!("记录的起始场景登记已变：{}", scene.file.scene));
            }
        }
        (Some(project), record.scene.as_ref())
    } else {
        (None, None)
    };
    let mut preview = Preview::new(
        &trace.initial,
        trace.dt,
        project.as_ref(),
        scene,
        agent.native_preview.as_ref(),
    )?;
    for (frame, &expected_hash) in trace.hashes.iter().enumerate() {
        let actual_hash = preview.frame_hash(frame as u64)?;
        if actual_hash == expected_hash {
            continue;
        }
        let mut diff = Vec::new();
        for watch in &trace.watch {
            let actual = watch.read(preview.world())?;
            let expected = &watch.values[frame];
            if &actual != expected {
                diff.push(json!({"id": watch.id, "path": watch.field.label, "expected": expected, "actual": actual}));
            }
        }
        return Ok(json!({
            "trace_id": id, "matched": false, "frames_run": frame,
            "first_divergence": {"frame": frame, "expected_hash": format!("{expected_hash:016x}"),
                                 "actual_hash": format!("{actual_hash:016x}"), "watch": diff}
        }));
    }
    Ok(json!({
        "trace_id": id, "matched": true, "frames_run": trace.hashes.len() - 1, "first_divergence": null
    }))
}

fn parse_dt(value: &Json) -> Result<f32, String> {
    value
        .as_f64()
        .filter(|dt| (MIN_DT..=MAX_DT).contains(dt))
        .map(|dt| dt as f32)
        .ok_or_else(|| "dt 必须是 1/240 到 1 之间的有限秒数".to_string())
}

fn parse_project(value: &Json) -> Result<&Path, String> {
    value
        .as_str()
        .filter(|path| !path.trim().is_empty())
        .map(Path::new)
        .ok_or_else(|| "project 必须是非空项目目录或 project.xgc 路径".to_string())
}

fn open_project(path: &Path) -> Result<ProjectSession, String> {
    ProjectSession::open(path).map_err(|err| format!("project {} 打不开：{err}", path.display()))
}

fn preview_scene(
    agent: &Agent<'_>,
    project: Option<&ProjectSession>,
) -> Result<Option<SceneStart>, String> {
    let binding = agent.project_scene();
    // world.restore 保留目录以便编辑字段，但不继承原生执行入口，即使快照没有插件实体。
    if binding.is_none() && agent.registry.f32_schemas().next().is_some() {
        return Err("native_plugins 预览需要重新加载已登记场景".into());
    }
    let scene = match (project, binding) {
        (Some(project), Some(binding)) => binding
            .preview_scene(project)?
            .map(|file| SceneStart::new(project, file)),
        _ => None,
    };
    let author_plugins = binding.map_or(&[][..], |binding| binding.native_plugins());
    let preview_plugins = project.map_or(&[][..], |project| {
        project.manifest().native_plugins.as_slice()
    });
    // 仅普通 Lua 预览可借另一个项目的资产。原生行为须使用草稿所属的项目组件目录。
    if !author_plugins.is_empty() || !preview_plugins.is_empty() {
        if scene.is_none() {
            return Err("native_plugins 预览必须显式指定当前登记场景所属的项目".into());
        }
        if author_plugins != preview_plugins {
            return Err("native_plugins 声明已变；请重新加载登记场景".into());
        }
    }
    Ok(scene)
}

enum Preview {
    Systems(Box<Simulation>),
    Project(Box<ScriptedRunner>),
}

impl Preview {
    fn new(
        initial: &WorldData,
        dt: Option<f32>,
        project: Option<&ProjectSession>,
        scene: Option<&SceneStart>,
        permission: Option<&NativePreview<'_>>,
    ) -> Result<Self, String> {
        let native_trust = match project {
            Some(project) if !project.manifest().native_plugins.is_empty() => {
                if scene.is_none() {
                    return Err("native_plugins 预览需要已登记的起始场景".into());
                }
                Some(NativePreview::authorize(permission, project)?)
            }
            _ => None,
        };
        let mut world = project.map_or_else(World::new, |project| {
            project.project_components().create_world()
        });
        world
            .restore_world_data(initial)
            .map_err(|err| format!("无法创建预览世界：{err}"))?;
        if let Some(project) = project {
            world.set_collision_layers(&project.manifest().layers);
        }
        let simulation = match dt {
            Some(dt) => Simulation::with_fixed_dt(world, dt),
            None => Simulation::new(world),
        };
        let Some(project) = project else {
            // 无项目时连脚本宿主也不创建，场景中的相对引用不会读到工作目录。
            return Ok(Self::Systems(Box::new(simulation)));
        };
        if native_trust.is_some() {
            // 预览不采样设备，但坏输入不能在 DLL 初始化后才发现。
            project_input_map(project)?;
        }
        let assets = asset_paths(Some(project.root()), &project.manifest().search_paths);
        let (mut runner, _) = ScriptedRunner::with_simulation(simulation, assets);
        runner.set_user_data(xgc_store::UserData::local(
            xgc_store::DataScope::Automation,
            Some(&project.manifest().game_id),
            project.root(),
        ));
        if let Some(scene) = scene {
            // 重放从记录的水位分配临时 ID，避免后来作者领号改变已有记录。
            let source = project.clone();
            runner.set_scene_source(
                project.manifest().scene_catalog.clone(),
                scene.current.clone(),
                scene.next_entity_id,
                move |file| {
                    source
                        .load_scene(&file.world)
                        .map_err(|err| err.to_string())
                },
            );
        }
        if let Some(trust) = native_trust {
            // 直到起点、授权和输入均通过，才在装载边界复核全部插件文件。
            trust.attach_project(&mut runner, project)?;
        }
        Ok(Self::Project(Box::new(runner)))
    }

    fn world(&self) -> &World {
        match self {
            Self::Systems(simulation) => simulation.world(),
            Self::Project(runner) => runner.world(),
        }
    }

    fn frame_hash(&mut self, frame: u64) -> Result<u64, String> {
        if frame > 0 {
            match self {
                Self::Systems(simulation) => simulation
                    .advance_with(Vec::new(), |_| {})
                    .map_err(|err| format!("预览步进失败：{err:?}")),
                Self::Project(runner) => runner.step(),
            }?;
        }
        Ok(self.world().state_hash())
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        if let Self::Project(runner) = self {
            // 成功、步进失败和回放分歧都用预览世界的最后状态完成原生生命周期。
            runner.retire_native_behaviors();
        }
    }
}

struct Watch {
    id: EntityId,
    field: FieldRef,
    values: Vec<Json>,
}

impl Watch {
    fn read(&self, world: &World) -> Result<Json, String> {
        self.field
            .read(world, self.id, |value| serde_json::to_value(value))
            .transpose()
            .map(|value| value.unwrap_or(Json::Null))
            .map_err(|err| format!("watch {} 序列化失败：{err}", self.field.label))
    }

    fn json(&self) -> Json {
        json!({"id": self.id, "path": self.field.label, "values": self.values})
    }
}

fn parse_watch(agent: &Agent, watch: Option<&Json>, samples: usize) -> Result<Vec<Watch>, String> {
    let Some(watch) = watch else {
        return Ok(Vec::new());
    };
    let items = watch
        .as_array()
        .filter(|items| items.len() <= MAX_WATCHES)
        .ok_or_else(|| format!("watch 必须是最多 {MAX_WATCHES} 项的数组"))?;
    items
        .iter()
        .map(|item| {
            let object = item
                .as_object()
                .ok_or_else(|| "watch 条目必须是包含 id 和 path 的对象".to_string())?;
            if let Some(key) = object
                .keys()
                .find(|key| !matches!(key.as_str(), "id" | "path"))
            {
                return Err(format!("watch 条目不支持字段 {key}"));
            }
            let id = EntityId::from_raw(required_u64(item, "id")?);
            id.validate()
                .map_err(|err| format!("watch id 无效：{err}"))?;
            Ok(Watch {
                id,
                field: agent.resolve_field(required_str(item, "path")?)?,
                values: Vec::with_capacity(samples),
            })
        })
        .collect()
}
