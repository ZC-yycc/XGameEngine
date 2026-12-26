//! 离线导入只解释前代世界与预制体包络，不在正式读取器中登记旧组件。

use std::collections::{btree_map::Entry, BTreeMap};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{de::DeserializeOwned, Deserialize};
use xgc_base::EntityId;
use xgc_migrate::{PluginMigration, INACTIVE_PLUGIN_COMPONENT};
use xgc_store::{decode_prefab, decode_world_json, PrefabDefinition, ProjectSession, StoreError};
use xgc_world::{EntityData, SceneEnvironment, WorldData};

use super::{io_error, source_entry, FormatVersion, UpgradeError};

const IMPORT_WORLD: u32 = 6;
const IMPORT_FLAT_PREFAB: u32 = 6;
const IMPORT_VARIANT_PREFAB: u32 = 7;
const IMPORT_FIELD_PREFAB: u32 = 8;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportEnvelope<T> {
    format_version: u32,
    kind: String,
    payload: T,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FlatPayload {
    revision: u64,
    next_id: u64,
    entities: Vec<EntityData>,
    #[serde(default)]
    environment: SceneEnvironment,
}

impl From<FlatPayload> for WorldData {
    fn from(payload: FlatPayload) -> Self {
        Self {
            revision: payload.revision,
            next_id: payload.next_id,
            entities: payload.entities,
            environment: payload.environment,
        }
    }
}

fn read_import<T: DeserializeOwned>(
    bytes: &[u8],
    version: u32,
    expected_kind: &str,
) -> Result<T, StoreError> {
    let envelope: ImportEnvelope<T> = serde_json::from_slice(bytes)?;
    if envelope.format_version != version || envelope.kind != expected_kind {
        return Err(StoreError::Format(format!(
            "离线导入要求 v{version} {expected_kind}，读到 v{} {}",
            envelope.format_version, envelope.kind
        )));
    }
    Ok(envelope.payload)
}

pub(super) fn read_prefab_import(bytes: &[u8]) -> Result<(PrefabDefinition, bool), StoreError> {
    let header: FormatVersion = serde_json::from_slice(bytes)?;
    match header.format_version {
        IMPORT_FLAT_PREFAB => {
            let world = read_import::<FlatPayload>(bytes, IMPORT_FLAT_PREFAB, "prefab")?.into();
            Ok((PrefabDefinition::Flat { world }, true))
        }
        IMPORT_VARIANT_PREFAB | IMPORT_FIELD_PREFAB => {
            // 仅离线工具补齐结构表。旧包意外包含结构指令时拒绝，不能借升级绕过版本检查。
            let mut data: serde_json::Value = read_import(bytes, header.format_version, "prefab")?;
            if data["form"] == "variant" {
                if data.get("structure").is_some() {
                    return Err(StoreError::Format("旧预制体不能包含结构增量".into()));
                }
                data["structure"] = serde_json::json!([]);
            }
            Ok((serde_json::from_value(data)?, true))
        }
        _ => decode_prefab(bytes).map(|data| (data, false)),
    }
}

pub(super) struct WorldImport {
    pub(super) original: Vec<u8>,
    pub(super) world: WorldData,
    pub(super) rewrite: bool,
}

pub(super) fn world_imports(
    root: &Path,
    project: &ProjectSession,
    plugins: Option<&PluginMigration>,
) -> Result<BTreeMap<PathBuf, WorldImport>, UpgradeError> {
    let entry_scene = project.entry_scene();
    let mut worlds = BTreeMap::new();
    let files = project.manifest().scene_catalog.files.iter();
    let scenes = std::iter::once(entry_scene).chain(
        files
            .map(|file| file.world.as_str())
            .filter(|scene| *scene != entry_scene),
    );
    for scene in scenes {
        let path = project
            .canonical_scene_path(scene)
            .map_err(|err| scene_error(scene, scene == entry_scene, &err))?;
        if let Entry::Vacant(slot) = worlds.entry(path) {
            let original = read_source_document(root, slot.key())?;
            let (mut world, rewrite) = read_world_import(&original)
                .map_err(|err| scene_error(scene, scene == entry_scene, &err))?;
            if rewrite {
                convert_rust_components(&mut world, Path::new(scene), plugins)?;
            }
            slot.insert(WorldImport {
                original,
                world,
                rewrite,
            });
        }
    }
    Ok(worlds)
}

fn read_world_import(bytes: &[u8]) -> Result<(WorldData, bool), StoreError> {
    let header: FormatVersion = serde_json::from_slice(bytes)?;
    if header.format_version == IMPORT_WORLD {
        let data = read_import::<FlatPayload>(bytes, IMPORT_WORLD, "world")?;
        return Ok((data.into(), true));
    }
    decode_world_json(bytes).map(|data| (data, false))
}

fn scene_error(scene: &str, is_entry: bool, err: &StoreError) -> UpgradeError {
    if is_entry {
        return UpgradeError::Failed(format!("入口场景 {scene}：{err}"));
    }
    let code = match err {
        StoreError::Io(err) if err.kind() == ErrorKind::NotFound => "scene.missing",
        _ => "scene.read",
    };
    UpgradeError::Problems(vec![format!("[{code}] {scene}：{err}")])
}

pub(super) fn read_source_document(root: &Path, path: &Path) -> Result<Vec<u8>, UpgradeError> {
    if !source_entry(root, path)?.is_file() {
        return Err(UpgradeError::Invalid(format!(
            "源文档必须是普通文件：{}",
            path.display()
        )));
    }
    fs::read(path).map_err(|err| io_error(path, err))
}

pub(super) type RustNames = BTreeMap<EntityId, String>;

pub(super) fn convert_rust_components(
    world: &mut WorldData,
    document: &Path,
    plugins: Option<&PluginMigration>,
) -> Result<RustNames, UpgradeError> {
    let mut names = BTreeMap::new();
    for entity in &mut world.entities {
        for component in &mut entity.components {
            if component.component != INACTIVE_PLUGIN_COMPONENT {
                continue;
            }
            let subject = format!("{} 实体 {}", document.display(), entity.id);
            let name = PluginMigration::snapshot_name(component)
                .map_err(|err| rust_import_error(&subject, &err))?;
            let plugins = require_mapping(plugins, &subject, name)?;
            let converted = plugins
                .convert_snapshot(component)
                .map_err(|err| rust_import_error(&subject, &err))?;
            // 一个旧组件列只能代表一个注册名。重复时不能为后续覆盖任选一个。
            if names.insert(entity.id, name.into()).is_some() {
                return Err(rust_import_error(&subject, "旧 Rust 行为的来源 ID 重复"));
            }
            *component = converted;
        }
    }
    Ok(names)
}

pub(super) fn require_mapping<'a>(
    plugins: Option<&'a PluginMigration>,
    subject: &str,
    name: &str,
) -> Result<&'a PluginMigration, UpgradeError> {
    plugins.ok_or_else(|| {
        rust_import_error(
            subject,
            &format!("[MIGRATE.PLUGIN_MAPPING_MISSING] 旧 Rust 行为 {name} 需要 --plugin-map"),
        )
    })
}

pub(super) fn rust_import_error(subject: &str, err: &str) -> UpgradeError {
    UpgradeError::Problems(vec![format!("{subject}：{err}")])
}
