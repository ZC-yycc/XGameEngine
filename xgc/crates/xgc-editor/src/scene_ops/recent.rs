//! 最近工程只读取清单。查询不改历史，只有明确操作才能更新固定项或发起打开。
use super::{
    display_path,
    project::{current_manifest, folder_label, Action, Identity, ProjectRequest},
};
use crate::EditorState;
use std::path::{Path, PathBuf};
use xgc_store::project::RecentProjects;

pub struct Recent {
    pub(crate) root: PathBuf,
    pub(crate) path: String,
    pub(crate) info: Result<Identity, &'static str>,
}

impl Recent {
    fn read(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            path: display_path(root),
            info: Identity::read(root),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn folder(&self) -> &str {
        self.info
            .as_ref()
            .map_or(&self.path, |item| item.location.folder())
    }

    pub fn label(&self, recent: &List, fits: impl FnMut(&str) -> bool) -> String {
        match &self.info {
            Ok(item) => item.location.label(recent, fits),
            Err(_) => folder_label(self.folder(), None, recent, fits),
        }
    }

    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.path.to_lowercase().contains(query)
            || match &self.info {
                Ok(identity) => {
                    identity.location.name().to_lowercase().contains(query)
                        || identity.location.folder().to_lowercase().contains(query)
                        || identity.location.kind().to_lowercase().contains(query)
                        || identity.game.as_str().to_lowercase().contains(query)
                }
                Err(status) => status.to_lowercase().contains(query),
            }
    }
}

#[derive(Default)]
pub struct List {
    pub(crate) items: Vec<Recent>,
}

impl List {
    pub fn load(&mut self, recent: &RecentProjects) {
        self.items = recent
            .roots()
            .iter()
            .map(|root| Recent::read(root))
            .collect();
    }

    pub fn refresh(&mut self, history: &mut RecentProjects) -> Result<(), String> {
        history
            .reload()
            .map_err(|_| "Could not refresh recent projects. Check the history file.")?;
        self.load(history);
        Ok(())
    }
    pub fn pin(
        &mut self,
        history: &mut RecentProjects,
        path: &Path,
        pin: bool,
    ) -> Result<(), String> {
        self.current(path)?;
        history
            .set_pinned(path, pin)
            .map_err(|_| "Could not change the pin. Refresh the list and try again.")?;
        self.load(history);
        Ok(())
    }

    fn current(&self, path: &Path) -> Result<&Recent, String> {
        self.items
            .iter()
            .find(|row| row.root == path && row.info == Identity::read(path))
            .ok_or_else(|| "Project changed. Refresh and review the location.".into())
    }

    pub fn locate(&self, path: &Path) -> Result<(), String> {
        if self.current(path)?.info.is_ok() {
            return Err("Project is available. Use Open Recent.".into());
        }
        Ok(())
    }

    pub fn open(&self, path: PathBuf) -> Result<ProjectRequest, String> {
        let identity = self
            .current(&path)?
            .info
            .as_ref()
            .map_err(|_| "Locate the project first.")?
            .clone();
        Ok(ProjectRequest {
            action: Action::Open {
                replaced: Some(path.clone()),
                identity: Box::new(identity),
            },
            path,
        })
    }

    pub fn matching(&self, query: &str) -> impl Iterator<Item = &Recent> {
        let query = query.trim().to_lowercase();
        self.items.iter().filter(move |row| row.matches(&query))
    }

    pub(super) fn folders(&self) -> impl Iterator<Item = &str> {
        self.items.iter().map(Recent::folder)
    }
}

impl EditorState {
    pub fn remember_project(&mut self, history: &mut RecentProjects) -> Result<(), String> {
        let (Some(project), Some(open)) = (&self.project, &mut self.opened_project) else {
            return Ok(());
        };
        let current = current_manifest(project)?;
        if current.name != open.location.name() {
            return Err("Project changed. Reopen it before updating Recent Projects.".into());
        }
        // 定位成功后原目录仍可能恢复。只允许移除同一清单的别名或仍不可用的旧目录。
        if open.replaced.as_ref().is_some_and(|old| {
            Identity::read(old).is_ok_and(|item| !project.matches_manifest_path(&item.file))
        }) {
            return Err("The original project is available again. Refresh Recent Projects.".into());
        }
        history
            .remember(Path::new(open.location.folder()), open.replaced.as_deref())
            .map_err(|_| "Project open. Could not save recent projects. Check the history file.")?;
        open.replaced = None;
        Ok(())
    }
}
