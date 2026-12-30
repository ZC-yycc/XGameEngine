//! 候选场景只持有静态数据。未通过全部检查前不创建脚本实例、不触发卸载钩子。
use super::{MeshCache, ScriptedRunner, WorldData};
use std::collections::{BTreeSet, VecDeque};
use xgc_base::scene_catalog::SceneCatalog;
use xgc_world::AssetKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadPhase {
    Requested,
    Preparing,
    Ready,
    Activating,
    Active,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct SceneLoad {
    pub ticket: u64,
    pub scene: String,
    pub phase: LoadPhase,
    pub checked: usize,
    pub total: usize,
    pub entities: usize,
    pub model_bytes: usize,
    pub asset: Option<String>,
    pub error: Option<&'static str>,
}

#[derive(Default)]
pub(crate) struct Stream {
    next: u64,
    failed_switches: u64,
    handoff: bool,
    activated: Option<Box<MeshCache>>,
    pending: Option<Box<Job>>,
    history: VecDeque<SceneLoad>,
}

struct Job {
    status: SceneLoad,
    data: Option<WorldData>,
    assets: Vec<Dependency>,
    meshes: MeshCache,
}

struct Dependency {
    kind: AssetKind,
    input: String,
    owner: String,
}

impl Dependency {
    fn check(&self, host: &ScriptedRunner, meshes: &mut MeshCache) -> Result<(), String> {
        let input = self.input.as_str();
        let paths = &host.assets;
        match self.kind {
            AssetKind::Model => {
                meshes
                    .get(input)
                    .map_err(|e| e.to_string())?
                    .ok_or("Missing model")?;
            }
            AssetKind::Material => {
                meshes
                    .material(input)
                    .map_err(|e| e.to_string())?
                    .ok_or("Invalid material")?;
            }
            AssetKind::Image => {
                meshes.load_ui_image(input).ok_or("Invalid image")?;
            }
            AssetKind::Script | AssetKind::Audio => {
                let path = paths.resolve(input).map_err(|e| e.to_string())?;
                let bytes = paths.read_file(&path)?;
                if self.kind == AssetKind::Script {
                    let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
                    xgc_script::check_source(input, text).map_err(|e| e.message)?;
                } else {
                    xgc_sim::decode_wav(&path, &bytes)?;
                }
            }
            AssetKind::Animation => {
                crate::read_transform_clip(paths, input)?;
            }
            AssetKind::Prefab => {
                crate::prefab::ProjectPrefabs::from_assets(paths)?
                    .load_instance(input, &host.world().registry())?;
            }
        }
        Ok(())
    }
}

impl Job {
    fn prepare(&mut self, host: &ScriptedRunner) -> Result<(), String> {
        let data = host.read_scene(&self.status.scene)?;
        host.world()
            .empty_with_same_components()
            .restore_world_data(&data)?;
        let registry = host.world().registry();
        let mut seen = BTreeSet::new();
        for e in &data.entities {
            for component in &e.components {
                let schema = registry
                    .get(component.component)
                    .ok_or("Unknown component")?;
                schema.visit_asset_references(&component.fields, |kind, field, input| {
                    if !input.is_empty() && seen.insert((kind as u8, input.to_owned())) {
                        self.assets.push(Dependency {
                            kind,
                            input: input.into(),
                            owner: format!("#{} {}.{field}", e.id, schema.name),
                        });
                    }
                });
            }
        }
        self.status.entities = data.entities.len();
        self.status.total = self.assets.len();
        self.data = Some(data);
        self.status.phase = LoadPhase::Preparing;
        self.ready_if_complete(host)
    }

    fn ready_if_complete(&mut self, host: &ScriptedRunner) -> Result<(), String> {
        if self.status.checked == self.status.total {
            if let Err(error) =
                crate::animation::transforms(&host.assets, &self.data.as_ref().unwrap().entities)
            {
                self.status.asset = None;
                self.status.error = Some("Invalid animation binding");
                return Err(error);
            }
            self.status.phase = LoadPhase::Ready;
        }
        Ok(())
    }

    fn check_next(&mut self, host: &ScriptedRunner) -> Result<(), String> {
        let dep = &self.assets[self.status.checked];
        self.status.asset = Some(format!("{}   {}", dep.owner, dep.input));
        dep.check(host, &mut self.meshes)?;
        self.status.checked += 1;
        self.status.model_bytes = self.meshes.bytes();
        Ok(())
    }

    fn advance(&mut self, host: &mut ScriptedRunner) -> Result<(), String> {
        match self.status.phase {
            LoadPhase::Requested => self.prepare(host),
            LoadPhase::Preparing => {
                self.check_next(host)?;
                self.ready_if_complete(host)
            }
            LoadPhase::Activating => {
                self.status.asset = None;
                // 等待用户确认期间可能更换工程文件，不能用老缓存证明资源仍可读。
                if host.read_scene(&self.status.scene)? != *self.data.as_ref().unwrap() {
                    self.status.error = Some("Scene changed since preparation");
                    return Err("Scene changed".into());
                }
                self.meshes = MeshCache::with_assets(host.assets.clone());
                self.status.checked = 0;
                self.install(host)
            }
            _ => Ok(()),
        }
    }

    fn install(&mut self, host: &mut ScriptedRunner) -> Result<(), String> {
        while self.status.checked < self.status.total {
            self.check_next(host)?;
        }
        self.status.asset = None;
        host.install_scene(
            &self.status.scene,
            self.data.take().unwrap(),
            &mut self.meshes,
        )?;
        if host.stream.handoff {
            // 同一重绘中可能连续切关，只交出最后一次成功激活的结果。
            let empty = MeshCache::with_assets(host.assets.clone());
            host.stream.activated = Some(Box::new(std::mem::replace(&mut self.meshes, empty)));
        }
        self.status.phase = LoadPhase::Active;
        Ok(())
    }
}

impl Stream {
    fn finish(&mut self, mut status: SceneLoad, result: &Result<(), String>) {
        if result.is_err() {
            status.phase = LoadPhase::Failed;
            status.error.get_or_insert(if status.asset.is_some() {
                "Cannot load asset"
            } else {
                "Cannot load scene"
            });
        }
        // 历史不保留世界或解码结果，取消即可释放暂存数据。
        self.history.push_front(status);
        self.history.truncate(64);
    }
}

impl ScriptedRunner {
    /// 只有确实存在视口的宿主才保留激活时解码的模型，无头仿真不额外持有缓存。
    pub fn enable_scene_mesh_handoff(&mut self) {
        self.stream.handoff = true;
    }

    pub fn take_scene_meshes(&mut self) -> Option<MeshCache> {
        self.stream.activated.take().map(|cache| *cache)
    }

    pub fn scene_catalog(&self) -> Option<&SceneCatalog> {
        self.scenes.as_ref().map(|s| s.catalog.as_ref())
    }

    pub fn scene_loads(&self) -> impl Iterator<Item = &SceneLoad> {
        self.stream
            .pending
            .iter()
            .map(|job| &job.status)
            .chain(self.stream.history.iter())
    }

    pub(crate) fn clear_pending_scene(&mut self) {
        if let Some(mut job) = self.stream.pending.take() {
            job.status.phase = LoadPhase::Cancelled;
            self.stream.finish(job.status, &Ok(()));
        }
    }

    /// 先验证登记。未登记的路径不能挤掉已就绪的请求。
    pub fn prepare_scene(&mut self, path: &str) -> Result<u64, String> {
        self.scene_catalog()
            .ok_or("No scene catalog")?
            .find_scene(path)
            .map_err(|e| e.to_string())?
            .ok_or("Scene not registered")?;
        let ticket = self
            .stream
            .next
            .checked_add(1)
            .ok_or("Scene request limit reached")?;
        self.clear_pending_scene();
        self.stream.next = ticket;
        self.stream.pending = Some(Box::new(Job {
            status: SceneLoad {
                ticket,
                scene: path.into(),
                phase: LoadPhase::Requested,
                checked: 0,
                total: 0,
                entities: 0,
                model_bytes: 0,
                asset: None,
                error: None,
            },
            data: None,
            assets: Vec::new(),
            meshes: MeshCache::with_assets(self.assets.clone()),
        }));
        Ok(ticket)
    }

    pub fn cancel_scene(&mut self, ticket: u64) -> bool {
        if self
            .stream
            .pending
            .as_ref()
            .is_some_and(|job| job.status.ticket == ticket)
        {
            self.clear_pending_scene();
            return true;
        }
        false
    }

    pub fn activate_scene(&mut self, ticket: u64) -> bool {
        let Some(job) = self.stream.pending.as_mut() else {
            return false;
        };
        if job.status.ticket != ticket || job.status.phase != LoadPhase::Ready {
            return false;
        }
        job.status.phase = LoadPhase::Activating;
        true
    }

    pub(crate) fn advance_scene_load(&mut self) {
        let Some(mut job) = self.stream.pending.take() else {
            return;
        };
        let result = job.advance(self);
        if let Err(error) = &result {
            eprintln!("scene: {}: {error}", job.status.scene);
        }
        if result.is_err() || job.status.phase == LoadPhase::Active {
            self.stream.finish(job.status, &result);
        } else {
            self.stream.pending = Some(job);
        }
    }

    /// 脚本直接切关和跨场景读档仍在请求步内完成，不额外多跑旧场景。
    pub(crate) fn switch_scene(&mut self, path: &str) -> Result<(), String> {
        // 未登记场景在领票前就会失败，回放不能只盯着异步加载历史。
        let result = self.switch_now(path);
        if result.is_err() {
            self.stream.failed_switches = self.stream.failed_switches.saturating_add(1);
        }
        result
    }

    pub fn failed_scene_switches(&self) -> u64 {
        self.stream.failed_switches
    }

    fn switch_now(&mut self, path: &str) -> Result<(), String> {
        self.prepare_scene(path)?;
        let mut job = self.stream.pending.take().unwrap();
        let result = job.prepare(self).and_then(|()| job.install(self));
        self.stream.finish(job.status, &result);
        result
    }
}
