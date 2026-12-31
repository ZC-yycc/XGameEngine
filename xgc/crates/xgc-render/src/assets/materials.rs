//! 载入材质时分配稳定的程序槽号。每个实例只复制数值，不复制路径或源码。
use super::{mesh_path_error, MeshCache, MeshError};
use crate::MaterialAsset;
use std::collections::HashMap;
use xgc_asset::AssetPaths;

type Factors = ([f32; 4], f32, f32, [f32; 2]);

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Materials {
    assets: HashMap<String, (MaterialAsset, [f32; 2])>,
    slots: HashMap<String, usize>,
    pub(crate) sources: Vec<(String, String)>,
    order: Vec<String>,
}

impl Materials {
    fn load(&mut self, paths: &AssetPaths, reference: &str) -> Result<(), MeshError> {
        if self.assets.contains_key(reference) {
            return Ok(());
        }
        let path = match paths.resolve_direct(reference) {
            Ok(path) => path,
            Err(err) => match mesh_path_error(err) {
                // 资产缺失仍按模型材质显示，项目体检负责报告悬空引用。
                MeshError::Missing(_) => return Ok(()),
                err => return Err(err),
            },
        };
        let problem = |reason: String| MeshError::Io(format!("材质 {reference}：{reason}"));
        let bytes = paths.read_file(&path).map_err(problem)?;
        let text = std::str::from_utf8(&bytes).map_err(|e| problem(e.to_string()))?;
        let asset = MaterialAsset::from_ron(text).map_err(problem)?.sanitized();
        let mut surface = [0.; 2];
        if let Some(binding) = &asset.shader {
            let slot = if let Some(&id) = self.slots.get(&binding.source) {
                id
            } else {
                let source = paths.read_surface(&binding.source).map_err(problem)?;
                self.sources.push(source);
                let id = self.sources.len();
                self.slots.insert(binding.source.clone(), id);
                id
            };
            surface = [slot as f32, binding.strength];
        }
        self.order.push(reference.to_owned());
        self.assets.insert(reference.to_owned(), (asset, surface));
        Ok(())
    }

    // 首次按需发现的代码若未通过校验，下次绘制必须重新读盘。
    // 已安装的编号保持不变，避免旧实例引用其他程序。
    pub(crate) fn discard_uninstalled(&mut self, count: usize) {
        self.sources.truncate(count);
        self.slots.retain(|_, slot| *slot <= count);
        self.assets
            .retain(|_, (_, values)| values[0] <= count as f32);
        self.order.retain(|path| self.assets.contains_key(path));
    }

    pub(crate) fn reload(&self, paths: &AssetPaths) -> Result<Self, String> {
        let mut next = Self::default();
        next.preload(paths, self.order.iter().map(String::as_str))?;
        Ok(next)
    }

    pub(crate) fn preload<'a>(
        &mut self,
        paths: &AssetPaths,
        refs: impl Iterator<Item = &'a str>,
    ) -> Result<(), String> {
        for reference in refs {
            self.load(paths, reference).map_err(|e| e.to_string())?;
            if !self.assets.contains_key(reference) {
                return Err(format!("找不到材质 {reference}"));
            }
        }
        Ok(())
    }
}

impl MeshCache {
    pub fn cached_material(&self, reference: &str) -> Option<&MaterialAsset> {
        self.materials.assets.get(reference).map(|(asset, _)| asset)
    }

    pub fn material(&mut self, reference: &str) -> Result<Option<&MaterialAsset>, MeshError> {
        self.materials.load(&self.reader.paths, reference)?;
        Ok(self.cached_material(reference))
    }

    pub(crate) fn material_factors(
        &mut self,
        reference: &str,
    ) -> Result<Option<Factors>, MeshError> {
        self.materials.load(&self.reader.paths, reference)?;
        Ok(self
            .materials
            .assets
            .get(reference)
            .map(|(asset, surface)| (asset.base_color, asset.metallic, asset.roughness, *surface)))
    }
}
