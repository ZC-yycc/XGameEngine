//! 只有离线升级入口读取旧清单；Store 仍只认识当前格式。

use serde::{Deserialize, Deserializer};
use xgc_base::layer::CollisionLayers;
use xgc_base::path::normalize_project_relative;
use xgc_base::render_settings::{RenderQuality, RenderSettings};
use xgc_base::scene_catalog::SceneCatalog;
use xgc_store::{ProjectContent, ProjectManifest, PROJECT_FORMAT_VERSION};

use super::{FormatVersion, UpgradeError};

#[derive(Deserialize)]
struct ManifestImport {
    #[serde(default, deserialize_with = "read_watermark")]
    next_entity_id: Option<u64>,
    name: String,
    entry_scene: String,
    scenes: Vec<String>,
    content: ProjectContent,
    #[serde(default)]
    search_paths: Vec<String>,
    #[serde(default)]
    input: Option<String>,
    #[serde(default)]
    render: RenderSettings,
    #[serde(default)]
    quality: RenderQuality,
    #[serde(default)]
    layers: CollisionLayers,
}

fn read_watermark<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    // v2 写的是整数；只有省略字段才表示没有持久水位。
    u64::deserialize(deserializer).map(Some)
}

impl ManifestImport {
    fn into_candidate(self, source_version: u32) -> Result<ProjectManifest, UpgradeError> {
        let next_entity_id = if source_version == 1 {
            // v1 的审计需要从所有世界和预制体计算真实水位。
            u64::MAX
        } else {
            self.next_entity_id.ok_or_else(|| {
                UpgradeError::Failed("project.xgc 解析失败：缺少 next_entity_id".into())
            })?
        };
        let entry_scene = normalize_project_relative(&self.entry_scene).map_err(|defect| {
            UpgradeError::Invalid(format!(
                "project.xgc 的 entry_scene 不合法（{}）：{defect}",
                self.entry_scene
            ))
        })?;
        let mut scene_catalog = SceneCatalog::from_world_paths(entry_scene, self.scenes);
        scene_catalog.build_order = scene_catalog
            .files
            .iter()
            .map(|file| file.scene.clone())
            .collect();
        Ok(ProjectManifest {
            format_version: PROJECT_FORMAT_VERSION,
            next_entity_id,
            name: self.name,
            scene_catalog,
            content: self.content,
            search_paths: self.search_paths,
            input: self.input,
            render: self.render,
            quality: self.quality,
            layers: self.layers,
            native_plugins: Vec::new(),
        })
    }
}

// v3 已有逻辑名、入口与构建顺序。离线投影必须保留三者，不能用世界路径重建。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogManifestImport {
    #[serde(rename = "format_version")]
    _version: u32,
    next_entity_id: u64,
    name: String,
    scene_catalog: SceneCatalog,
    content: ProjectContent,
    #[serde(default)]
    search_paths: Vec<String>,
    #[serde(default)]
    input: Option<String>,
    #[serde(default)]
    render: RenderSettings,
    #[serde(default)]
    quality: RenderQuality,
    #[serde(default)]
    layers: CollisionLayers,
}

impl From<CatalogManifestImport> for ProjectManifest {
    fn from(source: CatalogManifestImport) -> Self {
        Self {
            format_version: PROJECT_FORMAT_VERSION,
            next_entity_id: source.next_entity_id,
            name: source.name,
            scene_catalog: source.scene_catalog,
            content: source.content,
            search_paths: source.search_paths,
            input: source.input,
            render: source.render,
            quality: source.quality,
            layers: source.layers,
            native_plugins: Vec::new(),
        }
    }
}

pub(super) fn read_manifest_for_upgrade(
    original: &[u8],
) -> Result<(ProjectManifest, u32), UpgradeError> {
    fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, UpgradeError> {
        ron::de::from_bytes(bytes)
            .map_err(|err| UpgradeError::Failed(format!("project.xgc 解析失败：{err}")))
    }

    let source_version = parse::<FormatVersion>(original)?.format_version;
    let manifest = match source_version {
        1 | 2 => parse::<ManifestImport>(original)?.into_candidate(source_version)?,
        3 => parse::<CatalogManifestImport>(original)?.into(),
        PROJECT_FORMAT_VERSION => parse(original)?,
        version => {
            return Err(UpgradeError::Invalid(format!(
                "原生项目离线升级不接受清单 v{version}"
            )))
        }
    };
    Ok((manifest, source_version))
}
