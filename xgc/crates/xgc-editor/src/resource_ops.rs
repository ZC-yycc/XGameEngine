//! 资源字段的只读目录和反查。浏览共享同一份目录，同时绑定多个对象时只提交一次计划。
use crate::{AssetEntry, AssetKind, EditorState};
use std::sync::Arc;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use xgc_asset::{resolve_read_path, AssetCatalog, SearchPaths};
use xgc_base::{path::normalize_project_relative, EntityId};
use xgc_host::prefab::ProjectPrefabs;
use xgc_reflect::{Component, ComponentId, Value};
use xgc_render::{MaterialAsset, Mesh};
use xgc_world::{
    AudioSource, Command, ComponentData, Material, MeshRenderer, Name, Script, WorldData,
};
pub(crate) mod clips;
mod origins;
pub(crate) mod restore;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) enum Binding {
    Model,
    Material,
    Audio,
    Clip,
    /// None 对应列表本身，应用选择时追加。已挂载项的下标从零开始。
    Script(Option<usize>),
}

impl Binding {
    pub fn affects_viewport(self) -> bool {
        matches!(self, Self::Model | Self::Material)
    }
    pub fn component(self) -> ComponentId {
        match self {
            Self::Model => MeshRenderer::ID,
            Self::Material => Material::ID,
            Self::Clip => xgc_world::Animator::ID,
            Self::Audio => AudioSource::ID,
            Self::Script(_) => Script::ID,
        }
    }
    pub fn component_name(self) -> &'static str {
        match self {
            Self::Model => MeshRenderer::NAME,
            Self::Material => Material::NAME,
            Self::Clip => xgc_world::Animator::NAME,
            Self::Audio => AudioSource::NAME,
            Self::Script(_) => Script::NAME,
        }
    }
    pub fn field(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Material => "asset",
            Self::Clip => "transform_clip",
            Self::Audio => "clip",
            Self::Script(_) => "paths",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Model => "Model",
            Self::Material => "Material",
            Self::Clip => "Clip",
            Self::Audio => "Audio",
            Self::Script(_) => "Script",
        }
    }
    pub fn extensions(self) -> &'static str {
        match self {
            Self::Model => ".glb / .gltf",
            Self::Material => ".mat",
            Self::Clip => ".anim.ron",
            Self::Audio => ".wav",
            Self::Script(_) => ".lua",
        }
    }
    pub fn kind(self) -> AssetKind {
        match self {
            Self::Model => AssetKind::Model,
            Self::Material => AssetKind::Material,
            Self::Clip => AssetKind::Animation,
            Self::Audio => AssetKind::Audio,
            Self::Script(_) => AssetKind::Script,
        }
    }
    pub fn schema(self) -> xgc_reflect::AssetKind {
        match self {
            Self::Model => xgc_reflect::AssetKind::Model,
            Self::Material => xgc_reflect::AssetKind::Material,
            Self::Clip => xgc_reflect::AssetKind::Animation,
            Self::Audio => xgc_reflect::AssetKind::Audio,
            Self::Script(_) => xgc_reflect::AssetKind::Script,
        }
    }
    pub fn field_path(self) -> String {
        match self {
            Self::Script(Some(index)) => format!("{}[{index}]", self.field()),
            _ => self.field().into(),
        }
    }
    pub fn qualified(self) -> String {
        format!("{}.{}", self.component_name(), self.field_path())
    }
    pub fn from_component(id: u32) -> Option<Self> {
        [
            Self::Model,
            Self::Material,
            Self::Audio,
            Self::Clip,
            Self::Script(None),
        ]
        .into_iter()
        .find(|b| b.component().0 == id)
    }
    pub fn current(self, state: &EditorState, id: EntityId) -> Option<&str> {
        self.in_world(state.world(), id)
    }
    fn in_world(self, world: &xgc_world::World, id: EntityId) -> Option<&str> {
        let key = world.key(id)?;
        Some(match self {
            Self::Model => &world.get::<MeshRenderer>(key)?.model,
            Self::Material => &world.get::<Material>(key)?.asset,
            Self::Clip => &world.get::<xgc_world::Animator>(key)?.transform_clip,
            Self::Audio => &world.get::<AudioSource>(key)?.clip,
            Self::Script(index) => {
                let script = world.get::<Script>(key)?;
                return match index {
                    Some(i) => script.paths.get(i).map(String::as_str),
                    None => Some(""),
                };
            }
        })
    }
}

