//! 编辑器从原生预制体文件实例化，按选中实体的来源还原或写回。

mod apply;

use std::path::{Path, PathBuf};

use xgc_base::EntityId;
use xgc_host::prefab::{
    canonical_prefab_path, load_instance_prefab, load_standalone, ProjectPrefabs,
};
use xgc_reflect::ComponentId;
use xgc_world::{
    instantiate_prefab, instantiate_prefab_with_ids, revert_prefab, revert_prefab_with_ids,
    Component, Parent, PrefabInstance,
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
                let source = path
                    .to_str()
                    .ok_or_else(|| format!("预制体路径无法编码为 UTF-8：{}", path.display()))?
                    .to_owned();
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
        let (selected, source) = self.selected_prefab_source()?;
        let data = load_instance_prefab(self.project_root(), source, &self.registry)?;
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

    /// 与 Inspector 的普通字段编辑共用世界事务和编辑器撤销历史。
    pub fn revert_prefab_field(
        &mut self,
        entity: EntityId,
        component: u32,
        field: &str,
    ) -> Result<bool, String> {
        if self.is_playing() {
            return Err("Play 期间不能还原预制体字段".into());
        }
        let source = &self
            .prefab_instance(entity)
            .ok_or("实体没有预制体来源")?
            .source;
        let data = load_instance_prefab(self.project_root(), source, &self.registry)?;
        let plan = self.world.plan_prefab_field_revert(
            &data,
            entity,
            ComponentId(component),
            field,
            &self.registry,
        )?;
        if plan.is_empty() {
            return Ok(false);
        }
        let before = self.world.world_data();
        self.world
            .apply(&plan)
            .map_err(|diagnostics| format!("字段 Revert 应用失败：{diagnostics:?}"))?;
        self.record_undo(before);
        self.dirty = true;
        Ok(true)
    }

    pub(crate) fn can_apply_prefab(&self) -> bool {
        self.file.is_some() && self.can_revert_prefab()
    }

    fn selected_prefab_path(&self) -> Result<(EntityId, PathBuf), String> {
        let (selected, source) = self.selected_prefab_source()?;
        let path = match self.project_root() {
            Some(root) => ProjectPrefabs::new(root)?.source_path(source)?,
            None => canonical_prefab_path(Path::new(source))?,
        };
        Ok((selected, path))
    }

    fn selected_prefab_source(&self) -> Result<(EntityId, &str), String> {
        let selected = self.selected.ok_or("没有选中实体")?;
        let source = &self
            .prefab_instance(selected)
            .ok_or("选中的实体没有预制体来源")?
            .source;
        Ok((selected, source))
    }

    fn prefab_instance(&self, entity: EntityId) -> Option<&PrefabInstance> {
        self.world.get(self.world.key(entity)?)
    }
}
