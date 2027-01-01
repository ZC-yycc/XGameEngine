//! 载入材质时分配稳定的程序槽号。每个实例只复制数值，不复制路径或源码。
use super::{mesh_path_error, MeshCache, MeshError};
use crate::MaterialAsset;
use std::{collections::HashMap, sync::Arc};
use xgc_asset::AssetPaths;

type Factors = ([f32; 4], f32, f32, [f32; 2]);

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Materials {
    // 目录声明的材质只读原文和程序。第一次实际绘制时才登记贴图并占用数组行。
    plan: Arc<[String]>,
    pending: HashMap<String, MaterialAsset>,
    mapped_layout: bool,
    assets: HashMap<String, (MaterialAsset, [f32; 2])>,
    slots: HashMap<String, usize>,
    pub(crate) sources: Vec<(String, String)>,
    pub(crate) maps: xgc_asset::MapCatalog,
    order: Vec<String>,
}

impl Materials {
    pub(crate) fn len(&self) -> usize {
        self.order.len()
    }

    fn load(&mut self, paths: &AssetPaths, reference: &str) -> Result<(), MeshError> {
        self.discover(paths, reference, false)
    }

    pub(crate) fn mapped(&self) -> bool {
        self.mapped_layout || !self.maps.rows().is_empty()
    }

    pub(crate) fn pending_images(&self, names: &[String], limit: usize) -> Vec<String> {
        let mut refs = Vec::new();
        for name in names {
            let Some(maps) = self.pending.get(name).and_then(|asset| asset.maps.as_ref()) else {
                continue;
            };
            for (slot, reference) in maps.references().into_iter().enumerate() {
                let Some(reference) = reference else { continue };
                if !self.maps.layers()[slot]
                    .iter()
                    .any(|i| i.reference == reference)
                    && !refs.iter().any(|r| r == reference)
                {
                    refs.push(reference.to_owned());
                    if refs.len() >= limit {
                        return refs;
                    }
                }
            }
        }
        refs
    }

    pub(crate) fn planned(&self, materials: Option<&Arc<[String]>>) -> bool {
        materials.map_or_else(
            || self.plan.is_empty(),
            |list| Arc::ptr_eq(&self.plan, list),
        )
    }

    pub(crate) fn plan(
        &mut self,
        paths: &AssetPaths,
        materials: &Arc<[String]>,
    ) -> Result<(), String> {
        self.pending.clear();
        self.mapped_layout = false;
        for name in materials.iter() {
            self.discover(paths, name, true)
                .map_err(|e| e.to_string())?;
            self.mapped_layout |= self
                .assets
                .get(name)
                .is_some_and(|(asset, _)| asset.maps.is_some());
            if !self.pending.contains_key(name) && !self.assets.contains_key(name) {
                return Err(format!("分区目录中找不到材质 {name}"));
            }
        }
        self.plan = Arc::clone(materials);
        Ok(())
    }

    fn discover(
        &mut self,
        paths: &AssetPaths,
        reference: &str,
        defer: bool,
    ) -> Result<(), MeshError> {
        if self.assets.contains_key(reference) {
            return Ok(());
        }
        let problem = |reason: String| MeshError::Io(format!("材质 {reference}：{reason}"));
        let asset = if let Some(asset) = self.pending.get(reference) {
            asset.clone()
        } else {
            let path = match paths.resolve_direct(reference) {
                Ok(path) => path,
                Err(err) => match mesh_path_error(err) {
                    // 资产缺失仍按模型材质显示，项目体检负责报告悬空引用。
                    MeshError::Missing(_) => return Ok(()),
                    err => return Err(err),
                },
            };
            let bytes = paths.read_file(&path).map_err(problem)?;
            let text = std::str::from_utf8(&bytes).map_err(|e| problem(e.to_string()))?;
            MaterialAsset::from_ron(text).map_err(problem)?.sanitized()
        };
        let mut slot = 0;
        let mut strength = 0.;
        let mut pending = None;
        if let Some(binding) = &asset.shader {
            strength = binding.strength;
            slot = if let Some(&id) = self.slots.get(&binding.source) {
                id
            } else {
                if self.sources.len() >= 65535 {
                    return Err(problem("材质程序超出 16 位编号".into()));
                }
                let source = paths.read_surface(&binding.source).map_err(problem)?;
                pending = Some((binding.source.clone(), source));
                self.sources.len() + 1
            };
        }
        let maps = match asset.maps.as_ref().filter(|_| !defer) {
            Some(maps) => self.maps.register(paths, maps).map_err(problem)?,
            None => 0,
        };
        if let Some((reference, source)) = pending {
            self.sources.push(source);
            self.slots.insert(reference, slot);
        }
        if defer {
            self.mapped_layout |= asset.maps.is_some();
            self.pending.insert(reference.to_owned(), asset);
            return Ok(());
        }
        self.pending.remove(reference);
        // 浮点精确表示 24 位无符号整数。低 16 位程序编号，高 8 位贴图表行号。
        let surface = [(slot | (maps << 16)) as f32, strength];
        self.order.push(reference.to_owned());
        self.assets.insert(reference.to_owned(), (asset, surface));
        Ok(())
    }

    // 首次按需发现的代码若未通过校验，下次绘制必须重新读盘。
    // 已安装的编号保持不变，避免旧实例引用其他程序。
    pub(crate) fn discard_uninstalled(&mut self, count: usize, map_count: usize) {
        self.plan = Arc::default();
        self.pending.clear();
        self.mapped_layout = false;
        self.maps.truncate(map_count);
        self.sources.truncate(count);
        self.slots.retain(|_, slot| *slot <= count);
        self.assets.retain(|_, (_, values)| {
            let tag = values[0] as usize;
            tag & 0xffff <= count && tag >> 16 <= map_count
        });
        self.order.retain(|path| self.assets.contains_key(path));
    }

    pub(crate) fn reload(&self, paths: &AssetPaths) -> Result<Self, String> {
        let mut next = Self::default();
        next.plan(paths, &self.plan)?;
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
