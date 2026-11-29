//! 编辑器从原生预制体文件实例化，按选中实体的来源还原或写回。

mod apply;

use std::path::{Path, PathBuf};

use xgc_asset::AssetCatalog;
use xgc_base::{
    path::{normalize_project_relative, parse_guid_reference},
    EntityId,
};
use xgc_reflect::Registry;
use xgc_store::{
    is_prefab_path, load_prefab, resolve_prefab, PrefabDefinition, ResolvedPrefab, StoreError,
};
use xgc_world::{
    instantiate_prefab, instantiate_prefab_with_ids, revert_prefab, revert_prefab_with_ids,
    Component, Parent, PrefabInstance, WorldData,
};

use crate::EditorState;

impl EditorState {
    pub fn instantiate_prefab_file(&mut self, path: &Path) -> Result<EntityId, String> {
        if self.is_playing() {
            return Err("Play 期间不能实例化预制体".to_string());
        }
        let (data, source) = match self.project_root() {
            Some(root) => {
                let project = ProjectPrefabs::new(root)?;
                let path = project.path(path)?;
                let prefab = project.load(&path, &self.registry)?;
                let source = match prefab.variant_source {
                    Some(source) => source,
                    None => project.flat_source(&path)?,
                };
                (prefab.world, source)
            }
            None => {
                let path = canonical_prefab_path(path)?;
                let source = path_text(&path)?.to_string();
                (load_standalone(&path)?, source)
            }
        };
        let root_asset = data
            .entities
            .iter()
            .find(|entity| {
                !entity
                    .components
                    .iter()
                    .any(|component| component.component == Parent::ID)
            })
            .map(|entity| entity.id)
            .ok_or_else(|| "预制体没有根实体".to_string())?;
        let before = self.world.world_data();
        let mapping = match &mut self.project {
            Some(project) => instantiate_prefab_with_ids(
                &mut self.world,
                &data,
                Some(&source),
                |local, count| {
                    project
                        .reserve_entity_ids(count, local)
                        .map_err(|err| err.to_string())
                },
            ),
            None => instantiate_prefab(&mut self.world, &data, Some(&source)),
        }?;
        let root = mapping
            .iter()
            .find_map(|(asset, instance)| (*asset == root_asset).then_some(*instance))
            .ok_or_else(|| "预制体根实体没有新 ID".to_string())?;
        self.record_undo(before);
        self.selected = Some(root);
        self.dirty = true;
        Ok(root)
    }

    pub(crate) fn can_revert_prefab(&self) -> bool {
        !self.is_playing()
            && self
                .selected
                .and_then(|entity| self.prefab_instance(entity))
                .is_some_and(|instance| !instance.source.is_empty())
    }

    pub fn revert_selected_prefab(&mut self) -> Result<usize, String> {
        if self.is_playing() {
            return Err("Play 期间不能 Revert 预制体".to_string());
        }
        let (selected, path, project) = self.selected_prefab_path()?;
        let data = match project {
            Some(project) => {
                let prefab = project.load(&path, &self.registry)?;
                if prefab.variant_source.as_ref().is_some_and(|source| {
                    !self
                        .prefab_instance(selected)
                        .is_some_and(|link| &link.source == source)
                }) {
                    return Err("预制体变体必须使用其自身的 GUID 作为实例来源".into());
                }
                prefab.world
            }
            None => load_standalone(&path)?,
        };
        let before = self.world.world_data();
        let mapping = match &mut self.project {
            Some(project) => {
                revert_prefab_with_ids(&mut self.world, &data, selected, |local, count| {
                    project
                        .reserve_entity_ids(count, local)
                        .map_err(|err| err.to_string())
                })
            }
            None => revert_prefab(&mut self.world, &data, selected),
        }?;
        self.record_undo(before);
        if !mapping.iter().any(|(_, instance)| *instance == selected) {
            self.selected = mapping.iter().find_map(|(_, instance)| {
                self.prefab_instance(*instance)
                    .is_some_and(|meta| meta.root)
                    .then_some(*instance)
            });
        }
        self.dirty = true;
        Ok(mapping.len())
    }

    pub(crate) fn can_apply_prefab(&self) -> bool {
        self.file.is_some() && self.can_revert_prefab()
    }

    fn selected_prefab_path(&self) -> Result<(EntityId, PathBuf, Option<ProjectPrefabs>), String> {
        let selected = self.selected.ok_or_else(|| "没有选中实体".to_string())?;
        let source = &self
            .prefab_instance(selected)
            .ok_or_else(|| "选中的实体没有预制体来源".to_string())?
            .source;
        let project = self.project_root().map(ProjectPrefabs::new).transpose()?;
        let path = match &project {
            Some(project) => project.source_path(source)?,
            None => canonical_prefab_path(Path::new(source))?,
        };
        Ok((selected, path, project))
    }

