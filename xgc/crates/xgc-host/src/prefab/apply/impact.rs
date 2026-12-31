//! 共享影响按场景根去重，保存态与草稿分开标记。依赖方向与提交时的变体解析一致。
use super::{EntityId, Path, PathBuf, PrefabApply, PrefabInstance, ProjectPrefabs, WorldData};
use std::collections::{BTreeMap, BTreeSet};
use xgc_reflect::{Component, Registry};
use xgc_store::{decode_prefab, encode_prefab, is_prefab_path, PrefabDefinition, StoreError};

pub struct SharedInstance {
    pub scene: String,
    pub id: EntityId,
    pub variant: Option<String>,
    pub draft: bool,
    pub saved: bool,
}

#[derive(Default)]
pub(super) struct Impact {
    instances: Vec<SharedInstance>,
    dependencies: BTreeMap<PathBuf, Vec<u8>>,
    bindings: BTreeMap<String, Option<PathBuf>>,
    root: PathBuf,
    conflict: Option<(PathBuf, String)>,
}

impl PrefabApply {
    pub fn shared_instances(&self) -> &[SharedInstance] {
        &self.impact.instances
    }

    pub fn dependent_assets(&self) -> impl Iterator<Item = &Path> {
        self.impact
            .dependencies
            .keys()
            .map(|path| path.strip_prefix(&self.impact.root).unwrap_or(path))
    }

    pub fn blocked_variant(&self) -> Option<(&Path, &str)> {
        self.impact
            .conflict
            .as_ref()
            .map(|(file, error)| (file.as_path(), error.as_str()))
    }

    pub fn registered_scenes(&self) -> bool {
        matches!(self.guards, super::Guards::Registered(_))
    }
}

impl Impact {
    pub(super) fn read(catalog: &ProjectPrefabs, target: &Path) -> Result<Self, String> {
        let mut dependents = BTreeMap::<PathBuf, Vec<PathBuf>>::new();
        let mut variants = BTreeMap::new();
        for path in xgc_asset::find_files(catalog.root(), is_prefab_path)
            .map_err(|err| format!("读取项目预制体失败：{err}"))?
        {
            let path = catalog.path(&path)?;
            if path == target {
                continue;
            }
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            let definition = decode_prefab(&bytes)
                .map_err(|err| format!("读取预制体 {} 失败：{err}", path.display()))?;
            for reference in definition.dependencies() {
                if let Ok(base) = catalog.base_path(reference) {
                    dependents.entry(base).or_default().push(path.clone());
                }
            }
            if matches!(definition, xgc_store::PrefabDefinition::Variant { .. }) {
                variants.insert(path, bytes);
            }
        }
        let mut result = Self {
            root: catalog.root().to_owned(),
            ..Default::default()
        };
        let mut pending = vec![target.to_path_buf()];
        while let Some(base) = pending.pop() {
            for path in dependents.remove(&base).into_iter().flatten() {
                if let Some(bytes) = variants.remove(&path) {
                    pending.push(path.clone());
                    result.dependencies.insert(path, bytes);
                }
            }
        }
        Ok(result)
    }

    pub(super) fn preview(
        &mut self,
        catalog: &ProjectPrefabs,
        target: &Path,
        candidate: &PrefabDefinition,
        registry: &Registry,
    ) -> Result<(), String> {
        if !self.dependencies.is_empty() {
            let bytes = encode_prefab(candidate).map_err(|e| e.to_string())?;
            self.conflict = self
                .validate_dependents(catalog, target, &bytes, registry)
                .err();
        }
        Ok(())
    }

    // 预览与持锁复核共用依赖解析。提交时先验证登记范围与文件字节，再验证投影后的变体。
    pub(super) fn validate_dependents(
        &self,
        catalog: &ProjectPrefabs,
        target: &Path,
        candidate: &[u8],
        registry: &Registry,
    ) -> Result<(), (PathBuf, String)> {
        for variant in self.dependencies.keys() {
            catalog
                .resolve(variant, registry, |path| {
                    if path == target {
                        Ok(candidate.to_vec())
                    } else if let Some(bytes) = self.dependencies.get(path) {
                        Ok(bytes.clone())
                    } else {
                        std::fs::read(path).map_err(StoreError::Io)
                    }
                })
                .map_err(|err| {
                    (
                        variant
                            .strip_prefix(&self.root)
                            .unwrap_or(variant)
                            .to_owned(),
                        err.to_string(),
                    )
                })?;
        }
        Ok(())
    }

    fn resolve(&self, catalog: &ProjectPrefabs, target: &Path, source: &str) -> Option<PathBuf> {
        let path = if Path::new(source).is_absolute() {
            catalog.path(Path::new(source))
        } else {
            catalog.source_path(source)
        }
        .ok()?;
        (path == target || self.dependencies.contains_key(&path)).then_some(path)
    }

    pub(super) fn include(
        &mut self,
        catalog: &ProjectPrefabs,
        target: &Path,
        scene: &str,
        data: &WorldData,
        draft: bool,
    ) -> Result<(), String> {
        let existing: BTreeMap<_, _> = self
            .instances
            .iter()
            .enumerate()
            .filter(|(_, row)| draft && row.scene == scene)
            .map(|(index, row)| (row.id, index))
            .collect();
        for entity in &data.entities {
            let Some(component) = entity
                .components
                .iter()
                .find(|c| c.component == PrefabInstance::ID)
            else {
                continue;
            };
            let mut instance = PrefabInstance::default_value();
            for (field, value) in &component.fields {
                instance.set_field(field, value)?;
            }
            if !instance.root {
                continue;
            }
            if !self.bindings.contains_key(&instance.source) {
                let location = self.resolve(catalog, target, &instance.source);
                self.bindings.insert(instance.source.clone(), location);
            }
            let Some(path) = &self.bindings[&instance.source] else {
                continue;
            };
            let variant = (path != target).then(|| {
                path.strip_prefix(catalog.root())
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/")
            });
            if let Some(&index) = existing.get(&entity.id) {
                if self.instances[index].variant == variant {
                    self.instances[index].draft = true;
                    continue;
                }
            }
            self.instances.push(SharedInstance {
                scene: scene.to_owned(),
                id: entity.id,
                variant,
                draft,
                saved: !draft,
            });
        }
        Ok(())
    }

    pub(super) fn verify(
        &self,
        catalog: &ProjectPrefabs,
        target: &Path,
    ) -> Result<BTreeSet<PathBuf>, String> {
        if Self::read(catalog, target)?.dependencies != self.dependencies
            || self
                .bindings
                .iter()
                .any(|(source, path)| self.resolve(catalog, target, source) != *path)
        {
            return Err("共享实例或依赖变体已被外部修改，请重新预览".into());
        }
        Ok(self.dependencies.keys().cloned().collect())
    }
}
