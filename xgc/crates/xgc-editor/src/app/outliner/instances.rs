//! 只为显示到的实例读取来源。磁盘快照按来源复用，草稿差异按实例根隔离。
use super::{egui, EntityId, PrefabInstance};
use crate::{app::theme::*, EditorState};
use std::collections::HashMap;
use xgc_host::prefab::{instance_overrides, load_instance_prefab, PrefabChange, ProjectPrefabs};
use xgc_world::WorldData;

struct Source {
    path: String,
    data: WorldData,
}

type Changes = HashMap<EntityId, Vec<String>>;

#[derive(Default)]
pub(super) struct Instances {
    catalog: Option<Result<ProjectPrefabs, String>>,
    sources: HashMap<String, Result<Source, String>>,
    differences: HashMap<EntityId, Result<Changes, String>>,
    revision: Option<u64>,
    columns: Vec<u64>,
}

impl Instances {
    pub fn refresh(&mut self, state: &EditorState, rebuilt: bool) {
        if self.differences.is_empty()
            && self.revision.is_none()
            && state.world().count::<PrefabInstance>() == 0
        {
            return;
        }
        let world = state.world();
        if rebuilt
            || self.revision != Some(world.revision())
            || !world
                .archetype_versions::<PrefabInstance>()
                .eq(self.columns.iter().copied())
        {
            self.differences.clear();
            self.revision = Some(world.revision());
            self.columns.clear();
            self.columns
                .extend(world.archetype_versions::<PrefabInstance>());
        }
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
                (crate::app::project::display_path(&path), data)
            };
            Ok(Source { path, data })
        })
    }

    pub fn describe<'a>(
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
            (_, Err(err)) => info.error = Some(("Source unavailable", err)),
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
                    Err(err) => info.error = Some(("Cannot compare overrides", err)),
                }
            }
            _ => {}
        }
        info
    }
}

#[derive(Default)]
pub(super) struct Description<'a> {
    pub root: Option<EntityId>,
    pub path: Option<&'a str>,
    pub project: bool,
    error: Option<(&'static str, &'a str)>,
    fields: &'a [String],
    children: bool,
}

impl Description<'_> {
    pub fn marker(&self) -> Option<(Icon, egui::Color32)> {
        if self.error.is_some() {
            Some((Icon::Warning, GOLD))
        } else if self.children || !self.fields.is_empty() {
            Some((Icon::Edit, BLUE))
        } else {
            None
        }
    }

    pub fn show(&self, ui: &mut egui::Ui, hover: bool) {
        ui.set_max_width(if hover { 310. } else { 224. });
        if let Some(root) = self.root {
            ui.colored_label(MUTED, format!("Instance root #{root}"));
        }
        if let Some(path) = self.path {
            ui.add(egui::Label::new(path).wrap());
        }
        if let Some((label, error)) = self.error {
            ui.colored_label(GOLD, label);
            if hover {
                ui.add(egui::Label::new(error).wrap());
            }
        }
        if self.children {
            ui.label("Child overrides");
        }
        if !self.fields.is_empty() {
            ui.colored_label(MUTED, format!("Overrides  {}", self.fields.len()));
            for field in self.fields.iter().take(3) {
                ui.add(egui::Label::new(field).wrap());
            }
        }
    }
}

impl super::Tree {
    /// 右键命令提交时重新验证 GUID，后续绘制复用这次核对过的快照。
    pub(in crate::app) fn resolve_source(
        &mut self,
        state: &EditorState,
        id: EntityId,
    ) -> Result<String, String> {
        let world = state.world();
        let link = world
            .key(id)
            .and_then(|key| world.get::<PrefabInstance>(key))
            .ok_or("Object is no longer linked to a prefab")?;
        Instances::source(
            &mut self.instances.catalog,
            &mut self.instances.sources,
            state,
            link,
        )
        .as_ref()
        .map(|s| s.path.clone())
        .map_err(Clone::clone)
    }
}
