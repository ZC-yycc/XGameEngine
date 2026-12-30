//! 移除前检查所有登记场景、项目预制体和作者提供的内存快照。扫描失败不能当作零引用。
use super::{is_link, NativePluginDeclaration, ProjectSession, PROJECT_FILE};
use crate::{
    decode_prefab, decode_world_json, is_prefab_path, PrefabDefinition, PrefabOp, Result,
    StoreError, SAVE_DIR,
};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Read,
    path::Path,
};
use xgc_base::{open_read_shared, opened_file_location, EntityId};
use xgc_world::{ComponentId, EntityData, World, WorldData};

pub struct NativePluginUsage {
    declaration: NativePluginDeclaration,
    components: BTreeSet<ComponentId>,
    references: BTreeSet<(String, EntityId, ComponentId)>,
    unreadable: BTreeSet<String>,
    pub scenes: usize,
    pub prefabs: usize,
}
impl NativePluginUsage {
    pub fn references(&self) -> &BTreeSet<(String, EntityId, ComponentId)> {
        &self.references
    }
    pub fn unreadable(&self) -> &BTreeSet<String> {
        &self.unreadable
    }
    pub fn can_remove(&self) -> bool {
        self.references.is_empty() && self.unreadable.is_empty()
    }

    fn check(&mut self, source: &str, id: EntityId, component: ComponentId) {
        if self.components.contains(&component) {
            self.references.insert((source.to_owned(), id, component));
        }
    }
    pub fn add_snapshot(&mut self, source: &str, entities: &[EntityData]) {
        for entity in entities {
            for component in &entity.components {
                self.check(source, entity.id, component.component);
            }
        }
    }

    fn prefab(&mut self, source: &str, bytes: &[u8]) -> Result<()> {
        match decode_prefab(bytes)? {
            PrefabDefinition::Flat { world } => self.add_snapshot(source, &world.entities),
            PrefabDefinition::Variant {
                structure,
                overrides,
                ..
            } => {
                // 即使某层移除组件或最终没有实例，也必须保留加载这一层所需的定义。
                for op in structure {
                    match op {
                        PrefabOp::Add { entity } => self.add_snapshot(source, &[entity]),
                        PrefabOp::AddComponent {
                            source_id,
                            component,
                        } => self.check(source, source_id, component.component),
                        PrefabOp::RemoveComponent {
                            source_id,
                            component,
                        } => self.check(source, source_id, component),
                        _ => {}
                    }
                }
                for item in overrides {
                    self.check(source, item.source_id, item.component);
                }
            }
        }
        Ok(())
    }

    fn read(&mut self, root: &Path, name: &str, prefab: bool) -> Result<File> {
        let path = root.join(name).canonicalize()?;
        if !path.starts_with(root) || !path.is_file() {
            return Err(StoreError::Format(name.into()));
        }
        let mut handle = open_read_shared(&path)?;
        if opened_file_location(&handle)?.0 != path {
            return Err(StoreError::Format(name.into()));
        }
        let mut bytes = vec![];
        handle.read_to_end(&mut bytes)?;
        if prefab {
            self.prefab(name, &bytes)?
        } else {
            self.add_snapshot(name, &decode_world_json(&bytes)?.entities);
        }
        Ok(handle)
    }

    fn inspect(&mut self, root: &Path, name: &str, prefab: bool, locks: &mut Vec<File>) {
        match self.read(root, name, prefab) {
            Ok(file) => locks.push(file),
            Err(_) => {
                self.unreadable.insert(name.into());
            }
        }
    }

    fn walk(&mut self, root: &Path, dir: &Path, locks: &mut Vec<File>) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| StoreError::Format("工程文件名无法表示为 UTF-8".into()))?;
            if name.starts_with('.')
                || dir == root
                    && [SAVE_DIR, "target", "dist"]
                        .iter()
                        .any(|v| name.eq_ignore_ascii_case(v))
            {
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .expect("从工程目录枚举")
                .to_string_lossy()
                .replace('\\', "/");
            let meta = fs::symlink_metadata(&path)?;
            if is_link(&meta) {
                self.unreadable.insert(relative);
            } else if meta.is_dir() {
                if !path.join(PROJECT_FILE).try_exists()? {
                    self.walk(root, &path, locks)?;
                }
            } else if is_prefab_path(&path) {
                self.prefabs += 1;
                self.inspect(root, &relative, true, locks);
            }
        }
        Ok(())
    }
}

impl ProjectSession {
    fn scan_plugin_usage(
        &self,
        d: &NativePluginDeclaration,
    ) -> Result<(NativePluginUsage, Vec<File>)> {
        let index = self
            .manifest()
            .native_plugins
            .iter()
            .position(|p| p == d)
            .ok_or_else(|| StoreError::Format("插件已不在当前工程登记中".into()))?;
        let catalog = self.project_components();
        let components = catalog
            .registry()
            .f32_schemas()
            .map(|s| ComponentId(s.id))
            .filter(|&id| catalog.plugin_source(id).is_some_and(|(i, _)| i == index))
            .collect();
        let scenes = &self.manifest().scene_catalog.files;
        let mut usage = NativePluginUsage {
            declaration: d.clone(),
            components,
            references: Default::default(),
            unreadable: Default::default(),
            scenes: scenes.len(),
            prefabs: 0,
        };
        let mut locks = vec![];
        let root = self.root().canonicalize()?;
        for scene in scenes {
            usage.inspect(&root, &scene.world, false, &mut locks);
        }
        usage.walk(&root, &root, &mut locks)?;
        Ok((usage, locks))
    }

    pub fn native_plugin_usage(&self, d: &NativePluginDeclaration) -> Result<NativePluginUsage> {
        let current = self.checked_authoring_manifest()?;
        self.check_configuration(&current.manifest)?;
        self.scan_plugin_usage(d).map(|(usage, _)| usage)
    }

    pub fn unregister_native_plugin(
        &mut self,
        review: &NativePluginUsage,
        draft: &WorldData,
    ) -> Result<World> {
        let (_lock, current) = self.lock_current_project()?;
        self.check_configuration(&current.manifest)?;
        let (mut usage, _files) = self.scan_plugin_usage(&review.declaration)?;
        usage.add_snapshot("草稿", &draft.entities);
        if !review.can_remove() || !usage.can_remove() {
            return Err(StoreError::Format("插件仍有引用或检查未完成".into()));
        }
        let mut next = current.manifest;
        next.native_plugins.retain(|d| d != &review.declaration);
        self.publish_plugins(next, &current.bytes, draft)
    }
}
