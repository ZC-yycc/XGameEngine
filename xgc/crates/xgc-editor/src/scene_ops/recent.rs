//! 最近工程只读取清单。查询不改历史，只有明确操作才能更新固定项或发起打开。
use super::{
    display_path,
    project::{Action, Identity, ProjectRequest},
};
use crate::EditorState;
use std::path::{Path, PathBuf};
use xgc_store::project::RecentProjects;

pub(crate) struct Recent {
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

    pub(crate) fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.path.to_lowercase().contains(query)
            || match &self.info {
                Ok(identity) => {
                    identity.name.to_lowercase().contains(query)
                        || identity.kind.to_lowercase().contains(query)
                        || identity.game.as_str().contains(query)
                }
                Err(status) => status.to_lowercase().contains(query),
            }
    }
}

#[derive(Default)]
pub(crate) struct List {
    pub(crate) items: Vec<Recent>,
    pub(crate) query: String,
}

impl List {
    pub(crate) fn load(&mut self, recent: &RecentProjects) {
        self.items = recent
            .roots()
            .iter()
            .map(|root| Recent::read(root))
            .collect();
    }

    pub(crate) fn refresh(&mut self, history: &mut RecentProjects) -> Result<(), String> {
        history
            .reload()
            .map_err(|_| "Could not refresh recent projects. Check the history file.")?;
        self.load(history);
        Ok(())
    }
    pub(crate) fn pin(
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

    pub(crate) fn locate(&self, path: &Path) -> Result<(), String> {
        if self.current(path)?.info.is_ok() {
            return Err("Project is available. Use Open Recent.".into());
        }
        Ok(())
    }

    pub(crate) fn open(&self, path: PathBuf) -> Result<ProjectRequest, String> {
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

    pub(crate) fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.items.iter().map(|row| &row.root)
    }
}

impl EditorState {
    pub(crate) fn remember_project(
        &self,
        history: &mut RecentProjects,
        replaced: Option<&Path>,
    ) -> Result<(), String> {
        // 会话根目录保留用户输入的路径，最近列表只写入已校验清单所在的真实目录。
        if let Some(root) = self
            .project
            .as_ref()
            .and_then(|p| p.manifest_path().parent())
        {
            history
                .remember(Path::new(&display_path(root)), replaced)
                .map_err(|err| format!("Project open. Could not save recent projects. {err}"))?;
        }
        Ok(())
    }
}
