//! 原生项目只读体检，使用项目清单、世界和预制体的正式读盘边界。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use xgc_asset::{find_files, resolve_read_path, AssetCatalog, SearchPaths};
use xgc_base::{path::normalize_project_relative, EntityId};
use xgc_migrate::ProjectCheckReport;
use xgc_reflect::{AssetKind, Component, Registry, Value};
use xgc_sim::InputMap;
use xgc_store::{
    is_prefab_path, load_world, resolve_prefab, ProjectSession, ResolvedPrefab, StoreError,
};
use xgc_world::{ComponentData, Parent, PrefabInstance, World, WorldData};

pub(super) fn check(path: &Path) -> Result<ProjectCheckReport, String> {
    let project = ProjectSession::open(path).map_err(|err| format!("{}：{err}", path.display()))?;
    check_session_with_documents(
        &project,
        project.project_components().registry(),
        [],
        load_world,
        |path| Ok(fs::read(path)?),
    )
    .map(|audit| audit.report)
}

pub(crate) struct ProjectAudit {
    pub report: ProjectCheckReport,
    pub next_entity_id: u64,
}

/// 同一体检可消费离线迁移的预发布文档；普通检查仍从正式读盘边界取值。
pub(crate) fn check_session_with_documents(
    project: &ProjectSession,
    registry: &Registry,
    extra_prefabs: impl IntoIterator<Item = PathBuf>,
    mut read_world: impl FnMut(&Path) -> Result<WorldData, StoreError>,
    mut read_prefab: impl FnMut(&Path) -> Result<Vec<u8>, StoreError>,
) -> Result<ProjectAudit, String> {
    let manifest = project.manifest();
    let root = project
        .root()
        .canonicalize()
        .map_err(|err| err.to_string())?;
    let entry = project.entry_scene();
    let (entry_path, entry_data) = load_scene(project, entry, &mut read_world)
        .map_err(|err| format!("入口场景 {entry}：{err}"))?;

    let mut report = ProjectCheckReport {
        name: manifest.name.clone(),
        ..ProjectCheckReport::default()
    };
    let catalog = match xgc_asset::scan(&root) {
        Ok(catalog) => catalog,
        Err(err) => {
            report.problems.push(format!("[asset.scan] {err}"));
            AssetCatalog::default()
        }
    };
    report.assets = catalog.len();
    report.problems.extend(
        catalog
            .issues()
            .iter()
            .map(|issue| format!("[asset.meta] {issue}")),
    );
    let mut audit = Audit {
        root,
        registry,
        catalog,
        search_paths: SearchPaths::new(&manifest.search_paths),
        report,
        project_next_id: manifest.next_entity_id,
        next_entity_id: 1,
        scripts: BTreeSet::new(),
        seen_ids: BTreeMap::new(),
        prefabs: BTreeMap::new(),
        read_prefab: &mut read_prefab,
        pending: Vec::new(),
    };
    audit.discover_prefabs(&manifest.content.prefabs);
    for path in extra_prefabs {
        audit.check_prefab_file(&path);
    }
    audit.scene(entry, &entry_data);
    let mut scenes = BTreeSet::from([entry_path]);
    for scene in manifest.scene_catalog.files.iter().map(|file| &file.world) {
        if scene == entry {
            continue;
        }
        match load_scene(project, scene, &mut read_world) {
            Ok((path, data)) => {
                if scenes.insert(path) {
                    audit.scene(scene, &data);
                } else {
                    audit.problem("scene.duplicate_file", scene, "同一场景文件被重复登记");
                }
            }
            Err(err) => {
                let code = match &err {
                    StoreError::Io(err) if err.kind() == ErrorKind::NotFound => "scene.missing",
                    _ => "scene.read",
                };
                audit.problem(code, scene, &err.to_string());
            }
        }
    }
    // 先登记来源 ID，再检查引用，避免普通预制体的互相引用重复装载。
    while let Some(prefab) = audit.pending.pop() {
        match prefab {
            PendingPrefab::Owned(document, data) => audit.document(&document, "prefab", &data),
            PendingPrefab::Inherited(document, data) => audit.variant_assets(&document, &data),
            PendingPrefab::Base(path) => {
                audit.prefab(&path);
            }
        }
    }
    if let Some(input) = &manifest.input {
        audit.input(input, project.input_path());
    }
    audit.check_scripts();
    Ok(ProjectAudit {
        report: audit.report,
        next_entity_id: audit.next_entity_id,
    })
}

