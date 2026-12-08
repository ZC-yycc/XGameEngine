//! 旧变体的整表覆盖必须看见直属基资产，不能按文件顺序孤立改写。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use xgc_asset::AssetCatalog;
use xgc_migrate::{PluginMigration, INACTIVE_PLUGIN_COMPONENT};
use xgc_store::{encode_prefab, is_prefab_path, PrefabDefinition};
use xgc_world::{apply_prefab_overrides, PrefabFieldOverride, Registry, Value, WorldData};

use super::documents::{
    convert_rust_components, read_prefab_import, read_source_document, require_mapping,
    rust_import_error, RustNames,
};
use super::{io_error, CopyEntry, UpgradeError};

pub(super) struct PrefabImport {
    pub(super) original: Vec<u8>,
    pub(super) replacement: Option<Vec<u8>>,
}

impl PrefabImport {
    pub(super) fn output_bytes(&self) -> &[u8] {
        self.replacement.as_deref().unwrap_or(&self.original)
    }
}

struct Source {
    original: Vec<u8>,
    definition: PrefabDefinition,
    rewrite: bool,
    parent: Option<PathBuf>,
}

struct Converted {
    file: PrefabImport,
    effective: WorldData,
    rust_names: Rc<RustNames>,
}

pub(super) fn prefab_imports(
    root: &Path,
    entries: &[CopyEntry],
    registry: &Registry,
    plugins: Option<&PluginMigration>,
) -> Result<BTreeMap<PathBuf, PrefabImport>, UpgradeError> {
    let catalog = xgc_asset::scan(root).map_err(|err| UpgradeError::Failed(err.to_string()))?;
    let mut unread = BTreeMap::new();
    for entry in entries
        .iter()
        .filter(|entry| !entry.directory && is_prefab_path(&entry.relative))
    {
        let file = root.join(&entry.relative);
        let original = read_source_document(root, &file)?;
        let path = file.canonicalize().map_err(|err| io_error(&file, err))?;
        let (definition, rewrite) = read_prefab_import(&original)
            .map_err(|err| prefab_problem(&entry.relative, &err.to_string()))?;
        let parent = match &definition {
            PrefabDefinition::Flat { .. } => None,
            PrefabDefinition::Variant { base, .. } => {
                Some(resolve_parent(&catalog, &path, &entry.relative, base)?)
            }
        };
        unread.insert(
            path,
            Source {
                original,
                definition,
                rewrite,
                parent,
            },
        );
    }

    let mut converted = BTreeMap::new();
    while let Some((path, _)) = unread.first_key_value() {
        let chain = unresolved_chain(root, path, &unread, &converted)?;
        for path in chain.into_iter().rev() {
            let source = unread.remove(&path).expect("链中只保留尚未转换的文件");
            let relative = path.strip_prefix(root).unwrap_or(&path);
            let parent = source.parent.as_ref().map(|path| &converted[path]);
            let candidate = convert_layer(source, parent, relative, registry, plugins)?;
            converted.insert(path, candidate);
        }
    }
    Ok(converted
        .into_iter()
        .map(|(path, candidate)| (path, candidate.file))
        .collect())
}

fn resolve_parent(
    catalog: &AssetCatalog,
    path: &Path,
    relative: &Path,
    base: &str,
) -> Result<PathBuf, UpgradeError> {
    // 采用正式目录的唯一 GUID 判定。后续只从已捕获的、规范化的项目文件中取基资产。
    catalog
        .unique_reference_for_path(path)
        .map_err(|err| prefab_problem(relative, &err))?;
    let parent = catalog
        .resolve_unique(base)
        .map_err(|err| prefab_problem(relative, &err))?;
    parent
        .canonicalize()
        .map_err(|err| prefab_problem(relative, &format!("无法定位基资产 {base}：{err}")))
}

