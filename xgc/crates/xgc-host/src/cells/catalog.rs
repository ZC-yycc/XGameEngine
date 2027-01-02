//! 场景只登记一个常驻流送中心，目录、预取和读档沿用同一份资产来源。
use super::*;
use xgc_asset::CookedFile;
use xgc_reflect::Component;
use xgc_world::{Parent, StreamingSource, Transform, WorldData, WorldPoint, CELL_METRES};

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellCatalog {
    pub limits: CellLimits,
    /// 以单元为单位，沿水平两轴取闭区间，空缺的邻接格不产生读取。
    pub radius: u32,
    /// 分区引用的全部非空材质路径，按原始字符串升序去重。只用于预备表面程序。
    pub materials: Vec<String>,
    pub files: Vec<CellFile>,
}

#[derive(Clone, Copy)]
pub(super) struct Anchor {
    entity: EntityId,
    radius: u32,
    previous: Option<WorldPoint>,
}

impl Anchor {
    fn point(self, world: &World) -> Result<WorldPoint, String> {
        let key = world.key(self.entity).ok_or("常驻流送中心已被删除")?;
        if world.has::<Parent>(key) {
            return Err("流送中心必须为根实体".into());
        }
        let transform = world.get::<Transform>(key).ok_or("流送中心缺少变换")?;
        world.world_point(transform.position)
    }

    // 进入外侧四分之一且正在向外移动时，提前请求下一列或一角。
    fn predict(self, point: WorldPoint) -> Option<WorldCell> {
        let delta = point.difference(self.previous?);
        let offset = point.offset();
        let advance = |axis: usize| {
            if delta[axis] < 0. && offset[axis] < CELL_METRES * 0.25 {
                -1
            } else if delta[axis] > 0. && offset[axis] >= CELL_METRES * 0.75 {
                1
            } else {
                0
            }
        };
        let here = point.cell();
        let next = WorldCell {
            x: here.x.checked_add(advance(0))?,
            z: here.z.checked_add(advance(2))?,
        };
        (next != here).then_some(next)
    }
}

impl CellFile {
    pub(super) fn decode(&self, bytes: &[u8]) -> Result<WorldData, String> {
        if bytes.len() as u64 != self.bytes || xgc_asset::content_digest(bytes) != self.digest {
            return Err(format!("分区长度或摘要不符：{}", self.path));
        }
        let data =
            xgc_store::decode_world_json(bytes).map_err(|e| format!("{}：{e}", self.path))?;
        if data.entities.len() != self.count
            || data
                .entities
                .iter()
                .any(|e| !self.range().contains(&e.id.raw()))
        {
            return Err(format!("分区实体身份与目录不符：{}", self.path));
        }
        Ok(data)
    }
}

pub fn has_streaming_source(data: &WorldData) -> bool {
    data.entities.iter().any(|e| {
        e.components
            .iter()
            .any(|c| c.component == StreamingSource::ID)
    })
}

impl CellStream {
    fn from_scene(
        assets: &AssetPaths,
        world: &mut World,
        watermark: Option<u64>,
    ) -> Result<Option<(Self, CookedFile)>, String> {
        let mut anchor = None;
        let mut duplicate = false;
        world.for_each::<StreamingSource>(|key, source| {
            duplicate |= anchor
                .replace((world.entity(key).unwrap(), source.catalog.clone()))
                .is_some();
        });
        if duplicate {
            return Err("场景只能有一个常驻流送中心".into());
        }
        let Some((entity, path)) = anchor else {
            return Ok(None);
        };
        if !path.ends_with(".xgcells")
            || xgc_base::path::normalize_project_relative(&path).as_deref() != Ok(&path)
        {
            return Err(format!("流送目录路径无效：{path}"));
        }
        let bytes =
            assets.read_bounded(&path, 16 * 1024 * 1024, &mut Default::default(), || Ok(()))?;
        let catalog: CellCatalog =
            serde_json::from_slice(&bytes).map_err(|e| format!("{path}：{e}"))?;
        if catalog.materials.iter().any(String::is_empty)
            || catalog.materials.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(format!("{path}：分区材质应非空、升序且不重复"));
        }
        let index = CookedFile {
            path: path.clone(),
            size: bytes.len() as u64,
            hash: xgc_asset::content_digest(&bytes),
        };
        for entry in &catalog.files {
            if !entry.path.ends_with(".json")
                || entry.bytes > catalog.limits.source_bytes
                || entry.count > catalog.limits.entities
            {
                return Err(format!("{path}：分区文件类型或单元预算无效 {}", entry.path));
            }
            if let Some(next) = watermark {
                if entry
                    .first
                    .raw()
                    .checked_add(entry.count as u64)
                    .is_none_or(|end| end > next)
                {
                    return Err(format!(
                        "{path}：{} 分区实体编号超出项目水位 {next}",
                        entry.path
                    ));
                }
            }
        }
        let anchor = Anchor {
            entity,
            radius: catalog.radius,
            previous: None,
        };
        let here = anchor.point(world)?.cell();
        let mut stream = Self::new(assets, world, catalog.files, catalog.limits)
            .map_err(|e| format!("{path}：{e}"))?;
        stream.anchor = Some(anchor);
        stream.materials = catalog.materials.into();
        if !stream.catalog.contains_key(&here) {
            return Err(format!("{path}：初始分区未登记 {here:?}"));
        }
        Ok(Some((stream, index)))
    }

    fn follow(&mut self, world: &World) -> Result<bool, String> {
        let Some(anchor) = self.anchor else {
            return Ok(false);
        };
        let point = anchor.point(world)?;
        let here = point.cell();
        let crossing = self.live.is_empty() || world.origin() != here;
        let next = if crossing {
            if !self.catalog.contains_key(&here) {
                return Err(format!("流送中心进入未登记分区 {here:?}"));
            }
            Some(here)
        } else {
            anchor
                .predict(point)
                .filter(|cell| self.catalog.contains_key(cell))
        };
        self.anchor.as_mut().unwrap().previous = Some(point);
        if let Some(here) = next.filter(|next| self.target != Some(*next)) {
            let radius = anchor.radius;
            let min = WorldCell {
                x: here.x.saturating_sub_unsigned(radius),
                z: i32::MIN,
            };
            let max = WorldCell {
                x: here.x.saturating_add_unsigned(radius),
                z: i32::MAX,
            };
            let wanted: Vec<_> = self
                .catalog
                .range(min..=max)
                .map(|(k, _)| *k)
                .filter(|k| k.z.abs_diff(here.z) <= radius)
                .collect();
            // 预测可能转向，也可能超出本次预算。只有实际跨界才要求目标必须可用。
            if let Err(error) = self.request(here, wanted) {
                if crossing {
                    return Err(error);
                }
            }
        }
        if crossing {
            self.wait_ready()?;
        } else if self.target.is_some() {
            self.collect_results()?;
        }
        Ok(crossing)
    }

    pub(crate) fn prepare_transition(
        assets: &AssetPaths,
        template: &World,
        data: &WorldData,
        next: u64,
    ) -> Result<Option<Self>, String> {
        if !has_streaming_source(data) {
            return Ok(None);
        }
        let mut scratch = template.empty_with_same_components();
        scratch.restore_world_data(data)?;
        let Some((mut stream, _)) = Self::from_scene(assets, &mut scratch, Some(next))? else {
            return Ok(None);
        };
        stream.follow(&scratch)?;
        Ok(Some(stream))
    }

    pub(crate) fn bind_prepared(&mut self, world: &World) {
        self.owner = world.instance();
    }
}