fn load_scene(
    project: &ProjectSession,
    scene: &str,
    read_world: &mut impl FnMut(&Path) -> Result<WorldData, StoreError>,
) -> Result<(PathBuf, WorldData), StoreError> {
    let path = project.canonical_scene_path(scene)?;
    let data = read_world(&path)?;
    Ok((path, data))
}

struct Audit<'a> {
    root: PathBuf,
    registry: &'a Registry,
    catalog: AssetCatalog,
    search_paths: SearchPaths,
    report: ProjectCheckReport,
    project_next_id: u64,
    next_entity_id: u64,
    scripts: BTreeSet<PathBuf>,
    seen_ids: BTreeMap<EntityId, String>,
    prefabs: BTreeMap<PathBuf, Option<PrefabSources>>,
    read_prefab: &'a mut dyn FnMut(&Path) -> Result<Vec<u8>, StoreError>,
    pending: Vec<PendingPrefab>,
}

struct PrefabSources {
    ids: BTreeSet<EntityId>,
    variant_source: Option<String>,
}

enum PendingPrefab {
    Owned(String, WorldData),
    Inherited(String, WorldData),
    Base(PathBuf),
}

impl Audit<'_> {
    fn problem(&mut self, code: &str, subject: &str, message: &str) {
        self.report
            .problems
            .push(format!("[{code}] {subject}：{message}"));
    }

    fn resolve(&self, kind: AssetKind, reference: &str) -> Result<PathBuf, String> {
        let direct = SearchPaths::default();
        let paths = if kind.uses_search_paths() {
            &self.search_paths
        } else {
            &direct
        };
        let path = resolve_read_path(&self.root, reference, paths, Some(&self.catalog))
            .map_err(|err| err.to_string())?;
        checked_file(&self.root, &path).map_err(|err| err.to_string())
    }

    fn discover_prefabs(&mut self, directory: &str) {
        // 清单已经校验过路径；允许项目没有预制体目录。
        let Ok(relative) = normalize_project_relative(directory) else {
            return;
        };
        let path = match self.root.join(relative).canonicalize() {
            Ok(path) => path,
            Err(err) if err.kind() == ErrorKind::NotFound => return,
            Err(err) => {
                self.problem("prefab.scan", directory, &err.to_string());
                return;
            }
        };
        let listing =
            in_project(&self.root, &path).and_then(|()| find_files(&path, is_prefab_path));
        match listing {
            Ok(files) => {
                for file in files {
                    self.check_prefab_file(&file);
                }
            }
            Err(err) => self.problem("prefab.scan", directory, &err.to_string()),
        }
    }

    fn check_prefab_file(&mut self, path: &Path) {
        match checked_file(&self.root, path) {
            Ok(path) => {
                self.prefab(&path);
            }
            Err(err) => {
                let name = self.prefab_name(path);
                self.problem("prefab.parse", &name, &err.to_string());
            }
        }
    }

    fn prefab(&mut self, path: &Path) -> Option<&PrefabSources> {
        if !self.prefabs.contains_key(path) {
            self.report.prefabs += 1;
            let name = self.prefab_name(path);
            let resolved = resolve_prefab(
                &self.root,
                path,
                self.registry,
                |reference| {
                    self.catalog
                        .resolve_unique(reference)
                        .map(Path::to_path_buf)
                },
                |path| self.catalog.unique_reference_for_path(path),
                &mut *self.read_prefab,
            );
            let sources = match resolved {
                Ok(ResolvedPrefab {
                    world,
                    variant_source,
                    layers,
                    sources,
                    owned,
                }) => {
                    let ids = sources.into_keys().collect();
                    if variant_source.is_some() {
                        self.record_ids(&name, &owned);
                        self.pending.push(PendingPrefab::Inherited(name, world));
                        for layer in layers.into_iter().skip(1) {
                            if !self.prefabs.contains_key(&layer.path) {
                                self.pending.push(PendingPrefab::Base(layer.path));
                            }
                        }
                    } else {
                        self.pending.push(PendingPrefab::Owned(name, world));
                    }
                    Some(PrefabSources {
                        ids,
                        variant_source,
                    })
                }
                Err(err) => {
                    self.problem("prefab.parse", &name, &err.to_string());
                    None
                }
            };
            self.prefabs.insert(path.to_path_buf(), sources);
        }
        self.prefabs.get(path).and_then(Option::as_ref)
    }

    fn prefab_name(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    fn variant_assets(&mut self, document: &str, data: &WorldData) {
        for entity in &data.entities {
            let location = format!("{document} 实体 {}", entity.id);
            for component in &entity.components {
                if component.component != PrefabInstance::ID {
                    self.asset_field(&location, component);
                }
            }
        }
    }

    fn scene(&mut self, document: &str, data: &WorldData) {
        self.report.scenes += 1;
        self.report.entities += data.entities.len();
        self.document(document, "scene", data);
    }

    fn record_ids(&mut self, document: &str, ids: &BTreeSet<EntityId>) {
        for id in ids.iter().copied() {
            if id.validate().is_ok() {
                self.next_entity_id = self.next_entity_id.max(id.raw() + 1);
                if id.raw() >= self.project_next_id {
                    self.problem(
                        "project.id_watermark",
                        document,
                        &format!(
                            "实体 ID {id} 未低于项目 next_entity_id {}",
                            self.project_next_id
                        ),
                    );
                }
            }
            if let Some(first) = self.seen_ids.get(&id) {
                let message = format!("实体 ID {id} 已出现在 {first}");
                self.problem("project.duplicate_id", document, &message);
            } else {
                self.seen_ids.insert(id, document.to_string());
            }
        }
    }

    fn document(&mut self, document: &str, kind: &str, data: &WorldData) {
        for diagnostic in World::validate_data(data, self.registry) {
            self.report
                .problems
                .push(format!("{document}：{diagnostic}"));
        }
        self.next_entity_id = self.next_entity_id.max(data.next_id);
        if data.next_id > self.project_next_id {
            self.problem(
                "project.id_watermark",
                document,
                &format!(
                    "文件 ID 水位 {} 超出项目 next_entity_id {}",
                    data.next_id, self.project_next_id
                ),
            );
        }
        let ids: BTreeSet<_> = data.entities.iter().map(|entity| entity.id).collect();
        self.record_ids(document, &ids);
        let mut parents = BTreeMap::new();
        for entity in &data.entities {
            let location = format!("{document} 实体 {}", entity.id);
            for component in &entity.components {
                match component.component {
                    Parent::ID => {
                        if let Some(Value::Entity(parent)) = field(component, "entity") {
                            let parent = EntityId::from_raw(*parent);
                            if ids.contains(&parent) {
                                parents.insert(entity.id, parent);
                            } else {
                                self.problem(
                                    &format!("{kind}.parent_missing"),
                                    &location,
                                    &format!("父实体 {parent} 不在当前文件"),
                                );
                            }
                        }
                    }
                    PrefabInstance::ID => self.prefab_source(&location, component),
                    _ => self.asset_field(&location, component),
                }
            }
        }
        self.parent_cycles(document, kind, parents);
    }

    fn parent_cycles(
        &mut self,
        document: &str,
        kind: &str,
        mut parents: BTreeMap<EntityId, EntityId>,
    ) {
        // 每条边只从待检查集合移出一次，长父链也不用递归。
        while let Some((&start, _)) = parents.first_key_value() {
            let mut visiting = BTreeSet::new();
            let mut cursor = start;
            while let Some(parent) = parents.remove(&cursor) {
                visiting.insert(cursor);
                cursor = parent;
            }
            if visiting.contains(&cursor) {
                self.problem(
                    &format!("{kind}.parent_cycle"),
                    document,
                    &format!("实体 {cursor} 的父链成环"),
                );
            }
        }
    }

    fn prefab_source(&mut self, location: &str, component: &ComponentData) {
        let reference = field(component, "source")
            .and_then(Value::as_string)
            .unwrap_or_default();
        let path = match self.resolve(AssetKind::Prefab, reference) {
            Ok(path) => path,
            Err(err) => {
                self.problem("prefab.source", location, &format!("{reference}：{err}"));
                return;
            }
        };
        let id = match field(component, "source_id") {
            Some(Value::Entity(id)) => EntityId::from_raw(*id),
            _ => EntityId::from_raw(0),
        };
        let Some(sources) = self.prefab(&path) else {
            return;
        };
        if let Some(source) = sources
            .variant_source
            .as_deref()
            .filter(|source| *source != reference)
        {
            let message = format!("预制体变体必须使用其自身的 GUID {source} 作为实例来源");
            self.problem("prefab.source", location, &message);
        } else if !sources.ids.contains(&id) {
            self.problem(
                "prefab.source_id",
                location,
                &format!("{reference} 没有源实体 {id}"),
            );
        }
    }

    fn asset_field(&mut self, location: &str, component: &ComponentData) {
        if let Some(schema) = self.registry.get(component.component) {
            schema.visit_asset_references(&component.fields, |kind, name, reference| {
                self.asset_reference(location, name, reference, kind);
            });
        }
    }

    fn asset_reference(&mut self, location: &str, name: &str, reference: &str, kind: AssetKind) {
        if reference.is_empty()
            || (kind == AssetKind::Model
                && reference.starts_with("builtin://")
                && xgc_render::builtin_mesh(reference).is_some())
        {
            return;
        }
        let script = kind == AssetKind::Script;
        match self.resolve(kind, reference) {
            Ok(path) if script => {
                self.scripts.insert(path);
            }
            Ok(_) => {}
            Err(err) => {
                let code = if script {
                    "script.missing"
                } else {
                    "asset.missing"
                };
                self.problem(code, location, &format!("{name} {reference}：{err}"));
            }
        }
    }

    fn check_scripts(&mut self) {
        self.report.scripts = self.scripts.len();
        for path in &self.scripts {
            let name = path
                .strip_prefix(&self.root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            match fs::read_to_string(path) {
                Ok(source) => {
                    if let Err(diagnostic) = xgc_script::check_source(&name, &source) {
                        self.report.problems.push(diagnostic.to_string());
                    }
                }
                Err(err) => self
                    .report
                    .problems
                    .push(format!("[script.read] {name}：{err}")),
            }
        }
    }

    fn input(&mut self, reference: &str, path: Result<Option<PathBuf>, StoreError>) {
        match path.and_then(|path| Ok(path.map(fs::read_to_string).transpose()?)) {
            Ok(Some(text)) => {
                if let Err(err) = InputMap::parse_ron(&text) {
                    self.problem("input.parse", reference, &err);
                }
            }
            Ok(None) => {}
            Err(err) => self.problem("input.read", reference, &err.to_string()),
        }
    }
}

fn field<'a>(component: &'a ComponentData, name: &str) -> Option<&'a Value> {
    component
        .fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

fn checked_file(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let path = path.canonicalize()?;
    in_project(root, &path)?;
    if !path.is_file() {
        return Err(io::Error::new(ErrorKind::InvalidInput, "不是普通文件"));
    }
    Ok(path)
}

fn in_project(root: &Path, path: &Path) -> io::Result<()> {
    if !path.starts_with(root) {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "路径越出项目根目录",
        ));
    }
    Ok(())
}