fn unresolved_chain(
    root: &Path,
    path: &Path,
    unread: &BTreeMap<PathBuf, Source>,
    converted: &BTreeMap<PathBuf, Converted>,
) -> Result<Vec<PathBuf>, UpgradeError> {
    let mut chain = Vec::new();
    let mut seen = BTreeSet::new();
    let mut next = path;
    loop {
        if converted.contains_key(next) {
            break;
        }
        let relative = next.strip_prefix(root).unwrap_or(next);
        if !seen.insert(next) {
            return Err(prefab_problem(relative, "预制体基资产链存在循环"));
        }
        let source = unread.get(next).ok_or_else(|| {
            let initial = path.strip_prefix(root).unwrap_or(path);
            prefab_problem(
                initial,
                &format!(
                    "基资产必须是项目内的 .prefab.json 文件：{}",
                    relative.display()
                ),
            )
        })?;
        chain.push(next.to_path_buf());
        match &source.parent {
            Some(parent) => next = parent,
            None => break,
        }
    }
    Ok(chain)
}

fn convert_layer(
    source: Source,
    parent: Option<&Converted>,
    path: &Path,
    registry: &Registry,
    plugins: Option<&PluginMigration>,
) -> Result<Converted, UpgradeError> {
    let Source {
        original,
        mut definition,
        rewrite,
        ..
    } = source;
    let (effective, rust_names) = match &mut definition {
        PrefabDefinition::Flat { world } => {
            let names = if rewrite {
                convert_rust_components(world, path, plugins)?
            } else {
                RustNames::new()
            };
            (world.clone(), Rc::new(names))
        }
        PrefabDefinition::Variant { overrides, .. } => {
            let parent = parent.expect("变体的基资产已先转换");
            if rewrite {
                *overrides = expand_rust_overrides(
                    path,
                    std::mem::take(overrides),
                    &parent.rust_names,
                    plugins,
                )?;
            }
            // 每一层使用真实组件应用覆盖。未显式覆盖的字段从直属基资产继承。
            let effective = apply_prefab_overrides(&parent.effective, overrides, registry)
                .map_err(|err| prefab_problem(path, &err))?;
            (effective, Rc::clone(&parent.rust_names))
        }
    };
    let replacement = rewrite
        .then(|| encode_prefab(&definition))
        .transpose()
        .map_err(|err| prefab_problem(path, &err.to_string()))?;
    Ok(Converted {
        file: PrefabImport {
            original,
            replacement,
        },
        effective,
        rust_names,
    })
}

fn expand_rust_overrides(
    path: &Path,
    overrides: Vec<PrefabFieldOverride>,
    rust_names: &RustNames,
    plugins: Option<&PluginMigration>,
) -> Result<Vec<PrefabFieldOverride>, UpgradeError> {
    let mut result = Vec::new();
    let mut replaced = BTreeSet::new();
    for entry in overrides {
        if entry.component != INACTIVE_PLUGIN_COMPONENT {
            result.push(entry);
            continue;
        }
        let source_id = entry.source_id;
        let subject = format!(
            "{} 来源 ID {source_id}.{}",
            path.display(),
            entry.field_path
        );
        if entry.field_path != "fields" {
            return Err(rust_import_error(
                &subject,
                "旧 Rust 行为只允许覆盖 fields 整表，不能重绑定 registered_name",
            ));
        }
        if !replaced.insert(source_id) {
            return Err(rust_import_error(
                &subject,
                "旧 Rust 行为 fields 覆盖地址重复",
            ));
        }
        let name = rust_names.get(&source_id).ok_or_else(|| {
            rust_import_error(&subject, "普通基资产没有这个来源 ID 的旧 Rust 行为")
        })?;
        let Value::String(encoded) = entry.value else {
            return Err(rust_import_error(
                &subject,
                "旧 Rust 行为 fields 必须是 RON 字符串",
            ));
        };
        let converted = require_mapping(plugins, &subject, name)?
            .convert_snapshot_fields(name, &encoded)
            .map_err(|err| rust_import_error(&subject, &err))?;
        // 旧覆盖会替换整表，省略项回到默认值。即使当前与基资产同值也必须落盘，
        // 否则基资产下次修改时，变体会开始继承它过去明确盖掉的值。
        result.extend(converted.fields.into_iter().map(|(field_path, value)| {
            PrefabFieldOverride {
                source_id,
                component: converted.component,
                field_path,
                value,
            }
        }));
    }
    Ok(result)
}

fn prefab_problem(path: &Path, err: &str) -> UpgradeError {
    UpgradeError::Problems(vec![format!("[prefab.parse] {}：{err}", path.display())])
}
