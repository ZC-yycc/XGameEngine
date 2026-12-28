//! 共享材质的只读目录和引用。编辑只提交一次原有字段命令，不改材质文件。
use crate::{AssetEntry, AssetKind, EditorState};
use std::{collections::BTreeMap, fs, path::Path};
use xgc_asset::AssetCatalog;
use xgc_base::{path::normalize_project_relative, EntityId};
use xgc_host::prefab::ProjectPrefabs;
use xgc_reflect::{Component, Value};
use xgc_render::MaterialAsset;
use xgc_world::{ComponentData, Material, Name, WorldData};

#[derive(Default)]
pub(crate) struct Materials {
    files: BTreeMap<String, Result<String, String>>,
    guids: BTreeMap<String, String>,
}

impl Materials {
    pub fn collect(root: &Path, assets: &[AssetEntry]) -> Self {
        let mut result = Self::default();
        let catalog = xgc_asset::scan(root).map_err(|e| e.to_string());
        for file in assets.iter().filter(|a| a.kind == AssetKind::Material) {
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
            result.files.insert(path.clone(), reference);
        }
        result
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    pub fn reference(&self, path: &str) -> Result<&str, String> {
        self.files
            .get(path)
            .ok_or_else(|| format!("未收录材质 {path}，请刷新资源"))?
            .as_deref()
            .map_err(Clone::clone)
    }

    pub fn resolve(&self, reference: &str) -> Option<&str> {
        if reference.starts_with("guid://") {
            return self.guids.get(reference).map(String::as_str);
        }
        let path = normalize_project_relative(reference).ok()?;
        self.files
            .get_key_value(&path)
            .map(|(path, _)| path.as_str())
    }
}

// 允许没有元数据的普通 .mat 使用项目相对路径。已有 .meta 损坏、重复或被替换时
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
        .ok_or_else(|| format!("{path}.meta 没有可用的 GUID"))?;
    let reference = format!("guid://{guid}");
    catalog.resolve_unique(&reference)?;
    Ok(reference)
}

pub(crate) struct Usage {
    pub source: String,
    pub entity: EntityId,
    pub name: String,
    pub prefab: bool,
    pub reference: String,
}

#[derive(Default)]
pub(crate) struct References {
    // 空键收集未解析的引用，实际项目相对路径总是非空。
    by_path: BTreeMap<String, Vec<Usage>>,
    pub errors: Vec<String>,
}

fn string_field<'a>(
    components: &'a [ComponentData],
    component: xgc_reflect::ComponentId,
    field: &str,
) -> Option<&'a str> {
    components
        .iter()
        .find(|c| c.component == component)?
        .fields
        .iter()
        .find(|(name, _)| name == field)?
        .1
        .as_string()
}

impl References {
    pub fn rows(&self, path: Option<&str>) -> &[Usage] {
        self.by_path
            .get(path.unwrap_or_default())
            .map_or(&[], Vec::as_slice)
    }

    fn add(&mut self, library: &Materials, row: Usage) {
        let path = library.resolve(&row.reference).unwrap_or_default();
        self.by_path.entry(path.into()).or_default().push(row);
    }

    fn stored(
        &mut self,
        library: &Materials,
        source: &str,
        prefab: bool,
        result: Result<WorldData, String>,
    ) {
        let data = match result {
            Ok(data) => data,
            Err(err) => {
                self.errors.push(format!("{source} · {err}"));
                return;
            }
        };
        for e in data.entities {
            if let Some(reference) =
                string_field(&e.components, Material::ID, "asset").filter(|s| !s.is_empty())
            {
                self.add(
                    library,
                    Usage {
                        source: source.to_owned(),
                        entity: e.id,
                        prefab,
                        reference: reference.into(),
                        name: string_field(&e.components, Name::ID, "value")
                            .unwrap_or("")
                            .into(),
                    },
                );
            }
        }
    }
}

impl EditorState {
    pub(crate) fn material(&self, id: EntityId) -> Option<&Material> {
        self.world().get(self.world().key(id)?)
    }

    /// 当前关卡看草稿，不能再叠一份上次保存的数据。其他场景与预制体只读加载。
    pub(crate) fn material_references(
        &self,
        library: &Materials,
        assets: &[AssetEntry],
    ) -> References {
        let mut report = References::default();
        let Some(project) = self.project.as_ref() else {
            return report;
        };
        for (id, key) in self.world().entity_keys() {
            if let Some(m) = self
                .world()
                .get::<Material>(key)
                .filter(|m| !m.asset.is_empty())
            {
                report.add(
                    library,
                    Usage {
                        source: self.current_scene().unwrap_or_default().into(),
                        entity: id,
                        name: self.entity_row(id, key).name,
                        prefab: false,
                        reference: m.asset.clone(),
                    },
                );
            }
        }
        for rows in report.by_path.values_mut() {
            rows.sort_by_key(|r| r.entity.raw());
        }
        if assets.len() == crate::assets_ops::MAX_ASSETS {
            report.errors.push(format!(
                "目录达到 {} 项上限，部分材质与预制体可能未收录",
                crate::assets_ops::MAX_ASSETS
            ));
        }
        for scene in self.scenes().filter(|s| Some(*s) != self.current_scene()) {
            report.stored(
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
                            .map(|p| p.world);
                        report.stored(library, &entry.path, true, result);
                    }
                }
            }
        }
        report
    }

    pub(crate) fn preview_material(&self, path: &str) -> Result<MaterialAsset, String> {
        let root = self.project_root().ok_or("未打开工程")?;
        if AssetKind::from_path(path) != AssetKind::Material
            || !crate::assets_ops::visible_file(root, path)
        {
            return Err("需要工程内可读的 .mat 材质文件".into());
        }
        let text = fs::read_to_string(root.join(path)).map_err(|e| e.to_string())?;
        MaterialAsset::from_ron(&text).map(MaterialAsset::sanitized)
    }

    pub(crate) fn bind_material(
        &mut self,
        entity: EntityId,
        choice: Option<(&str, &str, &MaterialAsset)>,
    ) -> Result<(), String> {
        if self.is_playing() {
            return Err("Play 期间不能编辑材质".into());
        }
        let current = self
            .material(entity)
            .ok_or("找不到目标实体的 render.material")?;
        let root = self.project_root().ok_or("未打开工程")?;
        let reference = if let Some((path, expected, preview)) = choice {
            let actual = self.preview_material(path)?;
            let catalog = xgc_asset::scan(root).map_err(|e| e.to_string())?;
            let reference = identity(root, path, &catalog)?;
            if reference != expected || actual != *preview {
                return Err("材质内容或身份已变，请刷新后重新选择".into());
            }
            reference
        } else {
            String::new()
        };
        if current.asset == reference {
            return Ok(());
        }
        self.edit_field(entity, Material::ID.0, "asset", Value::String(reference))
    }
}
