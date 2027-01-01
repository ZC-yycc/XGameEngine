//! 只为显示到的实例读取来源。磁盘快照按来源复用，草稿差异按实例根隔离。
use crate::{authoring::SceneToken, EditorState};
use std::collections::HashMap;
use xgc_base::EntityId;
use xgc_host::prefab::{instance_overrides, load_instance_prefab, PrefabChange, ProjectPrefabs};
use xgc_world::PrefabInstance;
use xgc_world::WorldData;

struct Source {
    path: String,
    data: WorldData,
}

type Changes = HashMap<EntityId, Vec<String>>;

#[derive(Default)]
pub struct Instances {
    scene: Option<SceneToken>,
    source_epoch: u64,
    catalog: Option<Result<ProjectPrefabs, String>>,
    sources: HashMap<String, Result<Source, String>>,
    differences: HashMap<EntityId, Result<Changes, String>>,
    revision: Option<(u64, u64)>,
    columns: Vec<u64>,
}

impl EditorState {
    /// 所有层级窗口在下次取摘要时重读来源，包括之前读取失败的文件与间接变体。
    pub(crate) fn invalidate_prefab_sources(&self) {
        self.prefab_source_epoch
            .set(self.prefab_source_epoch.get().wrapping_add(1));
    }
}

pub struct Summaries<'a> {
    cache: &'a mut Instances,
    state: &'a EditorState,
}

impl Summaries<'_> {
    pub fn describe(&mut self, id: EntityId) -> Option<Description<'_>> {
        let world = self.state.world();
        let link = world.get::<PrefabInstance>(world.key(id)?)?;
        self.cache.sync_sources(self.state);
        Some(self.cache.describe(self.state, id, link))
    }
}

impl Instances {
    fn sync_sources(&mut self, state: &EditorState) {
        let epoch = state.prefab_source_epoch.get();
        if self.source_epoch != epoch {
            self.catalog = None;
            self.sources.clear();
            self.differences.clear();
            self.source_epoch = epoch;
        }
    }

    /// 一次可见区绘制只比较一次列版本，普通对象不读取磁盘。草稿变化保留文件快照。
    pub fn summaries<'a>(&'a mut self, state: &'a EditorState) -> Summaries<'a> {
        if self
            .scene
            .as_ref()
            .is_none_or(|token| token.check(state).is_err())
        {
            *self = Self {
                scene: Some(state.scene_context.clone()),
                ..Self::default()
            };
        }
        let world = state.world();
        let revision = (world.revision(), world.hierarchy_epoch());
        if self.revision != Some(revision)
            || !world
                .archetype_versions::<PrefabInstance>()
                .eq(self.columns.iter().copied())
        {
            self.differences.clear();
            self.revision = Some(revision);
            self.columns.clear();
            self.columns
                .extend(world.archetype_versions::<PrefabInstance>());
        }
        Summaries { cache: self, state }
    }

    fn source<'a>(
        catalog: &mut Option<Result<ProjectPrefabs, String>>,
        sources: &'a mut HashMap<String, Result<Source, String>>,
        state: &EditorState,
        link: &PrefabInstance,
    ) -> &'a Result<Source, String> {
        sources.entry(link.source.clone()).or_insert_with(|| {
            let registry = state.component_registry();
            let (path, data) = if let Some(root) = state.project_root() {
                let project = catalog
                    .get_or_insert_with(|| ProjectPrefabs::new(root))
                    .as_ref()
                    .map_err(Clone::clone)?;
                let (path, data) = project.load_instance(&link.source, registry)?;
                let relative = path
                    .strip_prefix(project.root())
                    .map_err(|_| "Prefab outside the project")?;
                (relative.to_string_lossy().replace('\\', "/"), data)
            } else {
                let (path, data) = load_instance_prefab(None, &link.source, registry)?;
                (crate::scene_ops::display_path(&path), data)
            };
            Ok(Source { path, data })
        })
    }

    fn describe<'a>(
        &'a mut self,
        state: &EditorState,
        id: EntityId,
        link: &PrefabInstance,
    ) -> Description<'a> {
        let source = Self::source(&mut self.catalog, &mut self.sources, state, link);
        let root = state.world().prefab_root(id);
        let mut info = Description {
            root: root.as_ref().ok().copied(),
            path: source.as_ref().ok().map(|asset| asset.path.as_str()),
            project: state.project_root().is_some(),
            ..Default::default()
        };
        match (root, source.as_ref()) {
            (_, Err(_)) => {
                info.error = Some(("Source unavailable", "Check the prefab and its metadata."))
            }
            (Err(_), _) => {
                info.error = Some(("Instance root unavailable", "Check the parent and source"))
            }
            (Ok(root), Ok(source)) if !state.is_playing() => {
                let changes = self.differences.entry(root).or_insert_with(|| {
                    let mut entries = Changes::new();
                    for change in instance_overrides(
                        state.world(),
                        &source.data,
                        root,
                        state.component_registry(),
                    )? {
                        let (member, label) = match change {
                            PrefabChange::Field {
                                source_id,
                                component,
                                path,
                                ..
                            } => (source_id, format!("{component}.{path}")),
                            PrefabChange::Component {
                                source_id,
                                component,
                                added,
                                ..
                            } => (
                                source_id,
                                format!("{} {component}", if added { "New" } else { "Removed" }),
                            ),
                            PrefabChange::Member {
                                source_id, name, ..
                            } => (source_id, format!("Remove member {name}")),
                        };
                        entries.entry(member).or_default().push(label);
                    }
                    Ok(entries)
                });
                match changes {
                    Ok(entries) => {
                        let member = EntityId::from_raw(link.source_id);
                        info.fields = entries.get(&member).map_or(&[], Vec::as_slice);
                        info.children = link.root && entries.keys().any(|key| *key != member);
                    }
                    Err(_) => {
                        info.error = Some((
                            "Cannot compare overrides",
                            "Check the instance members and source.",
                        ))
                    }
                }
            }
            _ => {}
        }
        info
    }
}

#[derive(Default)]
pub struct Description<'a> {
    pub root: Option<EntityId>,
    pub path: Option<&'a str>,
    pub project: bool,
    pub error: Option<(&'static str, &'static str)>,
    pub fields: &'a [String],
    pub children: bool,
}

impl Instances {
    /// 右键命令提交时重新验证 GUID，后续绘制复用这次核对过的快照。
    pub fn resolve_source(&mut self, state: &EditorState, id: EntityId) -> Result<String, String> {
        state.invalidate_prefab_sources();
        *self = Self {
            scene: Some(state.scene_context.clone()),
            source_epoch: state.prefab_source_epoch.get(),
            ..Self::default()
        };
        let world = state.world();
        let link = world
            .key(id)
            .and_then(|key| world.get::<PrefabInstance>(key))
            .ok_or("Object is no longer linked to a prefab")?;
        Instances::source(&mut self.catalog, &mut self.sources, state, link)
            .as_ref()
            .map(|s| s.path.clone())
            .map_err(Clone::clone)
    }
}