#[derive(Default)]
pub(crate) struct Library {
    files: BTreeMap<String, Result<String, String>>,
    guids: BTreeMap<String, String>,
    // 按清单顺序通过项目读取入口一次性解析，绘制面板时不访问磁盘。
    aliases: BTreeMap<String, String>,
}

impl Library {
    pub fn collect(root: &Path, assets: &[AssetEntry], search: &[String]) -> Self {
        let mut result = Self::default();
        let catalog = xgc_asset::scan(root).map_err(|e| e.to_string());
        let search_paths = SearchPaths::new(search);
        let prefixes: Vec<_> = search
            .iter()
            .filter_map(|s| normalize_project_relative(s).ok())
            .map(|s| format!("{s}/"))
            .collect();
        for file in assets.iter().filter(|a| {
            matches!(
                a.kind,
                AssetKind::Animation
                    | AssetKind::Material
                    | AssetKind::Model
                    | AssetKind::Script
                    | AssetKind::Audio
            )
        }) {
            let path = &file.path;
            let reference = catalog
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|c| identity(root, path, c));
            if let Ok(guid) = &reference {
                if guid.starts_with("guid://") {
                    result.guids.insert(guid.clone(), path.clone());
                }
            }
            if matches!(
                file.kind,
                AssetKind::Model | AssetKind::Script | AssetKind::Audio
            ) {
                for short in prefixes.iter().filter_map(|p| path.strip_prefix(p)) {
                    if let Ok(found) = resolve_read_path(root, short, &search_paths, None) {
                        if found == root.join(path) {
                            result.aliases.insert(short.into(), path.clone());
                        }
                    }
                }
            }
            result.files.insert(path.clone(), reference);
        }
        for builtin in xgc_render::builtin_models() {
            result.files.insert(builtin.into(), Ok(builtin.into()));
        }
        result
    }

    pub fn paths(&self, slot: Binding) -> impl Iterator<Item = &str> {
        self.files
            .keys()
            .filter(move |p| matches_type(slot, p))
            .map(String::as_str)
    }

    pub fn reference(&self, path: &str) -> Result<&str, String> {
        self.files
            .get(path)
            .ok_or_else(|| format!("Asset not indexed. Refresh to find {path}"))?
            .as_deref()
            .map_err(Clone::clone)
    }

    pub fn resolve(&self, slot: Binding, reference: &str) -> Option<&str> {
        let key;
        let path = if reference.starts_with("guid://") {
            self.guids.get(reference)?.as_str()
        } else if reference.starts_with("builtin://") {
            reference
        } else {
            key = normalize_project_relative(reference).ok()?;
            if slot.schema().uses_search_paths() {
                self.aliases.get(&key).unwrap_or(&key)
            } else {
                &key
            }
        };
        let (actual, _) = self.files.get_key_value(path)?;
        matches_type(slot, actual).then_some(actual)
    }
}

fn matches_type(slot: Binding, path: &str) -> bool {
    if path.starts_with("builtin://") {
        slot == Binding::Model
    } else {
        AssetKind::from_path(path) == slot.kind()
    }
}

#[derive(PartialEq)]
pub(crate) enum Preview {
    Material(MaterialAsset),
    Model(Box<Mesh>),
    Script(Box<ScriptPreview>),
    Audio(Box<AudioPreview>),
    Clip(Box<xgc_sim::AnimationClip>),
}

#[derive(PartialEq)]
pub(crate) struct AudioPreview {
    pub clip: std::sync::Arc<xgc_sim::AudioClip>,
    pub peaks: Vec<f32>,
}

impl AudioPreview {
    fn read(path: &str, file: &Path) -> Result<Self, String> {
        let clip = xgc_sim::load_wav(file).map_err(|e| format!("{path}   {e}"))?;
        // 每列覆盖整数个采样帧，保留所有声道的绝对峰值。绘制时不再扫描整段音频。
        let stride = clip.frames().div_ceil(384) * usize::from(clip.channels);
        let peaks = clip
            .samples
            .chunks(stride)
            .map(|chunk| chunk.iter().fold(0.0_f32, |peak, s| peak.max(s.abs())))
            .collect();
        Ok(Self {
            clip: clip.into(),
            peaks,
        })
    }
}

