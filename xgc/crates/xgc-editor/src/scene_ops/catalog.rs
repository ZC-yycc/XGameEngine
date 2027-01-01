//! 场景登记属于整个工程。切换当前场景不作废清单，重开工程或另一次保存会作废旧决定。
use crate::EditorState;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use xgc_base::path::normalize_project_relative;
use xgc_store::{SceneCatalog, SceneFile, StoreError};

pub struct SceneList {
    revision: Arc<()>,
    moving: Option<Arc<()>>,
    original: SceneCatalog,
    catalog: SceneCatalog,
    add: String,
}

pub struct Moving {
    key: Arc<()>,
    from: usize,
}

#[derive(Clone, Copy)]
pub enum DropAt {
    Before(usize),
    After(usize),
    Outside,
}

fn catalog(state: &EditorState) -> Option<SceneCatalog> {
    let mut data = state.project.as_ref()?.manifest().scene_catalog.clone();
    for key in data
        .build_order
        .iter_mut()
        .chain(std::iter::once(&mut data.entry_scene))
    {
        *key = normalize_project_relative(key).ok()?;
    }
    Some(data)
}

impl SceneList {
    pub fn open(state: &EditorState) -> Option<Self> {
        let data = catalog(state)?;
        Some(Self {
            revision: state.catalog_revision.clone(),
            moving: None,
            original: data.clone(),
            catalog: data,
            add: String::new(),
        })
    }

    pub fn catalog(&self) -> &SceneCatalog {
        &self.catalog
    }

    pub fn dirty(&self) -> bool {
        !self.add.trim().is_empty() || self.catalog != self.original
    }

    /// 先排有关卡索引的场景，其余按登记顺序。无索引仍然随包发布，也能设为入口。
    pub fn rows(&self) -> Vec<&SceneFile> {
        let order = &self.catalog.build_order;
        let files: HashMap<_, _> = self
            .catalog
            .files
            .iter()
            .map(|file| (file.scene.as_str(), file))
            .collect();
        let indexed: HashSet<_> = order.iter().map(String::as_str).collect();
        order
            .iter()
            .map(|key| files[key.as_str()])
            .chain(
                self.catalog
                    .files
                    .iter()
                    .filter(|f| !indexed.contains(f.scene.as_str())),
            )
            .collect()
    }

    pub fn pending_name(&self) -> &str {
        &self.add
    }

    pub fn set_pending_name(&mut self, name: String) {
        if name != self.add {
            self.cancel_drag();
            self.add = name;
        }
    }

    pub fn begin_drag(&mut self, from: usize) -> Option<Moving> {
        self.cancel_drag();
        self.catalog.build_order.get(from)?;
        let key = Arc::new(());
        self.moving = Some(key.clone());
        Some(Moving { key, from })
    }

    /// 按 Esc、隐藏页签或失去输入时只取消拖动，保留此前的排序和新增名称。
    pub fn cancel_drag(&mut self) {
        self.moving = None;
    }

    fn active(&self, drag: &Moving) -> bool {
        self.moving
            .as_ref()
            .is_some_and(|key| Arc::ptr_eq(key, &drag.key))
    }

    /// 预览仅返回移动后的索引。释放时再从当前落点求值，禁止排队执行旧行号。
    pub fn insertion(&self, drag: &Moving, target: DropAt) -> Option<usize> {
        if !self.active(drag) {
            return None;
        }
        let (row, after) = match target {
            DropAt::Before(row) => (row, false),
            DropAt::After(row) => (row, true),
            DropAt::Outside => return None,
        };
        if row >= self.catalog.build_order.len() {
            return None;
        }
        let slot = row + usize::from(after);
        let to = slot - usize::from(drag.from < slot);
        (to != drag.from).then_some(to)
    }

    pub fn release(&mut self, drag: &Moving, target: DropAt) -> bool {
        if !self.active(drag) {
            return false;
        }
        let to = self.insertion(drag, target);
        self.cancel_drag();
        to.is_some_and(|to| self.move_row(drag.from, to))
    }

    fn move_row(&mut self, from: usize, to: usize) -> bool {
        let order = &mut self.catalog.build_order;
        if from == to || to >= order.len() {
            return false;
        }
        let key = order.remove(from);
        order.insert(to, key);
        true
    }

    /// 按钮和快捷键按登记名定位。无索引的场景仍可设为启动入口。
    pub fn shift(&mut self, scene: &str, offset: isize) -> bool {
        self.cancel_drag();
        let Some(from) = self.catalog.build_order.iter().position(|key| key == scene) else {
            return false;
        };
        from.checked_add_signed(offset)
            .is_some_and(|to| self.move_row(from, to))
    }

    pub fn set_startup(&mut self, scene: &str) -> bool {
        self.cancel_drag();
        if self.catalog.entry_scene == scene || !self.catalog.files.iter().any(|f| f.scene == scene)
        {
            return false;
        }
        scene.clone_into(&mut self.catalog.entry_scene);
        true
    }

    pub fn set_indexed(&mut self, scene: &str, indexed: bool) -> bool {
        self.cancel_drag();
        let order = &mut self.catalog.build_order;
        match (indexed, order.iter().position(|key| key == scene)) {
            (true, None) if self.catalog.files.iter().any(|f| f.scene == scene) => {
                order.push(scene.into())
            }
            (false, Some(i)) => {
                order.remove(i);
            }
            _ => return false,
        }
        true
    }

    pub fn save(&mut self, state: &mut EditorState) -> Result<(), &'static str> {
        self.cancel_drag();
        if state.is_playing() {
            return Err("Stop Play before saving the scene list.");
        }
        if !Arc::ptr_eq(&state.catalog_revision, &self.revision)
            || catalog(state).as_ref() != Some(&self.original)
        {
            return Err("Scene list changed. Cancel and reopen Scenes.");
        }
        let project = state.project.as_mut().ok_or("Open a project first.")?;
        let add = (!self.add.trim().is_empty()).then_some(self.add.as_str());
        project
            .edit_scenes(&self.catalog.entry_scene, &self.catalog.build_order, add)
            .map_err(|err| settings_error(&err, true))?;
        if self.dirty() {
            Arc::make_mut(&mut state.catalog_revision);
        }
        *self = Self::open(state).expect("Validated project scene list");
        Ok(())
    }
}
pub fn settings_error(err: &StoreError, scenes: bool) -> &'static str {
    if err.is_project_conflict() {
        "Project changed on disk. Reopen it before saving."
    } else if matches!(err,StoreError::Io(e) if e.kind()==std::io::ErrorKind::AlreadyExists) {
        "A scene with that name already exists. Choose another name."
    } else if matches!(err, StoreError::Io(_)) {
        "Could not write project files. Check access and try again."
    } else if scenes {
        "Check the scene name, registered files and build order. Your changes are still here."
    } else {
        "Check the project file and graphics settings. Your changes are still here."
    }
}
