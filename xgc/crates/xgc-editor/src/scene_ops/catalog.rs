//! 场景登记属于整个工程。切换当前场景不作废清单，重开工程或另一次保存会作废旧决定。
use crate::EditorState;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use xgc_base::path::normalize_project_relative;
use xgc_store::{SceneCatalog, SceneFile, StoreError};

pub(crate) struct SceneList {
    project: Arc<()>,
    version: Arc<()>,
    original: SceneCatalog,
    catalog: SceneCatalog,
    pub(crate) add: String,
}

pub(crate) struct Moving {
    version: Arc<()>,
    pub(crate) scene: String,
    from: usize,
}

pub(crate) enum Edit {
    Move(usize, usize),
    Start(String),
    Exclude(usize),
    Include(String),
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
    pub(crate) fn open(state: &EditorState) -> Option<Self> {
        let data = catalog(state)?;
        Some(Self {
            project: state.project_context.clone(),
            version: Arc::new(()),
            original: data.clone(),
            catalog: data,
            add: String::new(),
        })
    }

    pub(crate) fn catalog(&self) -> &SceneCatalog {
        &self.catalog
    }

    pub(crate) fn dirty(&self) -> bool {
        !self.add.trim().is_empty() || self.catalog != self.original
    }

    /// 先排有关卡索引的场景，其余按登记顺序。无索引仍然随包发布，也能设为入口。
    pub(crate) fn rows(&self) -> Vec<&SceneFile> {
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

    pub(crate) fn begin_drag(&self, from: usize) -> Option<Moving> {
        Some(Moving {
            version: self.version.clone(),
            scene: self.catalog.build_order.get(from)?.clone(),
            from,
        })
    }

    pub(crate) fn insertion(&self, drag: &Moving, row: usize, after: bool) -> Option<Edit> {
        let order = &self.catalog.build_order;
        if !Arc::ptr_eq(&drag.version, &self.version)
            || order.get(drag.from) != Some(&drag.scene)
            || row >= order.len()
        {
            return None;
        }
        let slot = row + usize::from(after);
        let to = slot - usize::from(drag.from < slot);
        (to != drag.from).then_some(Edit::Move(drag.from, to))
    }

    pub(crate) fn edit(&mut self, change: Edit) -> bool {
        let order = &mut self.catalog.build_order;
        match change {
            Edit::Move(from, to) if from < order.len() && to < order.len() && from != to => {
                let scene = order.remove(from);
                order.insert(to, scene);
            }
            Edit::Start(key)
                if key != self.catalog.entry_scene
                    && self.catalog.files.iter().any(|file| file.scene == key) =>
            {
                self.catalog.entry_scene = key
            }
            Edit::Exclude(i) if i < order.len() => {
                order.remove(i);
            }
            Edit::Include(key)
                if !order.contains(&key)
                    && self.catalog.files.iter().any(|file| file.scene == key) =>
            {
                order.push(key)
            }
            _ => return false,
        }
        Arc::make_mut(&mut self.version);
        true
    }

    pub(crate) fn save(&mut self, state: &mut EditorState) -> Result<(), &'static str> {
        if state.is_playing() {
            return Err("Stop Play before saving the scene list.");
        }
        if !Arc::ptr_eq(&state.project_context, &self.project)
            || catalog(state).as_ref() != Some(&self.original)
        {
            return Err("Scene list changed. Cancel and reopen Scenes.");
        }
        let project = state.project.as_mut().ok_or("Open a project first.")?;
        let add = (!self.add.trim().is_empty()).then_some(self.add.as_str());
        project
            .edit_scenes(&self.catalog.entry_scene, &self.catalog.build_order, add)
            .map_err(|err| settings_error(&err, true))?;
        *self = Self::open(state).expect("Validated project scene list");
        Ok(())
    }
}
pub(crate) fn settings_error(err: &StoreError, scenes: bool) -> &'static str {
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