    fn prefab_instance(&self, entity: EntityId) -> Option<&PrefabInstance> {
        self.world.get(self.world.key(entity)?)
    }
}

fn load_standalone(path: &Path) -> Result<WorldData, String> {
    let prefab = load_prefab(path).map_err(|err| format!("读取预制体失败：{err}"))?;
    if matches!(&prefab, PrefabDefinition::Variant { .. }) {
        return Err("预制体变体需要在原生项目中打开".into());
    }
    prefab.into_flat().map_err(|err| err.to_string())
}

fn path_text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("预制体路径无法编码为 UTF-8：{}", path.display()))
}

fn project_relative(path: &Path) -> Result<String, String> {
    let text = path_text(path)?;
    normalize_project_relative(text).map_err(|err| format!("预制体项目相对路径不合法：{err}"))
}

fn canonical_prefab_path(path: &Path) -> Result<PathBuf, String> {
    let path = path
        .canonicalize()
        .map_err(|err| format!("找不到预制体 {}：{err}", path.display()))?;
    if !is_prefab_path(&path) {
        return Err(format!(
            "预制体路径须以 .prefab.json 结尾：{}",
            path.display()
        ));
    }
    Ok(path)
}

struct ProjectPrefabs {
    root: PathBuf,
    catalog: AssetCatalog,
}

impl ProjectPrefabs {
    fn new(root: &Path) -> Result<Self, String> {
        let root = root
            .join(".")
            .canonicalize()
            .map_err(|err| format!("读取项目根目录失败：{err}"))?;
        let catalog = xgc_asset::scan(&root).map_err(|err| err.to_string())?;
        Ok(Self { root, catalog })
    }

    fn path(&self, input: &Path) -> Result<PathBuf, String> {
        let path = if input.is_absolute() {
            canonical_prefab_path(input)?
        } else {
            canonical_prefab_path(&self.root.join(project_relative(input)?))?
        };
        if !path.starts_with(&self.root) {
            return Err(format!("预制体必须位于项目内：{}", path.display()));
        }
        Ok(path)
    }

    fn base_path(&self, guid: &str) -> Result<PathBuf, String> {
        self.path(self.catalog.resolve_unique(guid)?)
    }

    fn source_path(&self, source: &str) -> Result<PathBuf, String> {
        if parse_guid_reference(source).is_some() {
            return self.base_path(source);
        }
        if source.starts_with("guid://") {
            let path = self
                .catalog
                .resolve(source)
                .ok_or_else(|| format!("找不到预制体来源 {source}"))?;
            return self.path(path);
        }
        self.path(&self.root.join(project_relative(Path::new(source))?))
    }

    fn load(&self, path: &Path, registry: &Registry) -> Result<ResolvedPrefab, String> {
        self.resolve(path, registry, |path| {
            std::fs::read(path).map_err(StoreError::Io)
        })
        .map_err(|err| format!("读取预制体 {} 失败：{err}", path.display()))
    }

    fn resolve(
        &self,
        path: &Path,
        registry: &Registry,
        read: impl FnMut(&Path) -> Result<Vec<u8>, StoreError>,
    ) -> Result<ResolvedPrefab, StoreError> {
        resolve_prefab(
            &self.root,
            path,
            registry,
            |guid| self.catalog.resolve_unique(guid).map(Path::to_path_buf),
            |path| self.catalog.unique_reference_for_path(path),
            read,
        )
    }

    fn flat_source(&self, path: &Path) -> Result<String, String> {
        let relative_path = path
            .strip_prefix(&self.root)
            .map_err(|_| format!("预制体必须位于项目内：{}", path.display()))?;
        let relative = project_relative(relative_path)?;
        if self.root.join(&relative) != path {
            return Err(format!("预制体路径无法规范化：{relative_path:?}"));
        }
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(".meta");
        if !Path::new(&sidecar)
            .try_exists()
            .map_err(|err| format!("读取预制体元数据失败：{err}"))?
        {
            return Ok(relative);
        }
        let guid = self
            .catalog
            .guid_for_path(path)
            .ok_or_else(|| format!("预制体元数据没有可用的 GUID：{relative}"))?;
        let reference = format!("guid://{guid}");
        // 普通资产继续使用工程原有的短 GUID；完整 GUID 不能有重复登记。
        if parse_guid_reference(&reference).is_some() {
            self.catalog.resolve_unique(&reference)?;
        }
        Ok(reference)
    }
}
