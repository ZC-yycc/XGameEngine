//! 编辑器的原生插件目录只列出候选文件，已登记文件由工程会话复核。这里不装载 DLL，也不授予运行权限。
use crate::{authoring::SceneToken, history::HistoryEntry, play_log::plugins, EditorState};
use std::{collections::BTreeSet, fs};
use xgc_base::EntityId;
use xgc_reflect::ComponentId;
use xgc_store::{NativePluginDeclaration, ProjectSession};
use xgc_world::EntityData;
#[cfg(all(test, windows))]
mod tests;

/// 文件名相同也不能把未登记项的操作转给清单中的声明。保留真实扩展名和完整路径。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Candidate { metadata: String, library: String },
    Registered(NativePluginDeclaration),
}

pub struct Catalog {
    scene: SceneToken,
    entries: Vec<Entry>,
    target: Option<Entry>,
}

const STALE: &str = "Plugin list changed. Reopen the project.";
const MISSING: &str = "Plugin unavailable. Restore it and rescan, or select another plugin.";

fn session(state: &EditorState) -> Result<&ProjectSession, &'static str> {
    let project = state.project.as_ref().ok_or("Open a project first.")?;
    let current = crate::scene_ops::project::current_manifest(project)?;
    if current.native_plugins != project.manifest().native_plugins {
        return Err(STALE);
    }
    Ok(project)
}

fn candidates(project: &ProjectSession) -> Result<Vec<Entry>, &'static str> {
    const ACCESS: &str = "Cannot read Plugins. Check folder access and rescan.";
    let root = project.root().canonicalize().map_err(|_| ACCESS)?;
    let folder = root.join("Plugins");
    if !folder.try_exists().map_err(|_| ACCESS)? {
        return Ok(vec![]);
    }
    let folder = folder.canonicalize().map_err(|_| ACCESS)?;
    if folder.parent() != Some(root.as_path()) {
        return Err("Plugins must be inside the project.");
    }
    let mut files = BTreeSet::new();
    for item in fs::read_dir(folder).map_err(|_| ACCESS)? {
        let item = item.map_err(|_| ACCESS)?;
        if !item.file_type().map_err(|_| ACCESS)?.is_file() {
            continue;
        }
        let path = item.path();
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let metadata = format!("Plugins/{name}");
        if project
            .manifest()
            .native_plugins
            .iter()
            .any(|d| d.metadata.eq_ignore_ascii_case(&metadata))
        {
            continue;
        }
        // 仅移去末尾的 .json。a.json.json 对应 a.json.dll。
        let library = format!("{}.dll", &metadata[..metadata.len() - 5]);
        files.insert((metadata, library));
    }
    Ok(files
        .into_iter()
        .map(|(metadata, library)| Entry::Candidate { metadata, library })
        .collect())
}

impl Catalog {
    pub fn open(state: &EditorState) -> Result<Self, &'static str> {
        let mut catalog = Self {
            scene: state.scene_context.clone(),
            entries: vec![],
            target: None,
        };
        catalog.rescan(state)?;
        Ok(catalog)
    }
    pub fn rescan(&mut self, state: &EditorState) -> Result<(), &'static str> {
        self.entries.clear();
        self.scene.check(state)?;
        let project = session(state)?;
        let mut entries = candidates(project)?;
        entries.extend(
            project
                .manifest()
                .native_plugins
                .iter()
                .cloned()
                .map(Entry::Registered),
        );
        if self.target.is_none() && entries.len() == 1 {
            self.target = entries.first().cloned();
        }
        self.entries = entries;
        Ok(())
    }
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn select(&mut self, entry: &Entry) -> Result<(), &'static str> {
        if !self.entries.contains(entry) {
            return Err(MISSING);
        }
        self.target = Some(entry.clone());
        Ok(())
    }
    pub fn selected(&self) -> Result<&Entry, &'static str> {
        let target = self.target.as_ref().ok_or("Select a plugin.")?;
        self.entries.iter().find(|e| *e == target).ok_or(MISSING)
    }
    /// 只列出编辑世界和可恢复历史，不能据此决定插件可移除。清单、其他场景、资源和剪贴板另行核验。
    pub fn inspect_registered(&self, state: &EditorState) -> Result<Inspection, String> {
        self.scene.check(state)?;
        let project = session(state)?;
        let Entry::Registered(declaration) = self.selected()? else {
            return Err("Select a registered plugin.".into());
        };
        let index = project
            .manifest()
            .native_plugins
            .iter()
            .position(|d| d == declaration)
            .ok_or(STALE)?;
        let mut files = project
            .native_plugin_files()
            .map_err(|e| plugins::file_failure(project, &e.to_string()))?;
        let file = files.get_mut(index).ok_or(STALE)?;
        let mut uses = BTreeSet::new();
        let mut collect = |source, items: &[EntityData]| {
            for entity in items {
                for c in &entity.components {
                    if project
                        .project_components()
                        .plugin_source(c.component)
                        .is_some_and(|(owner, _)| owner == index)
                    {
                        uses.insert(Reference {
                            source,
                            id: entity.id,
                            component: c.component,
                        });
                    }
                }
            }
        };
        collect(Source::Draft, &state.world.world_data().entities);
        for (source, history) in [(Source::Undo, &state.undo), (Source::Redo, &state.redo)] {
            for entry in history {
                collect(
                    source,
                    match entry {
                        HistoryEntry::World(world) => &world.entities,
                        HistoryEntry::Entity { data, .. } => std::slice::from_ref(data),
                    },
                );
            }
        }
        Ok(Inspection {
            name: plugins::plugin_name(project, index).to_owned(),
            imports: plugins::imports::imports(file),
            references: uses.into_iter().collect(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Draft,
    Undo,
    Redo,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Reference {
    pub source: Source,
    pub id: EntityId,
    pub component: ComponentId,
}

pub struct Inspection {
    pub name: String,
    pub imports: String,
    pub references: Vec<Reference>,
}