#[derive(PartialEq)]
pub(crate) struct ScriptPreview {
    pub source: String,
    pub lines: Vec<usize>,
    pub error: Option<xgc_base::Diagnostic>,
}

impl ScriptPreview {
    pub(crate) fn read(path: &str, file: &Path) -> Result<Self, String> {
        let source = fs::read_to_string(file).map_err(|e| format!("{path}   {e}"))?;
        Ok(Self::check(path, source))
    }

    pub(crate) fn check(path: &str, source: String) -> Self {
        let error = xgc_host::check_source(path, &source).err();
        let lines = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self {
            source,
            lines,
            error,
        }
    }
}

impl Preview {
    pub fn error(&self) -> Option<&xgc_base::Diagnostic> {
        match self {
            Self::Script(script) => script.error.as_ref(),
            _ => None,
        }
    }
}

// 允许没有元数据的普通资产使用项目相对路径。已有 .meta 损坏、重复或被替换时
// 不能退回路径，否则移动后会悄悄指向另一个文件。
fn identity(root: &Path, path: &str, catalog: &AssetCatalog) -> Result<String, String> {
    match root.join(format!("{path}.meta")).symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(path.into()),
        Err(e) => return Err(e.to_string()),
        Ok(_) => {}
    }
    let file = root.join(path);
    let guid = catalog
        .guid_for_path(&file)
        .ok_or_else(|| format!("{path}.meta has no valid GUID"))?;
    let reference = format!("guid://{guid}");
    catalog.resolve_unique(&reference)?;
    Ok(reference)
}

#[derive(Clone)]
pub(crate) struct Usage {
    pub slot: Binding,
    pub source: String,
    pub entity: EntityId,
    pub name: String,
    pub prefab: bool,
    pub reference: String,
    instance: Option<(String, EntityId)>,
    mounts: Option<Arc<[String]>>,
    pub repeats: usize,
}

