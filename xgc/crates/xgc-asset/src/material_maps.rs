//! 材质纹理的语义、资源身份和层号。发布和运行时使用同一张表。
use crate::AssetPaths;
use serde::Deserialize;
use std::sync::Arc;
use xgc_base::path::{normalize_project_relative, parse_guid_reference};

/// 数据纹理不走 sRGB 变换。金属粗糙度沿用 glTF 的 G、B 通道。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapSlot {
    pub name: &'static str,
    pub binding: u32,
    pub srgb: bool,
    pub channels: &'static str,
}
pub const MAP_SLOTS: [MapSlot; 3] = [
    MapSlot {
        name: "albedo",
        binding: 7,
        srgb: true,
        channels: "RGB",
    },
    MapSlot {
        name: "normal",
        binding: 8,
        srgb: false,
        channels: "XYZ (+Y)",
    },
    MapSlot {
        name: "metallic_roughness",
        binding: 9,
        srgb: false,
        channels: "G roughness, B metallic",
    },
];
pub const MAP_TABLE_BINDING: u32 = 10;
pub const MAP_TABLE_SIZE: usize = 256;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialMaps {
    pub albedo: Option<String>,
    pub normal: Option<String>,
    pub metallic_roughness: Option<String>,
    #[serde(default = "one")]
    pub uv_scale: f32,
}
fn one() -> f32 {
    1.
}
impl MaterialMaps {
    pub fn references(&self) -> [Option<&str>; 3] {
        [
            self.albedo.as_deref(),
            self.normal.as_deref(),
            self.metallic_roughness.as_deref(),
        ]
    }
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !self.uv_scale.is_finite() || self.uv_scale <= 0. || self.uv_scale > 4096. {
            return Err("maps.uv_scale 必须在 (0,4096]".into());
        }
        if self.references().iter().all(Option::is_none) {
            return Err("maps 至少需要一个贴图引用".into());
        }
        for (slot, value) in MAP_SLOTS.iter().zip(self.references()) {
            if let Some(reference) = value {
                if parse_guid_reference(reference).is_none() {
                    return Err(format!("maps.{} 需要 guid:// 引用：{reference}", slot.name));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq)]
pub struct MapImage {
    pub reference: String,
    pub path: String,
    pub bytes: Arc<[u8]>,
}

impl AssetPaths {
    fn map_path(&self, reference: &str) -> Result<(&std::path::Path, String), String> {
        let file = self
            .catalog
            .as_ref()
            .ok_or("贴图缺少资产目录")?
            .resolve_unique(reference)?;
        let path = self.relative(file)?;
        if !path.ends_with(".png")
            || normalize_project_relative(&path).as_deref() != Ok(path.as_str())
        {
            return Err(format!("材质贴图必须指向工程内的 .png：{path}"));
        }
        if self.manifest.is_none() {
            let root = self.root().canonicalize().map_err(|e| e.to_string())?;
            let target = file.canonicalize().map_err(|e| format!("{path}：{e}"))?;
            if !target.starts_with(root) {
                return Err(format!("贴图链接越界：{path}"));
            }
        }
        Ok((file, path))
    }

    /// 预取只按目录中的贴图身份读取，同时接受流送预算和取消检查。
    pub fn read_map_bounded(
        &self,
        reference: &str,
        limit: u64,
        accounting: &mut crate::ReadAccounting,
        check: impl FnMut() -> Result<(), String>,
    ) -> Result<MapImage, String> {
        let (_, path) = self.map_path(reference)?;
        let bytes = self.read_bounded(&path, limit, accounting, check)?;
        Ok(MapImage {
            reference: reference.into(),
            path,
            bytes: bytes.into(),
        })
    }

    fn read_map(&self, reference: &str) -> Result<MapImage, String> {
        let (file, path) = self.map_path(reference)?;
        let bytes = self.read_file(file).map_err(|e| format!("{path}：{e}"))?;
        Ok(MapImage {
            reference: reference.into(),
            path,
            bytes: bytes.into(),
        })
    }
}

/// 表的 0 号为内置材质。每种用途独立去重，第 4 项是 UV 重复次数的浮点位型。
#[derive(Clone, Default, PartialEq)]
pub struct MapCatalog {
    layers: [Vec<MapImage>; 3],
    rows: Vec<[u32; 4]>,
}
impl MapCatalog {
    pub fn rows(&self) -> &[[u32; 4]] {
        &self.rows
    }
    pub fn layers(&self) -> &[Vec<MapImage>; 3] {
        &self.layers
    }
    pub fn register(&mut self, paths: &AssetPaths, maps: &MaterialMaps) -> Result<usize, String> {
        maps.validate()?;
        let mut row = [0, 0, 0, maps.uv_scale.to_bits()];
        let mut pending = Vec::new();
        for (index, reference) in maps.references().into_iter().enumerate() {
            let Some(reference) = reference else { continue };
            let images = &self.layers[index];
            let id = if let Some(n) = images.iter().position(|image| image.reference == reference) {
                n
            } else {
                let image = paths
                    .read_map(reference)
                    .map_err(|e| format!("maps.{} → {reference}：{e}", MAP_SLOTS[index].name))?;
                pending.push((index, image));
                images.len()
            };
            row[index] = id as u32 + 1;
        }
        if let Some(n) = self.rows.iter().position(|r| *r == row) {
            return Ok(n + 1);
        }
        if self.rows.len() >= MAP_TABLE_SIZE - 1 {
            return Err("单张材质表超出 255 组贴图".into());
        }
        for (index, image) in pending {
            self.layers[index].push(image);
        }
        self.rows.push(row);
        Ok(self.rows.len())
    }
    pub fn truncate(&mut self, count: usize) {
        self.rows.truncate(count);
        for (i, images) in self.layers.iter_mut().enumerate() {
            images.truncate(self.rows.iter().map(|r| r[i]).max().unwrap_or(0) as usize);
        }
    }
}