pub(super) fn collect_materials(world: &World, names: &mut BTreeSet<String>) {
    world.for_each::<xgc_world::Material>(|_, mat| {
        if !mat.asset.is_empty() && !names.contains(&mat.asset) {
            names.insert(mat.asset.clone());
        }
    });
}

/// 构建前按目录逐一核验，回调只借用当前单元。发布时仍须复核摘要，避免检查后文件变化。
pub fn inspect_cells(
    assets: &AssetPaths,
    world: &mut World,
    next: u64,
    mut visit: impl FnMut(&str, &WorldData) -> Result<(), String>,
) -> Result<Vec<CookedFile>, String> {
    let Some((stream, index)) = CellStream::from_scene(assets, world, Some(next))? else {
        return Ok(Vec::new());
    };
    let mut files = vec![index];
    let mut materials = BTreeSet::new();
    for entry in stream.catalog.values() {
        let bytes =
            assets.read_bounded(&entry.path, entry.bytes, &mut Default::default(), || Ok(()))?;
        let data = entry.decode(&bytes)?;
        visit(&entry.path, &data)?;
        let prepared = world
            .prepare_cell(entry.cell, data)
            .map_err(|e| format!("{}：{e}", entry.path))?;
        collect_materials(prepared.world(), &mut materials);
        files.push(CookedFile {
            path: entry.path.clone(),
            size: entry.bytes,
            hash: entry.digest.clone(),
        });
    }
    let listed: BTreeSet<_> = stream.materials.iter().cloned().collect();
    if let Some(path) = materials.symmetric_difference(&listed).next() {
        return Err(format!(
            "{}：目录与分区实际使用的材质不符 {path}",
            files[0].path
        ));
    }
    Ok(files)
}

impl crate::ScriptedRunner {
    /// 新邻域读取成功后，按本次请求收集一次新增单元的材质。预测无需等待或提前挂载。
    pub fn upcoming_cell_materials(&self) -> Option<&Arc<[String]>> {
        let stream = self.cells.as_ref()?;
        if stream.materials.is_empty()
            || stream.ready.is_empty()
            || stream.ready.len() != stream.needed
        {
            return None;
        }
        let names = stream.upcoming.get_or_init(|| {
            let mut names = BTreeSet::new();
            for result in stream.ready.values() {
                let Ok(loaded) = result else {
                    return Arc::default();
                };
                names.extend(loaded.materials.iter().cloned());
            }
            names.into_iter().collect()
        });
        (!names.is_empty()).then_some(names)
    }

    /// 当前流送关卡的材质索引。身份随切场变化，运行时不为此重扫世界。
    pub fn cell_materials(&self) -> Option<&Arc<[String]>> {
        self.cells
            .as_ref()
            .map(|s| &s.materials)
            .filter(|m| !m.is_empty())
    }

    /// 项目和包共用首次固定步之前的装载。没有来源组件时不启动后台线程。
    pub fn prepare_streaming(&mut self) -> Result<(), String> {
        if self.cells_initialized {
            return Ok(());
        }
        let next = self.scenes.as_ref().map(|s| s.watermark);
        self.cells = CellStream::from_scene(&self.assets, self.simulation.world_mut(), next)?
            .map(|(s, _)| s);
        self.follow_streaming()?;
        self.cells_initialized = true;
        Ok(())
    }

    pub(crate) fn follow_streaming(&mut self) -> Result<(), String> {
        let Some(stream) = self.cells.as_mut() else {
            return Ok(());
        };
        if stream.follow(self.simulation.world())? {
            self.try_commit_cells()?;
        }
        Ok(())
    }
}