impl Usage {
    // 必须在新场景已解析、旧草稿尚未提交或丢弃时判断。重复脚本仅比较下标和路径仍可能认错位置。
    pub(crate) fn validate(&self, world: &xgc_world::World) -> Result<(), String> {
        if self.slot.in_world(world, self.entity) != Some(&self.reference)
            || self.mounts.as_deref().is_some_and(|paths| {
                world
                    .key(self.entity)
                    .and_then(|key| world.get::<Script>(key))
                    .is_none_or(|script| script.paths != paths)
            })
        {
            return Err("Reference changed. Return to the list and refresh.".into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct References {
    // 空键收集未解析的引用，实际项目相对路径总是非空。
    by_path: BTreeMap<String, Vec<Usage>>,
    pub errors: Vec<String>,
    mounted: BTreeSet<String>,
    lua: BTreeMap<String, Vec<String>>,
    origins: origins::Origins,
    unindexed: BTreeSet<String>,
}

fn field_value<'a>(
    components: &'a [ComponentData],
    component: xgc_reflect::ComponentId,
    field: &str,
) -> Option<&'a Value> {
    let (_, value) = components
        .iter()
        .find(|c| c.component == component)?
        .fields
        .iter()
        .find(|(name, _)| name == field)?;
    Some(value)
}

impl References {
    pub fn rows(&self, path: Option<&str>) -> &[Usage] {
        self.by_path
            .get(path.unwrap_or_default())
            .map_or(&[], Vec::as_slice)
    }

    fn mount(&mut self, library: &Library, reference: &str) {
        if let Some(path) = library.resolve(Binding::Script(None), reference) {
            self.mounted.insert(path.into());
        } else if !reference.is_empty() && self.unindexed.insert(reference.into()) {
            self.errors
                .push(format!("Script not indexed    {reference}"));
        }
    }

    // 只检查已挂载脚本的相对路径字面量。它们不对应可写回的音频源字段。
    fn scan_lua_audio(&mut self, root: &Path, library: &Library) {
        for script in &self.mounted {
            if !crate::assets_ops::visible_file(root, script) {
                self.errors
                    .push(format!("Script missing or unreadable   {script}"));
                continue;
            }
            let text = match fs::read_to_string(root.join(script)) {
                Ok(text) => text,
                Err(e) => {
                    self.errors.push(format!("{script}   {e}"));
                    continue;
                }
            };
            let mut seen = BTreeSet::new();
            for reference in xgc_asset::script_asset_references(&text) {
                if AssetKind::from_path(&reference) != AssetKind::Audio {
                    continue;
                }
                let resolved = library.resolve(Binding::Audio, &reference);
                let key = resolved.unwrap_or_default();
                if seen.insert(resolved.unwrap_or(&reference).to_owned()) {
                    let label = if resolved.is_some() {
                        script.clone()
                    } else {
                        format!("{script} → {reference}")
                    };
                    self.lua.entry(key.into()).or_default().push(label);
                }
            }
        }
    }

    pub fn lua_rows(&self, path: Option<&str>) -> &[String] {
        self.lua
            .get(path.unwrap_or_default())
            .map_or(&[], Vec::as_slice)
    }

    fn add(&mut self, library: &Library, row: Usage) {
        let path = library
            .resolve(row.slot, &row.reference)
            .unwrap_or_default();
        self.by_path.entry(path.into()).or_default().push(row);
    }

    fn finish(&mut self) {
        for (path, rows) in &mut self.by_path {
            // 引用已按文件及实体连续写入。同一资产的 GUID 和路径按解析结果合并，失效引用仍按原文区分。
            for group in rows.chunk_by_mut(|a, b| {
                a.entity == b.entity && a.source == b.source && a.prefab == b.prefab
            }) {
                if group.len() < 2 {
                    continue;
                }
                let mut counts = BTreeMap::<String, usize>::new();
                if path.is_empty() {
                    for row in &*group {
                        *counts.entry(row.reference.clone()).or_default() += 1;
                    }
                }
                let size = group.len();
                for row in group {
                    row.repeats = counts.get(&row.reference).copied().unwrap_or(size);
                }
            }
        }
    }

    fn stored(
        &mut self,
        slot: Binding,
        library: &Library,
        source: &str,
        prefab: bool,
        result: Result<WorldData, String>,
    ) {
        let data = match result {
            Ok(data) => data,
            Err(err) => {
                self.errors.push(format!("{source}   {err}"));
                return;
            }
        };
        for e in data.entities {
            if slot == Binding::Audio {
                if let Some(Value::List(items)) = field_value(&e.components, Script::ID, "paths") {
                    for reference in items.iter().filter_map(Value::as_string) {
                        self.mount(library, reference);
                    }
                }
            }
            let Some(value) = field_value(&e.components, slot.component(), slot.field()) else {
                continue;
            };
            let mounts: Option<Arc<[String]>> = match value {
                Value::List(list) if matches!(slot, Binding::Script(_)) => Some(
                    list.iter()
                        .map(|item| item.as_string().unwrap_or_default().to_owned())
                        .collect(),
                ),
                _ => None,
            };
            let instance = origins::scene_source(&e.components);
            let mut add = |slot, reference: &str| {
                if !reference.is_empty() {
                    self.add(
                        library,
                        Usage {
                            slot,
                            source: source.to_owned(),
                            entity: e.id,
                            prefab,
                            instance: instance.clone(),
                            mounts: mounts.clone(),
                            repeats: 1,
                            reference: reference.into(),
                            name: field_value(&e.components, Name::ID, "value")
                                .and_then(Value::as_string)
                                .unwrap_or("")
                                .into(),
                        },
                    );
                }
            };
            match value {
                Value::List(list) if matches!(slot, Binding::Script(_)) => {
                    for (index, item) in list.iter().enumerate() {
                        if let Some(reference) = item.as_string() {
                            add(Binding::Script(Some(index)), reference);
                        }
                    }
                }
                Value::String(reference) => add(slot, reference),
                _ => {}
            }
        }
    }
}

impl EditorState {
    pub(crate) fn material(&self, id: EntityId) -> Option<&Material> {
        self.world().get(self.world().key(id)?)
    }

    /// 当前关卡看草稿，不能再叠一份上次保存的数据。其他场景与预制体只读加载。
    pub(crate) fn resource_references(
        &self,
        slot: Binding,
        library: &Library,
        assets: &[AssetEntry],
    ) -> References {
        let mut report = References::default();
        let Some(project) = self.project.as_ref() else {
            return report;
        };
        for (id, key) in self.world().entity_keys() {
            if slot == Binding::Audio {
                if let Some(script) = self.world().get::<Script>(key) {
                    for reference in &script.paths {
                        report.mount(library, reference);
                    }
                }
            }
            let mounts: Option<Arc<[String]>> = if matches!(slot, Binding::Script(_)) {
                self.world()
                    .get::<Script>(key)
                    .map(|s| s.paths.clone().into())
            } else {
                None
            };
            let mut add = |slot, reference: &str| {
                if !reference.is_empty() {
                    report.add(
                        library,
                        Usage {
                            slot,
                            source: self.current_scene().unwrap_or_default().into(),
                            entity: id,
                            name: self.entity_row(id, key).name,
                            prefab: false,
                            instance: self
                                .world()
                                .get::<xgc_world::PrefabInstance>(key)
                                .map(|v| (v.source.clone(), EntityId::from_raw(v.source_id))),
                            mounts: mounts.clone(),
                            repeats: 1,
                            reference: reference.into(),
                        },
                    );
                }
            };
            if matches!(slot, Binding::Script(_)) {
                if let Some(script) = self.world().get::<Script>(key) {
                    for (i, reference) in script.paths.iter().enumerate() {
                        add(Binding::Script(Some(i)), reference);
                    }
                }
            } else if let Some(reference) = slot.current(self, id) {
                add(slot, reference);
            }
        }
        for rows in report.by_path.values_mut() {
            rows.sort_by_key(|r| r.entity.raw());
        }
        for scene in self.scenes().filter(|s| Some(*s) != self.current_scene()) {
            report.stored(
                slot,
                library,
                scene,
                false,
                project.load_scene(scene).map_err(|e| e.to_string()),
            );
        }
        let mut prefabs = assets
            .iter()
            .filter(|a| a.kind == AssetKind::Prefab)
            .peekable();
        if prefabs.peek().is_some() {
            match ProjectPrefabs::new(project.root()) {
                Err(e) => report.errors.push(e),
                Ok(reader) => {
                    for entry in prefabs {
                        let result = reader
                            .path(Path::new(&entry.path))
                            .and_then(|p| reader.load(&p, self.component_registry()))
                            .map(|p| {
                                report.origins.index(&entry.path, &p, slot);
                                p.world
                            });
                        report.stored(slot, library, &entry.path, true, result);
                    }
                    report.resolve_sources(&reader);
                }
            }
        }
        if slot == Binding::Audio {
            report.scan_lua_audio(project.root(), library);
        }
        report.finish();
        report
    }

    pub(crate) fn preview_resource(&self, slot: Binding, path: &str) -> Result<Preview, String> {
        let root = self.project_root().ok_or("No project open")?;
        Self::read_preview(root, slot, path)
    }

    // 缩略图线程只接收根目录和相对路径，复用正式选择器的可见性及外部依赖校验。
    pub(crate) fn read_preview(root: &Path, slot: Binding, path: &str) -> Result<Preview, String> {
        if slot == Binding::Model && path.starts_with("builtin://") {
            return xgc_render::builtin_mesh(path)
                .map(|m| Preview::Model(Box::new(m)))
                .ok_or_else(|| format!("Unknown built-in mesh  {path}"));
        }
        if !matches_type(slot, path) || !crate::assets_ops::visible_file(root, path) {
            return Err(format!(
                "Select a readable {} {} file in the project",
                slot.extensions(),
                slot.label()
            ));
        }
        let file = root.join(path);
        match slot {
            Binding::Clip => {
                let paths = xgc_asset::AssetPaths::new(root, SearchPaths::new(&[]), None);
                xgc_host::read_transform_clip(&paths, path)
                    .map(|clip| Preview::Clip(Box::new(clip)))
            }
            Binding::Audio => AudioPreview::read(path, &file).map(|p| Preview::Audio(Box::new(p))),
            Binding::Script(_) => {
                ScriptPreview::read(path, &file).map(|p| Preview::Script(Box::new(p)))
            }
            Binding::Material => {
                let text = fs::read_to_string(file).map_err(|e| e.to_string())?;
                MaterialAsset::from_ron(&text)
                    .map(MaterialAsset::sanitized)
                    .map(Preview::Material)
            }
            Binding::Model => {
                if path.to_ascii_lowercase().ends_with(".gltf") {
                    let bytes = fs::read(&file).map_err(|e| e.to_string())?;
                    for dependency in xgc_asset::gltf_external_paths(path, &bytes)? {
                        if !crate::assets_ops::visible_file(root, &dependency) {
                            return Err(format!(
                                "Missing or unreadable model dependency  {dependency}"
                            ));
                        }
                    }
                }
                let mesh = xgc_render::load_model(&file).map_err(|e| format!("{path}   {e}"))?;
                let count = if mesh.indices.is_empty() {
                    mesh.positions.len()
                } else {
                    mesh.indices.len()
                };
                if count < 3
                    || count % 3 != 0
                    || mesh
                        .indices
                        .iter()
                        .any(|i| *i as usize >= mesh.positions.len())
                    || mesh.positions.iter().flatten().any(|v| !v.is_finite())
                {
                    return Err(format!("{path} has no usable triangle mesh"));
                }
                Ok(Preview::Model(Box::new(mesh)))
            }
        }
    }

    pub(crate) fn validated_reference(
        &self,
        slot: Binding,
        path: &str,
        expected: &str,
        preview: Option<&Preview>,
    ) -> Result<String, String> {
        let root = self.project_root().ok_or("No project open")?;
        let actual = self.preview_resource(slot, path)?;
        if let Some(error) = actual.error() {
            return Err(error.to_string());
        }
        let reference = if path.starts_with("builtin://") {
            path.into()
        } else {
            let catalog = xgc_asset::scan(root).map_err(|e| e.to_string())?;
            identity(root, path, &catalog)?
        };
        if reference != expected || preview.is_some_and(|old| old != &actual) {
            return Err(format!(
                "{} changed. Refresh and select it again.",
                slot.label()
            ));
        }
        Ok(reference)
    }

    pub(crate) fn bind_resources(
        &mut self,
        slot: Binding,
        entities: &[EntityId],
        choice: Option<(&str, &str, Option<&Preview>)>,
    ) -> Result<usize, String> {
        if self.is_playing() {
            return Err("Stop Play before editing assets".into());
        }
        let project = self.project.as_ref().ok_or("No project open")?;
        let root = project.root();
        let search = SearchPaths::new(&project.manifest().search_paths);
        let reference = match choice {
            Some((path, expected, preview)) => {
                self.validated_reference(slot, path, expected, preview)?
            }
            None => String::new(),
        };
        let mut seen = BTreeSet::new();
        let mut commands = Vec::new();
        let mut count = 0;
        for &entity in entities {
            if !seen.insert(entity) {
                return Err(format!("Duplicate target #{entity}"));
            }
            let current = slot
                .current(self, entity)
                .ok_or_else(|| format!("Target #{entity} has no {}", slot.qualified()))?;
            // 每个对象可能使用不同的短路径。再次选择同一资源时保留其原文。
            if current == reference && !matches!((slot, choice), (Binding::Script(Some(_)), None)) {
                continue;
            }
            if let Some((path, _, _)) = choice {
                if slot.schema().uses_search_paths()
                    && !path.starts_with("builtin://")
                    && !current.is_empty()
                    && !current.contains("://")
                    && resolve_read_path(root, current, &search, None)
                        .is_ok_and(|found| found == root.join(path))
                {
                    continue;
                }
            }
            count += 1;
            if slot == Binding::Clip {
                let clip = match choice {
                    Some((_, _, Some(Preview::Clip(data)))) => {
                        Some((reference.as_str(), data.duration))
                    }
                    Some(_) => return Err("Select a clip to preview it first.".into()),
                    None => None,
                };
                commands.extend(clips::commands(self, entity, clip)?);
                continue;
            }
            // 改长度时从各自原列表增删。替换只提交精确的下标路径。
            let (field, value) = match slot {
                Binding::Script(index) if index.is_none() || choice.is_none() => {
                    let mut paths = match self.world().get_field(entity, Script::ID, slot.field()) {
                        Some(Value::List(paths)) => paths,
                        _ => return Err(format!("Missing script list on #{entity}")),
                    };
                    if let Some(i) = index {
                        paths.remove(i);
                    } else {
                        paths.push(Value::String(reference.clone()));
                    }
                    (slot.field().to_owned(), Value::List(paths))
                }
                _ => (slot.field_path(), Value::String(reference.clone())),
            };
            commands.push(Command::SetField {
                entity,
                component: slot.component(),
                field,
                value,
            });
        }
        if count > 0 {
            let plan = self.world().plan(commands);
            if !plan.is_valid() {
                return Err("Cannot edit all resource fields. Reopen Inspector.".into());
            }
            self.apply_edit_plan(&plan)?;
        }
        Ok(count)
    }
}
